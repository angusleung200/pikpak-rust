use super::*;
use crate::media::{
    Control, Playback, Player,
    captions::Captions,
    quality::{self, Check, Checked, Choice},
};
const RATES: [f64; 6] = [1.0, 0.5, 0.75, 1.25, 1.5, 2.0];
use std::rc::Weak;

enum Response {
    Source(Result<Sources>),
    Picture(Result<Pixels>),
}

// The slider shows the requested position until the decoder catches up.
// Rapid relative jumps accumulate here and go out as one absolute seek.
struct PendingSeek {
    target: f32,
    dispatch: Instant,
    sent: bool,
}

impl PendingSeek {
    fn new(seconds: f32, duration: f32, now: Instant, relative: bool) -> Self {
        Self {
            target: seconds.clamp(0.0, duration),
            dispatch: if relative {
                now + Duration::from_millis(110)
            } else {
                now
            },
            sent: false,
        }
    }

    fn take_due(&mut self, now: Instant) -> Option<f32> {
        if self.sent || now < self.dispatch {
            return None;
        }
        self.sent = true;
        Some(self.target)
    }

    fn settled(&self, position: f32, now: Instant) -> bool {
        self.sent
            && ((position - self.target).abs() < 0.75
                || now.saturating_duration_since(self.dispatch) >= Duration::from_secs(5))
    }
}

// An open file owns its decoder, outstanding request and queue. Closing it drops
// the receiver, so a slow source request cannot start playback in another window.
#[derive(Default)]
pub(super) struct Session {
    window: Option<FileWindow>,
    pending: Option<mpsc::Receiver<Response>>,
    player: Option<Player>,
    paused: bool,
    scrub_hold: bool,
    timeline: timeline::Timeline,
    serial: u64,
    current: Option<Entry>,
    pub(super) queue: Vec<Entry>,
    pub(super) queue_location: Option<Location>,
    sources: Option<Sources>,
    choices: Vec<Choice>,
    quality_index: usize,
    choices_rx: Option<mpsc::Receiver<Vec<Choice>>>,
    checking: Option<Check>,
    local_index: Option<usize>,
    captions: Captions,
    caption_rx: Option<mpsc::Receiver<Result<Option<Captions>>>>,
    rate_pending: bool,
    reported: Option<i32>,
    ignore_history: bool,
    finished: bool,
    next_at: Option<Instant>,
    resume_until: Option<Instant>,
    resume_deadline: Option<Instant>,
    rollback: Option<(usize, f32)>,
    resume_at: Option<f32>,
    seek: Option<PendingSeek>,
    player_failed: bool,
}

impl Session {
    fn transport<'a>(&'a self, app: &'a Workspace) -> Transport<'a> {
        match &self.window {
            Some(window) => window.global(),
            None => app.global(),
        }
    }

    fn command(&self, request: Control) {
        if let Some(player) = &self.player {
            let _ = player.commands.send(request);
        }
    }

    pub(super) fn update_queue(&mut self, items: &[Entry]) {
        self.queue = items
            .iter()
            .filter(|item| matches!(item.kind, Kind::Video | Kind::Audio))
            .cloned()
            .collect();
    }

    pub(super) fn update_queue_controls(&self, app: &Workspace) {
        let deck = self.transport(app);
        deck.set_can_previous(self.adjacent(-1).is_some());
        deck.set_can_next(self.adjacent(1).is_some());
        deck.set_playlist(model(
            self.queue
                .iter()
                .map(|e| SharedString::from(e.name.as_str()))
                .collect(),
        ));
        deck.set_queue_index(
            self.current
                .as_ref()
                .and_then(|entry| self.queue.iter().position(|e| e.id == entry.id))
                .map(|i| i as i32)
                .unwrap_or(-1),
        );
    }

