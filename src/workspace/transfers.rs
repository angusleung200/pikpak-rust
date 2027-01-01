use super::*;
use crate::operations::{Action, PermissionRequired, TransferControl};
use crate::{TransferItem, Transfers};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct Queue {
    jobs: Vec<Job>,
    next: i32,
    paused: bool,
    refresh: Vec<Entry>,
    last_poll: Option<Instant>,
    opener: Option<mpsc::Receiver<bool>>,
}

struct Job {
    id: i32,
    action: Action,
    destination: Option<Entry>,
    state: State,
}

enum State {
    Queued,
    Running(Running),
    Done(Option<PathBuf>),
    Failed(String),
    Cancelled,
}

struct Running {
    control: TransferControl,
    result: mpsc::Receiver<Result<Option<PathBuf>>>,
    progress: Arc<Mutex<(u64, Option<u64>)>>,
    meter: Meter,
}

struct Meter {
    bytes: u64,
    total: Option<u64>,
    sample: Instant,
    baseline: u64,
    rate: u64,
}

impl Meter {
    fn new(now: Instant, total: Option<u64>) -> Self {
        Self {
            bytes: 0,
            total,
            sample: now,
            baseline: 0,
            rate: 0,
        }
    }

    fn observe(&mut self, now: Instant, bytes: u64, total: Option<u64>, paused: bool) {
        self.bytes = bytes;
        self.total = total.filter(|&n| n > 0).or(self.total);
        let elapsed = now.saturating_duration_since(self.sample);
        if paused || bytes < self.baseline || elapsed >= Duration::from_millis(650) {
            self.rate = if paused || bytes <= self.baseline {
                0
            } else {
                ((bytes - self.baseline) as f64 / elapsed.as_secs_f64()) as u64
            };
            self.baseline = bytes;
            self.sample = now;
        }
    }

    fn fraction(&self) -> f32 {
        self.total
            .filter(|n| *n > 0)
            .map_or(-1., |n| (self.bytes as f32 / n as f32).min(0.999))
    }

    fn label(&self) -> String {
        let mut parts = vec![];
        if let Some(n) = self.total.filter(|&n| n > 0) {
            parts.push(format!(
                "{}%  ·  {} / {}",
                (100. * self.fraction()) as u32,
                cloud::format_size(self.bytes),
                cloud::format_size(n)
            ));
        } else if self.bytes > 0 {
            parts.push(cloud::format_size(self.bytes));
        }
        if self.rate > 0 {
            parts.push(format!("{}/s", cloud::format_size(self.rate)));
            if let Some(total) = self.total.filter(|&t| t > self.bytes) {
                let left = (total - self.bytes).div_ceil(self.rate);
                parts.push(if left >= 3600 {
                    tr!("{}h {}m left", left / 3600, left / 60 % 60)
                } else if left >= 60 {
                    tr!("{}m {}s left", left / 60, left % 60)
                } else {
                    tr!("{}s left", left)
                });
            }
        }
        parts.join("  ·  ")
    }
}

impl Running {
    fn start(cloud: Cloud, action: Action) -> Self {
        let control = TransferControl::default();
        let handle = control.clone();
        let total = match &action {
            Action::Download { item, .. } if item.kind != Kind::Folder => item.bytes,
            _ => None,
        };
        let progress = Arc::new(Mutex::new((0, total)));
        let slot = progress.clone();
        let (send, result) = mpsc::channel();
        thread::spawn(move || {
            let outcome = cloud.transfer(&action, &handle, |bytes, total| {
                if let Ok(mut value) = slot.lock() {
                    *value = (bytes, total);
                }
            });
            let _ = send.send(outcome);
        });
        Self {
            control,
            result,
            progress,
            meter: Meter::new(Instant::now(), total),
        }
    }