    fn request_source(
        &mut self,
        app: &Workspace,
        entry: Entry,
        cloud: Cloud,
        http: reqwest::blocking::Client,
    ) {
        self.serial += 1;
        self.command(Control::Stop);
        self.timeline = timeline::Timeline::default();
        self.current = Some(entry.clone());
        self.update_queue_controls(app);
        self.paused = false;
        self.scrub_hold = false;
        self.sources = None;
        self.player_failed = false;
        self.choices.clear();
        self.quality_index = 0;
        self.checking = None;
        self.local_index = None;
        self.choices_rx = None;
        self.captions = Captions::default();
        self.caption_rx = None;
        self.reported = None;
        self.rollback = None;
        self.finished = false;
        self.ignore_history = false;
        self.next_at = None;
        self.rate_pending = true;
        if entry.kind == Kind::Video {
            let (send, recv) = mpsc::channel();
            self.choices_rx = Some(recv);
            let cli = cloud.clone();
            let file = entry.id.clone();
            thread::spawn(move || {
                let _ = send.send(quality::list(&cli, &file).unwrap_or_default());
            });
        }
        self.seek = None;
        if self.window.is_none() {
            app.set_show_detail(true);
            app.set_has_media(true);
            app.set_show_player(true);
            app.set_compact_detail(true);
            app.invoke_focus_player();
            app.set_playing_id(entry.id.as_str().into());
        }
        let deck = self.transport(app);
        deck.set_caption("".into());
        deck.set_caption_name("".into());
        deck.set_next_in(0);
        deck.set_quality_note("".into());
        deck.set_can_prepare(false);
        deck.set_checking(false);
        deck.set_resume_from(self.resume_at.map(clock).unwrap_or_default().into());
        deck.set_picture_mode(entry.kind == Kind::Image);
        deck.set_audio_only(entry.kind == Kind::Audio);
        deck.set_source_failed(false);
        deck.set_scrubbing(false);
        deck.set_quality_index(0);
        deck.set_audio_index(0);
        deck.set_sub_index(0);
        deck.set_player_title(entry.name.as_str().into());
        deck.set_player_status("Opening…".into());
        deck.set_buffer_percent(100);
        deck.set_loading_source(true);
        deck.set_preview_second(-1);
        deck.set_preview_frame(Image::default());
        deck.set_preview_failed(false);
        deck.set_show_frame(false);
        deck.set_frame(Image::default());
        deck.set_audio(model(Vec::new()));
        deck.set_subtitles(model(Vec::new()));
        deck.set_qualities(model(Vec::new()));
        deck.set_is_playing(entry.kind != Kind::Image);
        deck.set_position(0.0);
        deck.set_duration(0.0);
        let (output, incoming) = mpsc::channel();
        self.pending = Some(incoming);
        thread::spawn(move || {
            let source = cloud.sources(&entry.id);
            let response = if entry.kind == Kind::Image {
                Response::Picture(source.and_then(|sources| {
                    let url = sources
                        .original
                        .ok_or_else(|| anyhow::anyhow!("Full image unavailable"))?;
                    remote_image(&http, url, 1920, 1080)
                }))
            } else {
                Response::Source(source)
            };
            let _ = output.send(response);
        });
    }

    fn play_source(&mut self, app: &Workspace) {
        self.resume_deadline = self
            .resume_at
            .map(|_| Instant::now() + Duration::from_secs(12));
        if let Some(sources) = &self.sources {
            if let Some(url) = self
                .choices
                .get(self.quality_index)
                .map(|choice| choice.url.clone())
            {
                let deck = self
                    .window
                    .as_ref()
                    .map(|w| w.global::<Transport>())
                    .unwrap_or_else(|| app.global());
                let mut previews = Vec::new();
                if !deck.get_audio_only() {
                    previews.push(url.clone());
                    for other in sources.original.iter().chain(sources.stream.iter()) {
                        if *other != url {
                            previews.push(other.clone());
                        }
                    }
                }
                self.timeline.reset(&deck, previews);
                if self.player.is_none() {
                    let level = self.transport(app).get_audio_level();
                    self.player = Some(Player::start());
                    self.command(Control::Volume(level));
                }
                self.command(Control::Open {
                    serial: self.serial,
                    url,
                    paused: self.paused || self.resume_at.is_some(),
                });
            } else {
                self.player_failed = true;
                self.transport(app)
                    .set_player_status("PikPak did not return a playable source.".into());
            }
        }
    }

    fn clear_subtitle(&mut self, app: &Workspace) {
        self.captions = Captions::default();
        self.caption_rx = None;
        let deck = self.transport(app);
        deck.set_caption("".into());
        deck.set_caption_name("".into());
    }

    fn adjacent(&self, offset: isize) -> Option<&Entry> {
        let current = self.current.as_ref()?;
        let index = self.queue.iter().position(|entry| entry.id == current.id)?;
        self.queue.get(index.checked_add_signed(offset)?)
    }

    fn stop(&mut self, app: &Workspace) {
        self.serial += 1;
        self.pending = None;
        self.choices.clear();
        self.checking = None;
        self.local_index = None;
        self.choices_rx = None;
        self.caption_rx = None;
        self.captions = Captions::default();
        self.next_at = None;
        self.player = None;
        self.timeline = timeline::Timeline::default();
        self.current = None;
        self.sources = None;
        self.queue.clear();
        self.queue_location = None;
        self.player_failed = false;
        self.resume_at = None;
        self.seek = None;
        self.scrub_hold = false;
        if let Some(window) = &self.window {
            let _ = window.hide();
            return;
        }
        let deck = self.transport(app);
        if deck.get_fullscreen_player() {
            deck.set_fullscreen_player(false);
            app.window().set_fullscreen(false);
        }
        deck.set_frame(Image::default());
        deck.set_preview_frame(Image::default());
        deck.set_show_frame(false);
        deck.set_scrubbing(false);
        deck.set_source_failed(false);
        deck.set_qualities(model(Vec::new()));
        deck.set_audio(model(Vec::new()));
        deck.set_subtitles(model(Vec::new()));
        deck.set_is_playing(false);
        deck.set_position(0.0);
        deck.set_duration(0.0);
        app.set_has_media(false);
        app.set_show_player(false);
        app.set_compact_detail(false);
        app.set_playing_id("".into());
    }

    fn seek_to(&mut self, app: &Workspace, seconds: f32, relative: bool) {
        let deck = self.transport(app);
        let duration = deck.get_duration();
        if self.player_failed || self.player.is_none() || duration <= 0.0 || !seconds.is_finite() {
            return;
        }
        let target = if relative {
            deck.get_position() + seconds
        } else {
            seconds
        };
        let seek = PendingSeek::new(target, duration, Instant::now(), relative);
        deck.set_next_in(0);
        deck.set_resume_from("".into());
        deck.set_position(seek.target);
        deck.set_player_status("Seeking…".into());
        self.seek = Some(seek);
        self.next_at = None;
        self.finished = false;
        self.resume_until = None;
    }

    fn publish_choices(&self, app: &Workspace) {
        let deck = self.transport(app);
        deck.set_qualities(model(
            self.choices
                .iter()
                .map(|q| SharedString::from(q.label.as_str()))
                .collect(),
        ));
        deck.set_quality_index(self.quality_index as i32);
    }

    fn quality(&mut self, app: &Workspace, index: usize, prepare: bool) {
        let Some(choice) = self.choices.get(index) else {
            return;
        };
        let deck = self.transport(app);
        let duration = deck.get_duration();
        deck.set_quality_index(self.quality_index as i32);
        deck.set_can_prepare(false);
        if index == self.quality_index {
            deck.set_quality_note("".into());
            return;
        }
        deck.set_checking(true);
        deck.set_quality_note(if prepare {
            "Preparing temporary copy…".into()
        } else {
            format!("Checking {}…", choice.label).into()
        });
        self.checking = Some(Check::start(index, choice.url.clone(), duration, prepare));
        self.local_index = None;
    }

    fn extras(&mut self, app: &Workspace) {
        if self.sources.is_some()
            && let Some(rx) = self.choices_rx.take()
        {
            match rx.try_recv() {
                Ok(choices) => {
                    for q in choices {
                        if self.choices.iter().all(|c| c.url != q.url) {
                            self.choices.push(q);
                        }
                    }
                    self.publish_choices(app);
                }
                Err(mpsc::TryRecvError::Empty) => self.choices_rx = Some(rx),
                _ => {}
            }
        }
        if let Some(check) = self.checking.take() {
            let index = check.index;
            let deck = self.transport(app);
            let result = check.incoming.try_iter().last();
            match result {
                None => self.checking = Some(check),
                Some(Checked::Progress(percent)) => {
                    deck.set_quality_note(format!("Preparing… {percent}%").into());
                    self.checking = Some(check);
                }
                Some(Checked::Failed(message)) => {
                    deck.set_checking(false);
                    deck.set_quality_note(message.into());
                }
                Some(Checked::Local(size)) => {
                    deck.set_checking(false);
                    deck.set_can_prepare(true);
                    deck.set_quality_note(
                        format!(
                            "{} needs a temporary download ({size}) to seek.",
                            self.choices[index].label
                        )
                        .into(),
                    );
                    self.local_index = Some(index);
                }
                Some(Checked::Ready(local)) => {
                    let position = deck.get_position();
                    deck.set_checking(false);
                    deck.set_quality_note("".into());
                    deck.set_quality_index(index as i32);
                    deck.set_audio_index(0);
                    deck.set_sub_index(0);
                    deck.set_player_status("Switching quality…".into());
                    deck.set_loading_source(true);
                    deck.set_buffer_percent(100);
                    deck.set_source_failed(false);
                    deck.set_scrubbing(false);
                    if let Some((dir, url)) = local {
                        self.choices[index].local = Some(dir);
                        self.choices[index].url = url;
                    }
                    self.rollback = Some((self.quality_index, position));
                    self.quality_index = index;
                    self.seek = None;
                    self.player_failed = false;
                    self.serial += 1;
                    self.resume_at = Some(position);
                    self.rate_pending = true;
                    self.play_source(app);
                }
            }
        }
        if let Some(rx) = self.caption_rx.take() {
            match rx.try_recv() {
                Ok(Ok(Some(captions))) => {
                    let deck = self.transport(app);
                    deck.set_sub_index(0);
                    deck.set_caption_name(captions.name.as_str().into());
                    deck.invoke_feedback("Subtitles loaded".into());
                    self.command(Control::Subtitle(0));
                    self.captions = captions;
                }
                Ok(Err(_)) => self
                    .transport(app)
                    .invoke_feedback("Check the SRT / VTT file".into()),
                Err(mpsc::TryRecvError::Empty) => self.caption_rx = Some(rx),
                _ => {}
            }
        }
    }