    fn poll(&mut self, now: Instant, paused: bool) -> Option<State> {
        match self.result.try_recv() {
            Ok(Ok(path)) => Some(State::Done(path)),
            Ok(Err(_)) if self.control.cancelled() => Some(State::Cancelled),
            Ok(Err(e)) if e.is::<PermissionRequired>() => Some(State::Failed(
                tr!("Authorize file management in Account, then retry.").into(),
            )),
            Ok(Err(e)) => Some(State::Failed(e.to_string())),
            Err(mpsc::TryRecvError::Disconnected) => Some(State::Failed(
                tr!("Transfer interrupted. Retry this item.").into(),
            )),
            Err(mpsc::TryRecvError::Empty) => {
                if let Ok(value) = self.progress.try_lock() {
                    self.meter.observe(now, value.0, value.1, paused);
                }
                None
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.control.cancel();
    }
}

impl Job {
    fn unfinished(&self) -> bool {
        matches!(self.state, State::Queued | State::Running(_))
    }

    fn row(&self, paused: bool) -> TransferItem {
        let (name, destination, upload) = match &self.action {
            Action::Download { item, directory } => {
                (item.name.clone(), directory.display().to_string(), false)
            }
            Action::Upload { path, .. } => (
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                self.destination
                    .as_ref()
                    .map_or(tr!("My Drive"), Entry::display_name)
                    .to_owned(),
                true,
            ),
            _ => unreachable!(),
        };
        let (status, info, progress) = match &self.state {
            State::Queued => (
                if paused { tr!("Paused") } else { tr!("Queued") },
                String::new(),
                -1.,
            ),
            State::Running(r) => (
                if r.control.cancelled() {
                    tr!("Cancelling")
                } else if paused {
                    tr!("Paused")
                } else if upload {
                    tr!("Uploading")
                } else {
                    tr!("Downloading")
                },
                if upload && r.meter.bytes == 0 {
                    tr!("Waiting for upload progress from PikPak").into()
                } else {
                    r.meter.label()
                },
                if upload && r.meter.bytes == 0 {
                    -1.
                } else {
                    r.meter.fraction()
                },
            ),
            State::Done(path) => (
                tr!("Complete"),
                path.as_ref()
                    .map_or_else(|| tr!("Sent to PikPak").into(), |p| p.display().to_string()),
                1.,
            ),
            State::Failed(error) => (tr!("Failed"), error.clone(), -1.),
            State::Cancelled => (tr!("Cancelled"), String::new(), -1.),
        };
        TransferItem {
            id: self.id,
            name: name.into(),
            upload,
            destination: destination.into(),
            status: status.into(),
            info: info.into(),
            progress,
            can_cancel: self.unfinished()
                && !matches!(&self.state,State::Running(r) if r.control.cancelled()),
            can_retry: matches!(self.state, State::Failed(_) | State::Cancelled),
            can_open: matches!(&self.state, State::Done(Some(path)) if direct_open(path) || matches!(&self.action, Action::Download { item, .. } if item.kind == Kind::Folder)),
            saved: matches!(self.state, State::Done(Some(_))),
            failed: matches!(self.state, State::Failed(_)),
        }
    }
}

impl Queue {
    pub(super) fn has_unfinished(&self) -> bool {
        self.jobs.iter().any(Job::unfinished)
    }
    pub(super) fn running(&self) -> bool {
        self.jobs
            .iter()
            .any(|j| matches!(j.state, State::Running(_)))
    }

    fn add(&mut self, actions: Vec<Action>, target: Option<Entry>) {
        for action in actions {
            self.next += 1;
            let destination = matches!(action, Action::Upload { .. })
                .then(|| target.clone())
                .flatten();
            self.jobs.push(Job {
                id: self.next,
                action,
                destination,
                state: State::Queued,
            });
        }
    }

    fn pause(&mut self) {
        self.paused = !self.paused;
        for job in &mut self.jobs {
            if let State::Running(run) = &mut job.state {
                run.control.set_paused(self.paused);
                run.meter
                    .observe(Instant::now(), run.meter.bytes, None, true);
            }
        }
    }

    fn cancel(&mut self, id: i32) {
        for job in self.jobs.iter_mut().filter(|j| j.id == id || id == 0) {
            match &job.state {
                State::Running(run) => run.control.cancel(),
                State::Queued => job.state = State::Cancelled,
                _ => {}
            }
        }
        if !self.has_unfinished() {
            self.paused = false;
        }
    }

    fn retry(&mut self, id: i32) {
        for job in &mut self.jobs {
            if job.id == id && matches!(job.state, State::Cancelled | State::Failed(_))
                || id == 0 && matches!(job.state, State::Failed(_))
            {
                job.state = State::Queued;
            }
        }
    }

    pub(super) fn present(&self, app: &Workspace) {
        let ui = app.global::<Transfers>();
        let waiting = self.jobs.iter().filter(|j| j.unfinished()).count();
        let failed = self
            .jobs
            .iter()
            .filter(|j| matches!(j.state, State::Failed(_)))
            .count();
        let done = self
            .jobs
            .iter()
            .filter(|j| matches!(j.state, State::Done(_)))
            .count();
        ui.set_count(waiting as i32);
        ui.set_failed(failed as i32);
        ui.set_completed(done as i32);
        ui.set_paused(self.paused);
        ui.set_rows(model(
            self.jobs.iter().map(|j| j.row(self.paused)).collect(),
        ));
    }

    fn poll(&mut self, app: &Workspace, cloud: &Cloud, allowed: bool) {
        let now = Instant::now();
        if self
            .last_poll
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(250))
        {
            return;
        }
        self.last_poll = Some(now);
        if let Some(rx) = &self.opener
            && let Ok(ok) = rx.try_recv()
        {
            self.opener = None;
            if !ok {
                app.global::<Transfers>().set_message(
                    tr!(
                        "Could not open the saved path. Check the file and its default application."
                    )
                    .into(),
                );
            }
        }
        let mut dirty = false;
        if let Some(job) = self
            .jobs
            .iter_mut()
            .find(|j| matches!(j.state, State::Running(_)))
        {
            let State::Running(run) = &mut job.state else {
                unreachable!()
            };
            dirty = app.global::<Transfers>().get_shown() && !self.paused;
            if let Some(outcome) = run.poll(now, self.paused) {
                if let Some(target) = &job.destination
                    && !self.refresh.iter().any(|d| d.id == target.id)
                {
                    self.refresh.push(target.clone());
                }
                job.state = outcome;
                dirty = true;
                if !self.has_unfinished() {
                    self.paused = false;
                }
            }
        }
        if allowed
            && !self.paused
            && !self.running()
            && let Some(job) = self
                .jobs
                .iter_mut()
                .find(|j| matches!(j.state, State::Queued))
        {
            job.state = State::Running(Running::start(cloud.clone(), job.action.clone()));
            dirty = true;
        }
        if dirty {
            self.present(app);
        }
    }

    fn open(&mut self, id: i32, folder: bool) {
        let Some(Job {
            state: State::Done(Some(path)),
            ..
        }) = self.jobs.iter().find(|j| j.id == id)
        else {
            return;
        };
        let path = path.clone();
        let (tx, rx) = mpsc::channel();
        self.opener = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(open_download(&path, folder).is_ok());
        });
    }
}