    fn after_tick(&mut self, app: &Workspace, library: &mut library::Library) -> Option<Entry> {
        let item = self.current.as_ref()?;
        if !matches!(item.kind, Kind::Video | Kind::Audio) {
            return None;
        }
        let deck = self.transport(app);
        let pos = deck.get_position();
        let duration = deck.get_duration();
        let mode = deck.get_play_mode();
        if self.next_at.is_none() && deck.get_next_in() > 0 {
            deck.set_next_in(0);
        }
        if !self.captions.name.is_empty() {
            let text = self.captions.at(pos);
            if deck.get_caption() != text {
                deck.set_caption(text.into());
            }
        }
        if !deck.get_resume_from().is_empty()
            && self.resume_until.is_some_and(|end| Instant::now() >= end)
        {
            deck.set_resume_from("".into());
        }
        if self.finished
            || (!self.ignore_history
                && !self.player_failed
                && self.resume_at.is_none()
                && self.seek.is_none()
                && duration > 0.
                && pos >= 1.
                && self.reported != Some(pos as i32))
        {
            library.remember(item, pos, duration, self.finished);
            self.reported = Some(pos as i32);
            if self.finished {
                self.finished = false;
                self.ignore_history = true;
                if mode == 2 {
                    self.paused = false;
                    self.ignore_history = false;
                    self.command(Control::SetPlaying(true));
                } else if mode == 3 || (mode == 0 && self.adjacent(1).is_some()) {
                    self.next_at = Some(Instant::now() + Duration::from_secs(5));
                }
            }
        }
        if let Some(when) = self.next_at {
            let left = when
                .saturating_duration_since(Instant::now())
                .as_secs_f32()
                .ceil() as i32;
            let deck = self.transport(app);
            if deck.get_next_in() != left {
                deck.set_next_in(left);
            }
            if left == 0 {
                self.next_at = None;
                return self
                    .adjacent(1)
                    .or_else(|| if mode == 3 { self.queue.first() } else { None })
                    .cloned();
            }
        }
        None
    }

    fn receive(&mut self, app: &Workspace, response: Response) {
        match response {
            Response::Source(result) => match result {
                Ok(sources) => {
                    if let Some(stream) = &sources.stream {
                        let label = if sources.resolution.is_empty() {
                            "Streaming".to_owned()
                        } else {
                            format!("Auto · {}", sources.resolution)
                        };
                        self.choices.push(Choice::new(label, stream.clone()));
                    }
                    if let Some(original) = &sources.original
                        && sources.stream != sources.original
                    {
                        self.choices
                            .push(Choice::new("Original".into(), original.clone()));
                    }
                    self.publish_choices(app);
                    self.sources = Some(sources);
                    self.play_source(app);
                }
                Err(error) => {
                    self.player_failed = true;
                    self.transport(app)
                        .set_player_status(error.to_string().into());
                }
            },
            Response::Picture(result) => match result {
                Ok(pixels) => {
                    self.transport(app).set_frame(to_image(&pixels));
                    self.transport(app).set_show_frame(true);
                    self.transport(app).set_loading_source(false);
                    self.transport(app)
                        .set_player_status("Image preview".into());
                }
                Err(_) => {
                    self.player_failed = true;
                    self.transport(app)
                        .set_player_status("Image preview unavailable.".into());
                }
            },
        }
        self.transport(app).set_source_failed(self.player_failed);
    }

    fn tick(&mut self, app: &Workspace) {
        if let Some(pending) = self.pending.take() {
            match pending.try_recv() {
                Ok(response) => self.receive(app, response),
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(pending),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.player_failed = true;
                    self.transport(app).set_source_failed(true);
                    self.transport(app)
                        .set_player_status("Could not open the file.".into());
                }
            }
        }
        if self.current.is_some() {
            let deck = self.transport(app);
            let playing = !self.paused && !self.player_failed && !deck.get_picture_mode();
            if deck.get_is_playing() != playing {
                deck.set_is_playing(playing);
            }
        }
        self.extras(app);
        if self.resume_deadline.is_some_and(|d| Instant::now() > d) {
            if let Some((index, position)) = self.rollback.take() {
                self.quality_index = index;
                self.resume_at = Some(position);
                self.seek = None;
                self.serial += 1;
                self.publish_choices(app);
                self.play_source(app);
                self.transport(app)
                    .invoke_feedback("Restored previous quality".into());
                return;
            }
            self.resume_deadline = None;
            self.resume_at = None;
            self.transport(app).set_resume_from("".into());
            self.transport(app).set_loading_source(false);
            self.transport(app)
                .invoke_feedback("Resume unavailable".into());
            self.command(Control::SetPlaying(!self.paused));
        }
        let Some(player) = &self.player else { return };
        while let Ok(update) = player.states.try_recv() {
            match update {
                Playback::Status {
                    serial,
                    position,
                    duration,
                    buffer_percent,
                    message,
                } if serial == self.serial => {
                    let deck = self.transport(app);
                    deck.set_buffer_percent(buffer_percent);
                    if deck.get_audio_only() && (duration > 0.0 || position > 0.0) {
                        deck.set_loading_source(false);
                    }
                    if duration > 0.0 {
                        deck.set_duration(duration);
                    }
                    if duration > 0. && self.rate_pending {
                        let speed = deck.get_speed_index() as usize;
                        if speed > 0
                            && let Some(rate) = RATES.get(speed)
                        {
                            self.command(Control::Speed(*rate));
                        }
                        self.rate_pending = false;
                    }
                    if duration > 0.0
                        && let Some(resume) = self.resume_at.take()
                    {
                        self.seek = Some(PendingSeek::new(resume, duration, Instant::now(), false));
                        self.resume_until = Some(Instant::now() + Duration::from_secs(8));
                    }
                    if self.resume_at.is_some()
                        || self
                            .seek
                            .as_ref()
                            .is_some_and(|seek| !seek.settled(position, Instant::now()))
                    {
                        continue;
                    }
                    self.seek = None;
                    self.resume_deadline = None;
                    self.rollback = None;
                    let deck = self.transport(app);
                    deck.set_position(position);
                    deck.set_player_status(message.into());
                }
                Playback::RateFailed { serial } if serial == self.serial => {
                    self.transport(app).set_speed_index(0);
                    self.transport(app)
                        .invoke_feedback("Speed unavailable".into());
                }
                Playback::Ended { serial } if serial == self.serial => {
                    self.finished = true;
                    self.paused = true;
                    self.transport(app).set_is_playing(false);
                }
                Playback::SeekFailed { serial } if serial == self.serial => {
                    self.seek = None;
                    if self.rollback.is_some() {
                        self.resume_deadline = Some(Instant::now());
                        return;
                    }
                    self.transport(app)
                        .invoke_feedback("Cannot seek this stream".into());
                }
                Playback::Tracks {
                    serial,
                    audio,
                    subtitles,
                } if serial == self.serial => {
                    self.transport(app)
                        .set_audio(model(audio.into_iter().map(SharedString::from).collect()));
                    self.transport(app).set_subtitles(model(
                        subtitles.into_iter().map(SharedString::from).collect(),
                    ));
                }
                Playback::Failed { serial, message } if serial == self.serial => {
                    self.seek = None;
                    if self.rollback.is_some() {
                        self.resume_deadline = Some(Instant::now());
                        return;
                    }
                    self.resume_deadline = None;
                    self.player_failed = true;
                    self.transport(app).set_is_playing(false);
                    self.transport(app).set_player_status(message.into());
                }
                _ => {}
            }
        }
        if let Some(target) = self
            .seek
            .as_mut()
            .and_then(|seek| seek.take_due(Instant::now()))
        {
            self.command(Control::Seek(target));
            if !self.paused && !self.scrub_hold {
                self.command(Control::SetPlaying(true));
            }
        }
        // Hold audio and video together during a drag. On release the seek
        // goes first, and only a previously playing session resumes.
        let hold = self.transport(app).get_scrubbing() && !self.paused && !self.player_failed;
        if hold != self.scrub_hold {
            self.scrub_hold = hold;
            if !self.paused && !self.player_failed {
                self.command(Control::SetPlaying(!hold));
            }
        }
        let frame = player
            .frame
            .try_lock()
            .ok()
            .and_then(|mut frame| frame.take());
        if let Some(frame) = frame
            && frame.serial == self.serial
        {
            self.timeline.record(frame.second, &frame.pixels);
            self.transport(app).set_frame(to_image(&frame.pixels));
            self.transport(app).set_show_frame(true);
            self.transport(app).set_loading_source(false);
        }
        let deck = self
            .window
            .as_ref()
            .map(|w| w.global::<Transport>())
            .unwrap_or_else(|| app.global());
        let visible = self.window.is_some() || app.get_player_visible();
        self.timeline.tick(&deck, visible && !self.player_failed);
        if self.transport(app).get_source_failed() != self.player_failed {
            self.transport(app).set_source_failed(self.player_failed);
        }
    }
}