fn direct_open(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "mp4"
            | "m4v"
            | "mkv"
            | "avi"
            | "webm"
            | "mov"
            | "flv"
            | "wmv"
            | "mpg"
            | "mpeg"
            | "ts"
            | "m2ts"
            | "3gp"
            | "ogv"
            | "mp3"
            | "wav"
            | "flac"
            | "aac"
            | "m4a"
            | "opus"
            | "ogg"
            | "wma"
            | "aiff"
            | "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "avif"
            | "heic"
            | "bmp"
            | "tif"
            | "tiff"
            | "pdf"
            | "txt"
            | "epub"
            | "srt"
            | "vtt"
            | "ass"
            | "docx"
            | "xlsx"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
    )
}

fn open_download(path: &Path, folder: bool) -> Result<()> {
    use gio::prelude::FileExt;
    let target = if folder {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let meta = std::fs::symlink_metadata(target)?;
    anyhow::ensure!(
        !crate::platform::is_link(&meta) && (meta.is_file() || meta.is_dir()),
        tr!("Invalid destination")
    );
    anyhow::ensure!(
        meta.is_dir() || direct_open(target),
        tr!("Open the containing folder instead")
    );
    gio::AppInfo::launch_default_for_uri(
        &gio::File::for_path(target).uri(),
        None::<&gio::AppLaunchContext>,
    )?;
    Ok(())
}

impl Controller {
    pub(super) fn queue_transfers(
        &mut self,
        app: &Workspace,
        actions: Vec<Action>,
        target: Option<Entry>,
    ) {
        self.transfers.add(actions, target);
        self.close_tools(app, false);
        self.show_transfers(app);
    }

    fn show_transfers(&self, app: &Workspace) {
        let ui = app.global::<Transfers>();
        ui.set_message("".into());
        self.transfers.present(app);
        ui.set_shown(true);
    }

    pub(super) fn block_transfer_close(&self, app: &Workspace) -> bool {
        if !self.transfers.has_unfinished() {
            return false;
        }
        self.show_transfers(app);
        app.global::<Transfers>().set_message(
            tr!("Transfers are still queued. Wait for completion or cancel them here before closing.")
                .into(),
        );
        true
    }

    pub(super) fn tick_transfers(&mut self, app: &Workspace) {
        if self.account.is_none() {
            return;
        }
        let available = !app.global::<Tools>().get_working();
        self.transfers.poll(app, &self.cloud, available);
        if available
            && !self.busy
            && !app.get_modal_open()
            && !self.fetching_more
            && let Some(target) = self.transfers.refresh.pop()
        {
            self.library.destination(target.clone(), app);
            let change = tabs::Change::new(
                Tool::Upload,
                &[],
                Some(&target),
                &self.location,
                &self.gallery,
                &self.folders,
            );
            self.catalog.invalidate(app);
            if let Some(folder) = self.folders.get_mut(&target.id) {
                folder.loaded = false;
                folder.cursor.clear();
            }
            self.invalidate_visits(app, &change);
        }
    }
    pub(super) fn bind_transfers(app: &Workspace, owner: std::rc::Weak<RefCell<Self>>) {
        let ui = app.global::<Transfers>();
        macro_rules! bind {
            ($name:ident, |$s:ident,$a:ident $(,$arg:ident)*| $body:block) => {{
                let state=owner.clone();let weak=app.as_weak();
                ui.$name(move |$($arg),*| {
                    if let (Some(state),Some($a))=(state.upgrade(),weak.upgrade()){
                        let $s=&mut *state.borrow_mut();
                        $body
                        $s.transfers.present(&$a);
                    }
                });
            }}
        }
        bind!(on_show, |s, a| {
            s.show_transfers(&a);
        });
        bind!(on_hide, |_s, a| {
            a.global::<Transfers>().set_shown(false);
            a.invoke_focus_library();
        });
        bind!(on_pause, |s, _a| {
            s.transfers.pause();
        });
        bind!(on_cancel, |s, _a, id| {
            s.transfers.cancel(id);
        });
        bind!(on_retry, |s, _a, id| {
            s.transfers.retry(id);
        });
        bind!(on_clear, |s, _a| {
            s.transfers
                .jobs
                .retain(|j| !matches!(j.state, State::Done(_) | State::Cancelled));
        });
        bind!(on_open, |s, a, id, folder| {
            a.global::<Transfers>().set_message("".into());
            s.transfers.open(id, folder);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_document_and_media_downloads_offer_direct_open() {
        for file in [
            "a.js",
            "test.mp4.scr",
            "run.vbs",
            "link.desktop",
            "unknown",
            "x.wsf",
            "open.app",
        ] {
            assert!(!direct_open(Path::new(file)));
        }
        assert!(direct_open(Path::new("clip (1).MP4")));
    }

    fn upload(path: &str) -> Action {
        Action::Upload {
            path: path.into(),
            parent: String::new(),
        }
    }
    #[test]
    fn cancel_all_then_retry_failed_does_not_restart_cancelled_or_finished_jobs() {
        let mut q = Queue::default();
        q.add(vec![upload("a"), upload("b"), upload("c")], None);
        q.jobs[0].state = State::Done(None);
        q.jobs[1].state = State::Failed("Interrupted".into());
        q.pause();
        q.cancel(0);
        assert!(!q.has_unfinished() && !q.paused);
        q.retry(0);
        assert!(matches!(q.jobs[0].state, State::Done(_)));
        assert!(matches!(q.jobs[1].state, State::Queued));
        assert!(matches!(q.jobs[2].state, State::Cancelled));
        q.retry(3);
        assert!(matches!(q.jobs[2].state, State::Queued));
    }
    #[test]
    fn speed_and_eta_use_only_observed_progress() {
        let start = Instant::now();
        let mut meter = Meter::new(start, Some(3000));
        assert!(!meter.label().contains("/s"));
        meter.observe(start + Duration::from_secs(1), 1000, None, false);
        assert!(meter.label().contains("2s left"));
        meter.observe(start + Duration::from_secs(2), 1000, None, true);
        assert!(!meter.label().contains("/s"));
        meter.observe(start + Duration::from_secs(3), 3000, None, false);
        assert!(meter.fraction() < 1.);
    }
}