fn clock(seconds: f32) -> String {
    let seconds = seconds.max(0.0) as u64;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

impl Controller {
    fn session(&mut self, id: u64) -> Option<&mut Session> {
        if id == 0 {
            Some(&mut self.inline)
        } else {
            self.viewers.get_mut(&id)
        }
    }

    fn close_player(&mut self, app: &Workspace, id: u64) {
        if id == 0 {
            self.inline.stop(app);
        } else if let Some(mut item) = self.viewers.remove(&id) {
            item.stop(app);
        }
    }

    pub(super) fn close_players(&mut self, app: &Workspace) {
        self.inline.stop(app);
        for (_, mut item) in self.viewers.drain() {
            item.stop(app);
        }
    }

    pub(super) fn tick_players(&mut self, app: &Workspace) {
        let mut advance = None;
        for (id, item) in self
            .viewers
            .iter_mut()
            .map(|(id, s)| (*id, s))
            .chain(std::iter::once((0, &mut self.inline)))
        {
            item.tick(app);
            if let Some(entry) = item.after_tick(app, &mut self.library) {
                advance = Some((id, entry));
            }
        }
        if let Some((id, entry)) = advance {
            self.play_entry(app, id, entry);
        }
    }

    fn pause_others(&mut self, id: u64) {
        for (other, session) in self
            .viewers
            .iter_mut()
            .map(|(id, s)| (*id, s))
            .chain(std::iter::once((0, &mut self.inline)))
        {
            if other != id && session.next_at.take().is_some() {
                session.paused = true;
            }
            if other != id
                && !session.paused
                && session
                    .current
                    .as_ref()
                    .is_some_and(|entry| matches!(entry.kind, Kind::Audio | Kind::Video))
            {
                session.paused = true;
                session.command(Control::SetPlaying(false));
            }
        }
    }

    pub(super) fn forget_current(&mut self, id: &str) {
        for item in self
            .viewers
            .values_mut()
            .chain(std::iter::once(&mut self.inline))
        {
            if id.is_empty() || item.current.as_ref().is_some_and(|e| e.id == id) {
                item.ignore_history = true;
            }
        }
    }
    fn play_entry(&mut self, app: &Workspace, id: u64, entry: Entry) {
        if id == 0 && self.gallery.entries.iter().any(|e| e.id == entry.id) {
            self.select(app, Some(entry.clone()));
        }
        self.start_file(app, id, entry);
    }
    pub(super) fn subtitle(&mut self, app: &Workspace, id: u64, path: Option<PathBuf>) {
        let Some(session) = self.session(id) else {
            return;
        };
        if !session
            .current
            .as_ref()
            .is_some_and(|e| e.kind == Kind::Video)
        {
            self.notice(app, "Open a video before adding subtitles.".into());
            return;
        }
        let (tx, rx) = mpsc::channel();
        session.caption_rx = Some(rx);
        std::thread::spawn(move || {
            let path = path.or_else(|| {
                rfd::FileDialog::new()
                    .add_filter("Subtitles", &["srt", "vtt"])
                    .pick_file()
            });
            let _ = tx.send(path.as_deref().map(Captions::load).transpose());
        });
    }

    fn start_file(&mut self, app: &Workspace, id: u64, entry: Entry) {
        if matches!(entry.kind, Kind::Audio | Kind::Video) {
            self.pause_others(id);
        }
        let cloud = self.cloud.clone();
        let http = self.http.clone();
        let resume = self.library.position(&entry);
        let (speed, mode, fit) = (self.library.speed, self.library.mode, self.library.fit);
        let Some(session) = self.session(id) else {
            return;
        };
        session.resume_at = resume;
        session.resume_until = None;
        let deck = session.transport(app);
        deck.set_speed_index(speed);
        deck.set_play_mode(mode);
        deck.set_fit_mode(fit);
        session.request_source(app, entry, cloud, http);
    }

    pub(super) fn open_inline(&mut self, app: &Workspace, entry: Entry) {
        if self
            .inline
            .current
            .as_ref()
            .is_some_and(|current| current.id == entry.id)
            && self.inline.sources.is_some()
            && !self.inline.player_failed
        {
            if self.inline.paused {
                self.pause_others(0);
                self.inline.paused = false;
                self.inline.next_at = None;
                self.inline.ignore_history = false;
                self.inline.command(Control::SetPlaying(true));
            }
            app.set_show_player(true);
            app.set_compact_detail(true);
            app.set_show_detail(true);
            app.invoke_focus_player();
            return;
        }
        self.inline.queue_location = Some(self.location.clone());
        self.inline.update_queue(&self.gallery.entries);
        if !self.inline.queue.iter().any(|e| e.id == entry.id) {
            self.inline.queue_location = None;
            self.inline.update_queue(std::slice::from_ref(&entry));
        }
        self.start_file(app, 0, entry);
    }

    pub(super) fn open_window(
        &mut self,
        app: &Workspace,
        entry: Entry,
        state: Weak<RefCell<Self>>,
    ) -> Result<()> {
        if entry.kind == Kind::Folder {
            self.open_entry(app, entry);
            return Ok(());
        }
        let window = FileWindow::new()?;
        let details = entry.kind == Kind::File;
        window.set_details_only(details);
        if details {
            let mut metadata = vec![entry.kind.label().to_owned(), entry.size.clone()];
            let modified = entry.modified_label();
            if !modified.is_empty() {
                metadata.push(format!("Modified {modified}"));
            }
            metadata.retain(|s| !s.is_empty());
            window.set_metadata(metadata.join("  ·  ").into());
        }
        let deck = window.global::<Transport>();
        deck.set_player_title(entry.name.as_str().into());
        deck.set_audio_only(entry.kind == Kind::Audio);
        self.settings.volume.apply(&deck);
        self.next_window += 1;
        let id = self.next_window;
        Self::bind_transport(app, deck, id, state.clone());
        let owner = state.clone();
        window.window().on_close_requested(move || {
            if let Some(state) = owner.upgrade() {
                state.borrow_mut().viewers.remove(&id);
            }
            slint::CloseRequestResponse::HideWindow
        });
        let drop_state = state.clone();
        let drop_app = app.as_weak();
        window.window().on_winit_window_event(move |_, event| {
            if let WindowEvent::DroppedFile(path) = event
                && let (Some(state), Some(app)) = (drop_state.upgrade(), drop_app.upgrade())
            {
                state.borrow_mut().subtitle(&app, id, Some(path.clone()));
                return EventResult::PreventDefault;
            }
            EventResult::Propagate
        });
        let main = app.as_weak();
        window.on_download(move || {
            if let (Some(state), Some(app)) = (state.upgrade(), main.upgrade()) {
                let mut state = state.borrow_mut();
                let tools = app.global::<Tools>();
                if state.busy || tools.get_shown() || tools.get_working() {
                    state.notice(&app, "Finish the current action before downloading.".into());
                    return;
                }
                if let Some(entry) = state.viewers.get(&id).and_then(|s| s.current.clone()) {
                    state.close_player(&app, id);
                    state.select(&app, Some(entry));
                    state.show_tools(&app, Tool::Download);
                }
            }
        });
        window.show()?;
        self.select(app, Some(entry.clone()));
        let mut session = Session {
            window: Some(window),
            ..Session::default()
        };
        if matches!(entry.kind, Kind::Audio | Kind::Video) {
            session.queue_location = Some(self.location.clone());
            session.update_queue(&self.gallery.entries);
        }
        if details {
            session.current = Some(entry.clone());
        }
        self.viewers.insert(id, session);
        if !details {
            self.start_file(app, id, entry);
        }
        Ok(())
    }

    pub(super) fn bind_transport(
        app: &Workspace,
        deck: Transport,
        id: u64,
        owner: Weak<RefCell<Self>>,
    ) {
        macro_rules! bind {
            ($callback:ident, |$state:ident, $window:ident $(, $arg:ident)*| $body:block) => {{
                let owner = owner.clone();
                let weak = app.as_weak();
                deck.$callback(move |$($arg),*| {
                    if let (Some(owner), Some($window)) = (owner.upgrade(), weak.upgrade()) {
                        let $state = &mut *owner.borrow_mut();
                        $body
                    }
                });
            }};
        }

        deck.on_format_time(|seconds| clock(seconds).into());
        bind!(on_stop, |state, app| {
            state.close_player(&app, id);
        });
        bind!(on_toggle_play, |state, app| {
            let Some(session) = state.session(id) else {
                return;
            };
            if session.player_failed {
                if let Some(entry) = session.current.clone() {
                    state.start_file(&app, id, entry);
                }
            } else if !session.transport(&app).get_picture_mode() && session.current.is_some() {
                session.next_at = None;
                session.ignore_history = false;
                session.transport(&app).set_next_in(0);
                session.paused = !session.paused;
                let playing = !session.paused;
                let deck = session.transport(&app);
                deck.set_is_playing(playing);
                deck.invoke_feedback(if playing { "Play" } else { "Pause" }.into());
                session.command(Control::SetPlaying(playing && !session.scrub_hold));
                if playing {
                    state.pause_others(id);
                }
            }
        });
        bind!(on_fullscreen, |state, app| {
            let Some(session) = state.session(id) else {
                return;
            };
            let deck = session.transport(&app);
            let full = !deck.get_fullscreen_player();
            if let Some(viewer) = &session.window {
                viewer.window().set_fullscreen(full);
            } else {
                app.set_compact_detail(true);
                app.set_show_detail(true);
                app.invoke_focus_player();
                app.window().set_fullscreen(full);
            }
            deck.set_fullscreen_player(full);
        });
        bind!(on_change_quality, |state, app, index| {
            if let Some(session) = state.session(id) {
                session.quality(&app, index as usize, false);
            }
        });
        bind!(on_prepare_quality, |state, app| {
            if let Some(session) = state.session(id)
                && let Some(index) = session.local_index
            {
                session.quality(&app, index, true);
            }
        });
        bind!(on_cancel_quality, |state, app| {
            if let Some(session) = state.session(id) {
                session.checking = None;
                session.local_index = None;
                let deck = session.transport(&app);
                deck.set_can_prepare(false);
                deck.set_checking(false);
                deck.set_quality_note("".into());
            }
        });
        bind!(on_speed, |state, app, index| {
            if let Some(rate) = RATES.get(index as usize)
                && let Some(session) = state.session(id)
            {
                session.command(Control::Speed(*rate));
                session.transport(&app).set_speed_index(index);
                state.library.speed = index;
                state.library.changed();
            }
        });
        bind!(on_mode, |state, app, index| {
            state.library.mode = index;
            state.library.changed();
            if let Some(session) = state.session(id) {
                session.next_at = None;
                session.transport(&app).set_next_in(0);
            }
        });
        bind!(on_fit, |state, _app, index| {
            state.library.fit = index;
            state.library.changed();
        });
        bind!(on_load_subtitle, |state, app| {
            state.subtitle(&app, id, None);
        });
        bind!(on_clear_subtitle, |state, app| {
            if let Some(session) = state.session(id) {
                session.clear_subtitle(&app);
            }
        });
        bind!(on_cancel_next, |state, app| {
            if let Some(session) = state.session(id) {
                session.next_at = None;
                session.transport(&app).set_next_in(0);
            }
        });
        bind!(on_play_index, |state, app, index| {
            if let Some(item) = state
                .session(id)
                .and_then(|s| s.queue.get(index as usize))
                .cloned()
            {
                state.play_entry(&app, id, item);
            }
        });
        bind!(on_adjacent, |state, app, offset| {
            if let Some(entry) = state
                .session(id)
                .and_then(|s| s.adjacent(offset as isize))
                .cloned()
            {
                state.play_entry(&app, id, entry);
            }
        });
        bind!(on_seek, |state, app, position| {
            if let Some(session) = state.session(id) {
                session.seek_to(&app, position, false);
                if position == 0.
                    && let Some(item) = session.current.clone()
                {
                    state
                        .library
                        .watching
                        .retain(|saved| saved.entry.id != item.id);
                    state.library.changed();
                }
            }
        });
        bind!(on_jump, |state, app, offset| {
            if let Some(session) = state.session(id) {
                session.seek_to(&app, offset, true);
            }
        });
        bind!(on_volume, |state, app, value| {
            state.settings.volume.set(value);
            state.volume_changed = Some(Instant::now());
            for session in state.viewers.values().chain(std::iter::once(&state.inline)) {
                state.settings.volume.apply(&session.transport(&app));
                session.command(Control::Volume(state.settings.volume.level));
            }
        });
        bind!(on_change_audio, |state, _app, index| {
            if index >= 0
                && let Some(session) = state.session(id)
            {
                session.command(Control::Audio(index as usize));
            }
        });
        bind!(on_change_subtitles, |state, app, index| {
            if index >= 0
                && let Some(session) = state.session(id)
            {
                session.clear_subtitle(&app);
                session.command(Control::Subtitle(index as usize));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_skips_keep_the_latest_target_until_the_decoder_catches_up() {
        let now = Instant::now();
        let mut seek = PendingSeek::new(21.0, 72.0, now, true);
        for step in 1..=2 {
            let press = now + Duration::from_millis(35 * step);
            assert_eq!(seek.take_due(press), None);
            seek = PendingSeek::new(seek.target + 10.0, 72.0, press, true);
        }
        assert!(!seek.settled(41.0, now));
        let later = now + Duration::from_millis(200);
        assert_eq!(seek.take_due(later), Some(41.0));
        assert_eq!(seek.take_due(later), None);
        assert!(!seek.settled(11.0, later));
        assert!(seek.settled(41.1, later));
        assert!(seek.settled(11.0, later + Duration::from_secs(5)));
    }

    #[test]
    fn scrub_release_dispatches_once_and_clamps_to_the_recording() {
        let now = Instant::now();
        for (requested, expected) in [(-1.0, 0.0), (48.25, 48.25), (125.0, 90.0)] {
            let mut seek = PendingSeek::new(requested, 90.0, now, false);
            assert_eq!(seek.take_due(now), Some(expected));
            assert_eq!(seek.take_due(now), None);
        }
        assert_eq!(clock(3661.25), "1:01:01");
    }

    #[test]
    fn opening_a_second_video_pauses_other_players_including_pending_requests() {
        let mut controller = Controller::new(PathBuf::new(), PathBuf::new()).unwrap();
        let session = |kind| Session {
            current: Some(Entry {
                kind,
                ..Entry::root()
            }),
            ..Session::default()
        };
        controller.inline = session(Kind::Audio);
        controller.viewers.insert(1, session(Kind::Video));
        controller.viewers.insert(2, session(Kind::Video));
        controller.viewers.insert(3, session(Kind::Image));
        controller.pause_others(2);
        assert!(controller.inline.paused);
        assert!(controller.viewers[&1].paused);
        assert!(!controller.viewers[&2].paused);
        assert!(!controller.viewers[&3].paused);
    }
}
