use super::*;
use crate::media::{
    Control, Playback, Player,
    adaptive::{Adaptive, Observation},
    buffer::{SCALE, Spans},
    captions::Captions,
    quality::{self, Check, Checked, Choice},
};
// Start as soon as 1080p is offered or both lookups settle. Only a
// missing sibling response consumes this grace period.
const QUALITY_GRACE: Duration = Duration::from_secs(3);
const RATES: [f64; 6] = [1.0, 0.5, 0.75, 1.25, 1.5, 2.0];
use std::rc::Weak;

fn file_metadata(entry: &Entry) -> SharedString {
    let mut metadata = vec![entry.kind.display_label().to_owned(), entry.size.clone()];
    let modified = entry.modified_label();
    if !modified.is_empty() {
        metadata.push(tr!("Modified {}", modified));
    }
    metadata.retain(|s| !s.is_empty());
    metadata.join("  ·  ").into()
}

// Track names are produced by media::track_name. Preserve the track number
// and the language code supplied by the stream.
fn track_labels(tracks: &ModelRc<SharedString>, subtitles: bool) -> ModelRc<SharedString> {
    let kind = if subtitles {
        tr!("Subtitle")
    } else {
        tr!("Audio")
    };
    model(
        tracks
            .iter()
            .enumerate()
            .map(|(i, text)| {
                if subtitles && i == 0 {
                    return tr!("Subtitles off").into();
                }
                match text.split_once(' ') {
                    Some((_, suffix)) => format!("{kind} {suffix}").into(),
                    None => text,
                }
            })
            .collect(),
    )
}

enum Response {
    Source(Result<Sources>),
    Picture(Result<Pixels>),
}

// The CLI's typed URLs and the named renditions arrive independently. Once
// a useful response arrives, give its sibling a short chance to supply 1080p.
#[derive(Default)]
struct VideoStart {
    adaptive: bool,
    grace: Option<Instant>,
    deadline: Option<Instant>,
    tried: Vec<usize>,
    resume: Option<f32>,
    prerolled: bool,
    error: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum StartAction {
    Wait,
    Play(usize),
    Failed,
}

impl VideoStart {
    // Opening a decoder and seeking to a saved position are two separate
    // operations. A valid preroll must not spend the seek's timeout budget.
    fn seeking(&mut self, now: Instant) {
        self.deadline = Some(now + crate::media::SEEK_TIMEOUT + Duration::from_secs(2));
    }

    fn select(&mut self, choices: &[Choice], pending: bool, now: Instant) -> StartAction {
        if self.deadline.is_some_and(|time| now < time) {
            return StartAction::Wait;
        }
        if self.tried.is_empty() && pending && !quality::has_default(choices) {
            if choices.is_empty() {
                return StartAction::Wait;
            }
            let grace = self.grace.get_or_insert(now + QUALITY_GRACE);
            if now < *grace {
                return StartAction::Wait;
            }
        }
        let next = quality::startup_order(choices, self.adaptive)
            .into_iter()
            .find(|index| !self.tried.contains(index));
        if let Some(index) = next {
            self.tried.push(index);
            self.prerolled = false;
            self.deadline = Some(now + Duration::from_secs(15));
            self.error = None;
            return StartAction::Play(index);
        }
        if pending {
            StartAction::Wait
        } else {
            StartAction::Failed
        }
    }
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

    // A preroll from the beginning of the file must never replace the
    // cover while we are restoring a position or seeking elsewhere.
    fn accepts_frame(&self, second: Option<i32>) -> bool {
        self.sent && second.is_none_or(|t| t.abs_diff(self.target as i32) <= 1)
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
    opening: Option<VideoStart>,
    choices: Vec<Choice>,
    quality_index: usize,
    adaptive: Adaptive,
    spans: Spans,
    choices_rx: Option<mpsc::Receiver<Vec<Choice>>>,
    poster_rx: Option<mpsc::Receiver<Pixels>>,
    checking: Option<Check>,
    // While reconnecting there is no working decoder to fall back to. Keep
    // the outstanding target separate from any newer drag or keyboard jump.
    recovering: Option<f32>,
    captions: Captions,
    caption_rx: Option<mpsc::Receiver<Result<Option<Captions>>>>,
    rate_pending: bool,
    preferred_speed: i32,
    reported: Option<i32>,
    ignore_history: bool,
    finished: bool,
    next_at: Option<Instant>,
    resume_until: Option<Instant>,
    resume_deadline: Option<Instant>,
    resume_at: Option<f32>,
    seek: Option<PendingSeek>,
    player_failed: bool,
}

impl Session {
    pub(super) fn has_video(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|item| item.kind == Kind::Video)
    }

    // A failed seek is session state, not confirmed watch history. Keep it
    // through repeated retries and discard it on any change of file revision.
    fn remember_interruption(&mut self, position: f32) {
        self.resume_at = self
            .seek
            .take()
            .map(|s| s.target)
            .or(self.resume_at)
            .or_else(|| (position.is_finite() && position > 0.).then_some(position));
        self.resume_deadline = None;
        self.player_failed = true;
    }

    fn restart_point(&self, entry: &Entry, history: Option<f32>) -> (Option<f32>, bool) {
        if self.player_failed
            && self
                .current
                .as_ref()
                .is_some_and(|item| item.id == entry.id && item.revision == entry.revision)
        {
            (self.resume_at.or(history), self.paused)
        } else {
            (history, false)
        }
    }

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
        self.scrub_hold = false;
        self.opening = None;
        self.player_failed = false;
        self.choices.clear();
        self.quality_index = 0;
        self.adaptive = Adaptive::default();
        self.spans.clear();
        self.checking = None;
        self.recovering = None;
        self.resume_deadline = None;
        self.choices_rx = None;
        self.poster_rx = None;
        self.captions = Captions::default();
        self.caption_rx = None;
        self.reported = None;
        self.finished = false;
        self.ignore_history = false;
        self.next_at = None;
        self.rate_pending = true;
        if entry.kind == Kind::Video {
            self.opening = Some(VideoStart {
                adaptive: self.transport(app).get_adaptive(),
                resume: self.resume_at,
                ..VideoStart::default()
            });
            let (send, recv) = mpsc::channel();
            self.choices_rx = Some(recv);
            let cli = cloud.clone();
            let file = entry.id.clone();
            let client = http.clone();
            let missing = self.transport(app).get_poster().size().width == 0;
            let (poster, images) = mpsc::channel();
            self.poster_rx = missing.then_some(images);
            thread::spawn(move || {
                let (options, cover) = quality::list(&cli, &file).unwrap_or_default();
                // Hand off playback immediately. The optional cloud cover
                // stays in memory and cannot delay opening the video.
                if send.send(options).is_ok()
                    && missing
                    && let Some(url) = cover
                    && let Ok(pixels) = remote_image(&client, url, 960, 540)
                {
                    let _ = poster.send(pixels);
                }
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
        deck.set_film_open(false);
        deck.set_auto_available(false);
        deck.set_buffer_spans(model(Vec::new()));
        deck.set_allow_copy(false);
        deck.set_checking(false);
        deck.set_resume_from(self.resume_at.map(clock).unwrap_or_default().into());
        deck.set_picture_mode(entry.kind == Kind::Image);
        deck.set_audio_only(entry.kind == Kind::Audio);
        deck.set_sequential(false);
        deck.set_source_failed(false);
        deck.set_scrubbing(false);
        deck.set_quality_index(0);
        deck.set_audio_index(0);
        deck.set_sub_index(0);
        deck.set_player_title(entry.name.as_str().into());
        deck.set_player_status(tr!("Opening…").into());
        deck.set_buffer_percent(100);
        deck.set_read_speed("".into());
        deck.set_seek_preview(Default::default());
        deck.set_loading_source(true);
        deck.set_failed_second(-1);
        deck.set_hover_second(-1);
        deck.set_preview_version(deck.get_preview_version().wrapping_add(1));
        deck.set_show_frame(false);
        deck.set_frame(Image::default());
        deck.set_audio(model(Vec::new()));
        deck.set_subtitles(model(Vec::new()));
        deck.set_qualities(model(Vec::new()));
        deck.set_is_playing(!self.paused && entry.kind != Kind::Image);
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
                        .ok_or_else(|| anyhow::anyhow!(tr!("Full image unavailable")))?;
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
            .filter(|_| self.opening.is_none())
            .map(|_| Instant::now() + Duration::from_secs(12));
        let Some(choice) = self.choices.get(self.quality_index) else {
            self.player_failed = true;
            self.transport(app)
                .set_player_status(tr!("PikPak did not return a playable source.").into());
            return;
        };
        let url = choice.playback_url().clone();
        self.spans.clear();
        self.adaptive.reset(Instant::now(), 2);
        self.transport(app).set_buffer_spans(model(Vec::new()));
        let deck = self.transport(app);
        deck.set_sequential(false);
        deck.set_speed_index(self.preferred_speed);
        deck.set_duration(0.);
        deck.set_buffer_percent(100);
        deck.set_read_speed("".into());
        deck.set_loading_source(true);
        if self.player.is_none() {
            let level = self.transport(app).get_audio_level();
            self.player = Some(Player::start());
            self.command(Control::Volume(level));
        }
        self.command(Control::Open {
            ranged: quality::transport_stream(&url),
            serial: self.serial,
            url,
            paused: self.paused || self.resume_at.is_some(),
        });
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
        self.recovering = None;
        self.opening = None;
        self.resume_deadline = None;
        self.choices_rx = None;
        self.poster_rx = None;
        self.caption_rx = None;
        self.captions = Captions::default();
        self.next_at = None;
        self.player = None;
        self.timeline = timeline::Timeline::default();
        self.current = None;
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
        deck.set_poster(Image::default());
        deck.set_seek_preview(Default::default());
        deck.set_read_speed("".into());
        deck.set_hover_second(-1);
        deck.set_preview_version(deck.get_preview_version().wrapping_add(1));
        deck.set_show_frame(false);
        deck.set_sequential(false);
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
        if self.recovering.is_none() {
            self.cancel_switch(app);
        }
        self.adaptive.reset(Instant::now(), 5);
        let deck = self.transport(app);
        let duration = deck.get_duration();
        if !deck.get_seekable()
            || (self.player.is_none() && self.recovering.is_none())
            || !seconds.is_finite()
        {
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
        deck.set_seek_preview(self.timeline.seek_preview(seek.target, duration));
        deck.set_read_speed("".into());
        deck.set_player_status("Seeking…".into());
        // An explicit jump supersedes a saved position, even if another
        // startup source has to take over before this seek is decoded.
        self.resume_at = None;
        self.resume_deadline = None;
        if let Some(opening) = &mut self.opening {
            opening.resume = None;
        }
        self.seek = Some(seek);
        self.next_at = None;
        self.finished = false;
        self.resume_until = None;
    }

    pub(super) fn refresh_language(&self, app: &Workspace, old: Language) {
        let deck = self.transport(app);
        let status = deck.get_player_status();
        // Keep the state codes used by Transport for playback controls.
        if !matches!(
            status.as_str(),
            "Seeking…" | "Finished" | "Paused" | "Buffering…"
        ) {
            deck.set_player_status(old.refresh_status(&status));
        }
        if !self.choices.is_empty() {
            self.publish_choices(app);
        }
        if let (Some(window), Some(entry)) = (&self.window, &self.current)
            && window.get_details_only()
        {
            window.set_metadata(file_metadata(entry));
        }
        if deck.get_audio().row_count() > 0 {
            deck.set_audio(track_labels(&deck.get_audio(), false));
        }
        if deck.get_subtitles().row_count() > 0 {
            deck.set_subtitles(track_labels(&deck.get_subtitles(), true));
        }
    }

    fn publish_choices(&self, app: &Workspace) {
        let deck = self.transport(app);
        deck.set_auto_available(
            self.choices
                .iter()
                .filter(|c| c.height.is_some_and(|v| v <= 1080))
                .count()
                > 1,
        );
        deck.set_qualities(model(
            self.choices
                .iter()
                .map(|q| SharedString::from(q.label()))
                .collect(),
        ));
        deck.set_quality_index(
            self.checking
                .as_ref()
                .map_or(self.quality_index, |c| c.index) as i32,
        );
    }

    fn newer_seek_pending(&self) -> bool {
        self.recovering
            .zip(self.seek.as_ref())
            .is_some_and(|(initial, seek)| seek.target != initial)
    }

    fn recover_seek(&mut self, app: &Workspace, cloud: &Cloud) -> bool {
        let (Some(seek), Some(entry), Some(choice)) = (
            self.seek.as_ref(),
            self.current.as_ref(),
            self.choices.get(self.quality_index),
        ) else {
            return false;
        };
        if self.checking.is_some() || choice.local.is_some() || choice.url.scheme() != "https" {
            return false;
        }
        let deck = self.transport(app);
        let request = quality::Switch {
            serial: self.serial + 1,
            position: seek.target,
            duration: deck.get_duration(),
            video: entry.kind == Kind::Video,
            allow_copy: false,
        };
        let check = Check::recover(
            self.quality_index,
            choice,
            cloud.clone(),
            entry.clone(),
            request,
        );
        deck.set_checking(true);
        deck.set_quality_note(tr!("Reconnecting at the requested position…").into());
        deck.set_buffer_percent(100);
        deck.set_read_speed("".into());
        self.recovering = Some(seek.target);
        self.checking = Some(check);
        self.opening = None;
        self.resume_deadline = None;
        self.player = None;
        true
    }

    fn fail_recovery(&mut self, app: &Workspace, message: &str) {
        self.checking = None;
        self.recovering = None;
        self.remember_interruption(self.transport(app).get_position());
        let deck = self.transport(app);
        deck.set_checking(false);
        deck.set_quality_note("".into());
        deck.set_quality_index(self.quality_index as i32);
        deck.set_loading_source(false);
        deck.set_is_playing(false);
        deck.set_player_status(message.into());
        deck.set_source_failed(true);
    }

    fn cancel_switch(&mut self, app: &Workspace) {
        if self.recovering.is_some() {
            self.fail_recovery(
                app,
                tr!("Playback stopped. Press Play to retry or switch quality."),
            );
            return;
        }
        if self.checking.take().is_none() {
            return;
        }
        let deck = self.transport(app);
        deck.set_quality_index(self.quality_index as i32);
        deck.set_quality_note("".into());
        deck.set_checking(false);
        if !self.player_failed {
            deck.set_player_status(if self.paused {
                "Paused".into()
            } else {
                "".into()
            });
            self.command(Control::SetPlaying(!self.paused && !self.scrub_hold));
        }
    }

    fn quality(&mut self, app: &Workspace, index: usize) {
        if index == self.quality_index || index >= self.choices.len() {
            self.cancel_switch(app);
            return;
        }
        // Replacing an outstanding switch drops its receiver. Only the
        // most recent selection can take over the main player.
        let choice = &self.choices[index];
        let deck = self.transport(app);
        let request = quality::Switch {
            serial: self.serial + 1,
            position: self
                .seek
                .as_ref()
                .map(|s| s.target)
                .or(self.resume_at)
                .unwrap_or_else(|| deck.get_position()),
            duration: deck.get_duration(),
            video: !deck.get_audio_only(),
            allow_copy: !deck.get_adaptive() && deck.get_allow_copy() && choice.local.is_none(),
        };
        let target = request.position;
        let check = Check::start(index, choice.playback_url().clone(), request);
        self.command(Control::SetPlaying(false));
        deck.set_checking(true);
        deck.set_quality_index(index as i32);
        deck.set_quality_note(tr!("Switching to {}…", choice.label()).into());
        deck.set_player_status(tr!("Switching quality…").into());
        if self.recovering.is_some() {
            self.recovering = Some(target);
        }
        self.checking = Some(check);
    }

    fn update_preview_sources(&mut self, app: &Workspace) {
        let deck = self
            .window
            .as_ref()
            .map(|w| w.global::<Transport>())
            .unwrap_or_else(|| app.global());
        if !deck.get_audio_only() {
            let pending = self.choices_rx.is_some() && quality::has_default(&self.choices);
            let until = pending.then(|| Instant::now() + QUALITY_GRACE);
            self.timeline
                .set_sources(&deck, quality::preview_urls(&self.choices), until);
        }
    }

    fn add_video_choices(&mut self, app: &Workspace, choices: Vec<Choice>) {
        // Append late choices so active and in-flight user selections keep
        // their indices. Never restart a playing video for a late reply.
        quality::merge(&mut self.choices, choices);
        if self
            .opening
            .as_ref()
            .is_none_or(|start| !start.tried.is_empty())
        {
            self.publish_choices(app);
            self.update_preview_sources(app);
        }
    }

    fn extras(&mut self, app: &Workspace) {
        if let Some(rx) = self.poster_rx.take() {
            let deck = self.transport(app);
            if deck.get_loading_source()
                && !deck.get_show_frame()
                && deck.get_poster().size().width == 0
            {
                match rx.try_recv() {
                    Ok(pixels) => deck.set_poster(to_image(&pixels)),
                    Err(mpsc::TryRecvError::Empty) => self.poster_rx = Some(rx),
                    Err(mpsc::TryRecvError::Disconnected) => {}
                }
            }
        }
        if let Some(rx) = self.choices_rx.take() {
            match rx.try_recv() {
                Ok(choices) => self.add_video_choices(app, choices),
                Err(mpsc::TryRecvError::Empty) => self.choices_rx = Some(rx),
                Err(mpsc::TryRecvError::Disconnected) => {}
            }
        }
        if let Some(check) = &self.checking {
            let index = check.index;
            let result = match check.incoming.try_recv() {
                Ok(update) => Some(check.incoming.try_iter().last().unwrap_or(update)),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Checked::Failed),
            };
            let deck = self.transport(app);
            match result {
                None => {}
                Some(Checked::Preparing) => {
                    deck.set_quality_note(tr!("Preparing temporary copy…").into())
                }
                Some(Checked::Progress(percent)) => {
                    deck.set_quality_note(tr!("Preparing… {}%", percent).into())
                }
                Some(Checked::RefreshFailed(message)) => self.fail_recovery(app, &message),
                Some(Checked::Failed) if self.recovering.is_some() => {
                    self.fail_recovery(
                        app,
                        tr!("Cannot decode this position. Retry or switch quality."),
                    );
                }
                Some(Checked::Failed) => {
                    self.adaptive.reject(index);
                    self.adaptive.reset(Instant::now(), 10);
                    self.cancel_switch(app);
                    self.transport(app)
                        .invoke_feedback(tr!("Quality unavailable · kept previous stream").into());
                }
                Some(Checked::Ready(mut ready)) => {
                    if deck.get_sequential() {
                        deck.set_sequential(false);
                        deck.set_speed_index(self.preferred_speed);
                    }
                    deck.set_checking(false);
                    deck.set_quality_note("".into());
                    deck.set_quality_index(index as i32);
                    deck.set_buffer_spans(model(Vec::new()));
                    if deck.get_adaptive() && self.recovering.is_none() {
                        deck.invoke_feedback(
                            tr!("Auto  ·  {}", self.choices[index].label()).into(),
                        );
                    }
                    let (audio, subtitles) = ready.tracks.take().unwrap_or_default();
                    let keep_track = |index: i32, len: usize| {
                        if ready.refreshed.is_some() && (index as usize) < len {
                            index
                        } else {
                            0
                        }
                    };
                    let audio_index = keep_track(deck.get_audio_index(), audio.len());
                    let sub_index = keep_track(deck.get_sub_index(), subtitles.len());
                    deck.set_audio(model(audio.into_iter().map(SharedString::from).collect()));
                    deck.set_subtitles(model(
                        subtitles.into_iter().map(SharedString::from).collect(),
                    ));
                    deck.set_audio_index(audio_index);
                    deck.set_sub_index(sub_index);
                    deck.set_buffer_percent(100);
                    deck.set_read_speed("".into());
                    deck.set_seek_preview(Default::default());
                    deck.set_source_failed(false);
                    deck.set_scrubbing(false);
                    deck.set_loading_source(false);
                    deck.set_player_status(if self.paused {
                        "Paused".into()
                    } else {
                        "".into()
                    });
                    deck.set_resume_from("".into());
                    let level = deck.get_audio_level();
                    if let Some(target) = self.recovering
                        && !self.newer_seek_pending()
                    {
                        deck.set_position(target);
                    }
                    let refreshed = ready.refreshed.is_some();
                    if let Some(url) = ready.refreshed.take() {
                        self.choices[index].url = url;
                    }
                    if let Some(local) = ready.local.take() {
                        self.choices[index].local = Some(local);
                    }
                    self.serial += 1;
                    self.quality_index = index;
                    self.adaptive.reset(Instant::now(), 10);
                    self.spans.clear();
                    self.checking = None;
                    let moved = self.newer_seek_pending();
                    self.recovering = None;
                    if !moved {
                        self.seek = None;
                    }
                    self.scrub_hold = false;
                    self.resume_at = None;
                    self.resume_deadline = None;
                    self.opening = None;
                    self.rate_pending = true;
                    self.player_failed = false;
                    self.player = Some(ready.player);
                    self.command(Control::Volume(level));
                    if audio_index > 0 {
                        self.command(Control::Audio(audio_index as usize));
                    }
                    if sub_index > 0 {
                        self.command(Control::Subtitle(sub_index as usize));
                    }
                    if !moved {
                        self.command(Control::SetPlaying(!self.paused));
                    }
                    if refreshed {
                        self.update_preview_sources(app);
                    }
                }
            }
        }
        if let Some(rx) = self.caption_rx.take() {
            match rx.try_recv() {
                Ok(Ok(Some(captions))) => {
                    let deck = self.transport(app);
                    deck.set_sub_index(0);
                    deck.set_caption_name(captions.name.as_str().into());
                    deck.invoke_feedback(tr!("Subtitles loaded").into());
                    self.command(Control::Subtitle(0));
                    self.captions = captions;
                }
                Ok(Err(_)) => self
                    .transport(app)
                    .invoke_feedback(tr!("Check the SRT / VTT file").into()),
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
                && !deck.get_sequential()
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
                    if self.transport(app).get_audio_only() {
                        self.choices = quality::initial(&sources, false, 0);
                        self.publish_choices(app);
                        self.play_source(app);
                    } else {
                        let height = self.current.as_ref().map_or(0, |entry| entry.height);
                        self.add_video_choices(app, quality::initial(&sources, true, height));
                    }
                }
                Err(error)
                    if self
                        .current
                        .as_ref()
                        .is_some_and(|item| item.kind == Kind::Video) =>
                {
                    if let Some(start) = &mut self.opening {
                        start.error = Some(error.to_string());
                    }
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
                        .set_player_status(tr!("Image preview").into());
                }
                Err(_) => {
                    self.player_failed = true;
                    self.transport(app)
                        .set_player_status(tr!("Image preview unavailable.").into());
                }
            },
        }
        self.transport(app).set_source_failed(self.player_failed);
    }

    fn tick(&mut self, app: &Workspace, cloud: &Cloud) {
        if let Some(pending) = self.pending.take() {
            match pending.try_recv() {
                Ok(response) => self.receive(app, response),
                Err(mpsc::TryRecvError::Empty) => self.pending = Some(pending),
                Err(mpsc::TryRecvError::Disconnected) => self.receive(
                    app,
                    Response::Source(Err(anyhow::anyhow!(tr!("Could not open the file.")))),
                ),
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
        if let Some(start) = &mut self.opening
            && self.checking.is_none()
        {
            let pending = self.pending.is_some() || self.choices_rx.is_some();
            match start.select(&self.choices, pending, Instant::now()) {
                StartAction::Wait => {}
                StartAction::Play(index) => {
                    if start.tried.len() > 1 {
                        self.serial += 1;
                        self.resume_at = self.seek.take().map(|seek| seek.target).or(start.resume);
                        self.rate_pending = true;
                        let label = &self.choices[index].label();
                        self.transport(app)
                            .invoke_feedback(tr!("Trying {}", label).into());
                    }
                    self.quality_index = index;
                    self.publish_choices(app);
                    self.update_preview_sources(app);
                    self.play_source(app);
                    return;
                }
                StartAction::Failed => {
                    let message = start
                        .error
                        .take()
                        .unwrap_or_else(|| tr!("Could not open a playable stream.").into());
                    self.opening = None;
                    if self.recover_seek(app, cloud) {
                        return;
                    }
                    self.remember_interruption(self.transport(app).get_position());
                    self.command(Control::Stop);
                    let deck = self.transport(app);
                    deck.set_source_failed(true);
                    deck.set_is_playing(false);
                    deck.set_player_status(message.into());
                    return;
                }
            }
        }
        if self.resume_deadline.is_some_and(|d| Instant::now() > d) {
            self.resume_deadline = None;
            self.resume_at = None;
            self.transport(app).set_resume_from("".into());
            self.transport(app).set_loading_source(false);
            self.transport(app)
                .invoke_feedback(tr!("Resume unavailable").into());
            self.command(Control::SetPlaying(!self.paused));
        }
        let Some(player) = &self.player else { return };
        let mut sample = None;
        while let Ok(update) = player.states.try_recv() {
            match update {
                Playback::Sequential { serial } if serial == self.serial => {
                    let restoring = self.resume_at.take().is_some();
                    self.resume_deadline = None;
                    self.rate_pending = false;
                    let deck = self.transport(app);
                    deck.set_sequential(true);
                    // Without the end of the file, TS duration is a moving
                    // bitrate estimate. It can reject a matching quality.
                    deck.set_duration(self.current.as_ref().map_or(0., |e| e.seconds as f32));
                    deck.set_film_open(false);
                    deck.set_scrubbing(false);
                    deck.set_speed_index(0);
                    deck.set_resume_from("".into());
                    if restoring {
                        deck.invoke_feedback(tr!("Resume unavailable on this stream").into());
                        self.command(Control::SetPlaying(!self.paused));
                    }
                }
                Playback::Buffered { serial, spans } if serial == self.serial => {
                    self.spans = spans;
                    self.transport(app).set_buffer_spans(model(
                        self.spans
                            .iter()
                            .map(|&(a, b)| crate::BufferSpan {
                                start: a as f32 / SCALE as f32,
                                end: b as f32 / SCALE as f32,
                            })
                            .collect(),
                    ));
                }
                Playback::Status {
                    serial,
                    position,
                    duration,
                    buffer_percent,
                    bytes_per_second,
                    waiting_for_frame,
                    message,
                } if serial == self.serial => {
                    let deck = self.transport(app);
                    if deck.get_adaptive()
                        && deck.get_auto_available()
                        && !deck.get_sequential()
                        && !deck.get_audio_only()
                        && !self.paused
                        && self.opening.is_none()
                        && self.seek.is_none()
                        && self.resume_at.is_none()
                        && !deck.get_scrubbing()
                        && self.checking.is_none()
                        && !self.player_failed
                        && !waiting_for_frame
                        && duration > 0.
                        && duration - position > 5.
                    {
                        let here = (position / duration * SCALE as f32) as i32;
                        let ahead = self
                            .spans
                            .iter()
                            .find(|(a, b)| *a <= here && *b >= here)
                            .map(|(_, end)| (*end - here) as f32 / SCALE as f32 * duration);
                        sample = Some(Observation {
                            percent: buffer_percent,
                            bytes_per_second,
                            speed: RATES[deck.get_speed_index().clamp(0, 5) as usize],
                            ahead,
                        });
                    }
                    deck.set_buffer_percent(buffer_percent);
                    let rate = if buffer_percent < 100 && self.checking.is_none() {
                        format_rate(bytes_per_second)
                    } else {
                        String::new()
                    };
                    if deck.get_read_speed() != rate {
                        deck.set_read_speed(rate.into());
                    }
                    if deck.get_audio_only() && (duration > 0.0 || position > 0.0) {
                        deck.set_loading_source(false);
                    }
                    if duration > 0.0 && !deck.get_sequential() {
                        deck.set_duration(duration);
                    }
                    // A transport stream can report duration before its
                    // paused decoder is ready. Don't flush the new pipeline
                    // in the middle of decoding its first frame.
                    if self.resume_at.is_some()
                        && self.opening.as_ref().is_some_and(|start| !start.prerolled)
                    {
                        continue;
                    }
                    if duration > 0.
                        && self.rate_pending
                        && self.resume_at.is_none()
                        && self.seek.is_none()
                        && !waiting_for_frame
                    {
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
                        self.resume_deadline = None;
                        self.seek = Some(PendingSeek::new(resume, duration, Instant::now(), false));
                        self.resume_until = Some(Instant::now() + Duration::from_secs(8));
                    }
                    if self.resume_at.is_some()
                        || self.seek.as_ref().is_some_and(|seek| {
                            waiting_for_frame || !seek.settled(position, Instant::now())
                        })
                    {
                        continue;
                    }
                    if self.seek.take().is_some() {
                        self.transport(app).set_seek_preview(Default::default());
                    }
                    self.resume_deadline = None;
                    let deck = self.transport(app);
                    deck.set_position(position);
                    if self.checking.is_none() {
                        deck.set_player_status(message.into());
                    }
                }
                Playback::RateFailed {
                    serial,
                    requested,
                    retained,
                } if serial == self.serial
                    && RATES.get(self.preferred_speed as usize) == Some(&requested) =>
                {
                    // A declined change keeps the previous rate in GStreamer.
                    // Report that rate, even when the failed request was 1×.
                    self.preferred_speed =
                        RATES.iter().position(|&r| r == retained).unwrap_or(0) as i32;
                    self.transport(app).set_speed_index(self.preferred_speed);
                    self.transport(app)
                        .invoke_feedback(tr!("Speed unavailable").into());
                }
                Playback::Ended { serial } if serial == self.serial => {
                    self.finished = true;
                    self.paused = true;
                    self.transport(app).set_is_playing(false);
                }
                Playback::SeekFailed { serial } if serial == self.serial => {
                    self.seek = None;
                    self.transport(app).set_seek_preview(Default::default());
                    self.transport(app)
                        .invoke_feedback(tr!("Cannot seek this stream").into());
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
                    if let Some(start) = &mut self.opening {
                        start.error = Some(message.to_owned());
                        start.deadline = Some(Instant::now());
                        return;
                    }
                    if self.recover_seek(app, cloud) {
                        return;
                    }
                    self.remember_interruption(self.transport(app).get_position());
                    self.transport(app).set_is_playing(false);
                    self.transport(app).set_player_status(message.into());
                    self.transport(app).set_source_failed(true);
                    return;
                }
                _ => {}
            }
        }
        if let Some(target) = self
            .seek
            .as_mut()
            .and_then(|seek| seek.take_due(Instant::now()))
        {
            if let Some(start) = &mut self.opening {
                start.seeking(Instant::now());
            }
            self.command(Control::Seek(target));
            if !self.paused && !self.scrub_hold && self.checking.is_none() {
                self.command(Control::SetPlaying(true));
            }
        }
        // Hold audio and video together during a drag. On release the seek
        // goes first, and only a previously playing session resumes.
        let hold = self.transport(app).get_scrubbing() && !self.paused && !self.player_failed;
        if hold != self.scrub_hold {
            self.scrub_hold = hold;
            if !self.paused && !self.player_failed && self.checking.is_none() {
                self.command(Control::SetPlaying(!hold));
            }
        }
        let frame = player
            .frame
            .try_lock()
            .ok()
            .and_then(|mut frame| frame.take())
            .filter(|frame| frame.serial == self.serial);
        if frame.is_some()
            && let Some(start) = &mut self.opening
            && !start.prerolled
        {
            start.prerolled = true;
            if self.resume_at.is_some() {
                self.resume_deadline = Some(Instant::now() + Duration::from_secs(12));
            }
        }
        if let Some(frame) = frame
            && self.resume_at.is_none()
            && self
                .seek
                .as_ref()
                .is_none_or(|seek| seek.accepts_frame(frame.second))
        {
            self.opening = None;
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
        if let Some(observation) = sample
            && !self.paused
            && !self.player_failed
            && let Some(index) = self.adaptive.sample(
                Instant::now(),
                &self.choices,
                self.quality_index,
                observation,
            )
        {
            self.quality(app, index);
        }
    }
}

fn format_rate(bytes: u64) -> String {
    match bytes {
        0 => String::new(),
        1..1024 => format!("{bytes} B/s"),
        1024..1048576 => format!("{:.1} KB/s", bytes as f64 / 1024.),
        _ => format!("{:.2} MB/s", bytes as f64 / (1024. * 1024.)),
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

    fn remember_viewer(&mut self, item: &Session) {
        if let Some(window) = &item.window {
            self.desktop.capture(
                if window.get_details_only() {
                    "details"
                } else {
                    "player"
                },
                window.window(),
            );
        }
    }

    fn close_player(&mut self, app: &Workspace, id: u64) {
        if id == 0 {
            self.inline.stop(app);
        } else if let Some(mut item) = self.viewers.remove(&id) {
            self.remember_viewer(&item);
            item.stop(app);
        }
    }

    pub(super) fn close_players(&mut self, app: &Workspace) {
        self.inline.stop(app);
        for (_, mut item) in std::mem::take(&mut self.viewers) {
            self.remember_viewer(&item);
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
            item.tick(app, &self.cloud);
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
            session.timeline.suspended = other != id;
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
        if !session.has_video() {
            self.notice(app, tr!("Open a video before adding subtitles.").into());
            return;
        }
        let (tx, rx) = mpsc::channel();
        session.caption_rx = Some(rx);
        std::thread::spawn(move || {
            let path = path.or_else(|| {
                rfd::FileDialog::new()
                    .add_filter(tr!("Subtitles"), &["srt", "vtt"])
                    .pick_file()
            });
            let _ = tx.send(path.as_deref().map(Captions::load).transpose());
        });
    }

    // A gallery job may finish after the video window opens. The caller
    // checks account generation, and this key includes the file revision.
    pub(super) fn show_loading_cover(&self, app: &Workspace, key: &str, image: &Image) {
        for item in self.viewers.values().chain(std::iter::once(&self.inline)) {
            let Some(entry) = &item.current else { continue };
            let deck = item.transport(app);
            if entry.kind == Kind::Video
                && deck.get_loading_source()
                && !deck.get_show_frame()
                && deck.get_poster().size().width == 0
                && self.job(entry).key() == key
            {
                deck.set_poster(image.clone());
            }
        }
    }

    fn start_file(&mut self, app: &Workspace, id: u64, entry: Entry) {
        let history = self.library.position(&entry);
        let Some(session) = self.session(id) else {
            return;
        };
        let (resume, paused) = session.restart_point(&entry, history);
        if !paused && matches!(entry.kind, Kind::Audio | Kind::Video) {
            self.pause_others(id);
        }
        let cloud = self.cloud.clone();
        let http = self.http.clone();
        let strip_source = (entry.kind == Kind::Video && self.account.is_some())
            .then(|| self.thumbnails.strip_source(self.job(&entry), http.clone()));
        let preview_mode = self.library.preview_mode;
        let adaptive = self.library.adaptive;
        let poster = self.preview(&entry).unwrap_or_default();
        let (speed, mode, fit) = (self.library.speed, self.library.mode, self.library.fit);
        let Some(session) = self.session(id) else {
            return;
        };
        session.resume_at = resume;
        session.paused = paused;
        session.preferred_speed = speed;
        session.resume_until = None;
        let deck = session.transport(app);
        deck.set_speed_index(speed);
        deck.set_play_mode(mode);
        deck.set_fit_mode(fit);
        deck.set_preview_mode(preview_mode);
        deck.set_adaptive(adaptive);
        deck.set_poster(poster);
        session.request_source(app, entry, cloud, http);
        session.timeline.source = strip_source;
    }

    pub(super) fn open_inline(&mut self, app: &Workspace, entry: Entry) {
        if self
            .inline
            .current
            .as_ref()
            .is_some_and(|current| current.id == entry.id)
            && !self.inline.choices.is_empty()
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
            window.set_metadata(file_metadata(&entry));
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
                let mut state = state.borrow_mut();
                if let Some(item) = state.viewers.remove(&id) {
                    state.remember_viewer(&item);
                }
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
                if state.busy || app.get_modal_open() || tools.get_working() {
                    state.notice(
                        &app,
                        tr!("Finish the current action before downloading.").into(),
                    );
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
        self.desktop
            .restore(if details { "details" } else { "player" }, window.window());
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
                    let entry = state.lookup(&entry.id).unwrap_or(entry);
                    state.start_file(&app, id, entry);
                }
            } else if !session.transport(&app).get_picture_mode() && session.current.is_some() {
                session.next_at = None;
                session.ignore_history = false;
                session.transport(&app).set_next_in(0);
                session.paused = !session.paused;
                session.adaptive.reset(Instant::now(), 3);
                let playing = !session.paused;
                let deck = session.transport(&app);
                deck.set_is_playing(playing);
                deck.invoke_feedback(if playing { tr!("Play") } else { tr!("Pause") }.into());
                session.command(Control::SetPlaying(
                    playing && !session.scrub_hold && session.checking.is_none(),
                ));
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
        bind!(on_adapt, |state, app, enabled| {
            state.library.adaptive = enabled;
            state.library.changed();
            if let Some(session) = state.session(id) {
                session.adaptive = Adaptive::default();
                session.transport(&app).set_adaptive(enabled);
                if !enabled {
                    session.cancel_switch(&app);
                } else if session
                    .choices
                    .get(session.quality_index)
                    .is_some_and(|c| c.height.is_none_or(|h| h > 1080))
                    && let Some(&index) = quality::startup_order(&session.choices, true).first()
                {
                    session.quality(&app, index);
                }
            }
            state.save_library(&app, true);
        });
        bind!(on_change_quality, |state, app, index| {
            if let Some(session) = state.session(id) {
                session.transport(&app).set_adaptive(false);
                session.quality(&app, index as usize);
            }
        });
        bind!(on_cancel_quality, |state, app| {
            if let Some(session) = state.session(id) {
                session.adaptive.reset(Instant::now(), 15);
                session.cancel_switch(&app);
            }
        });
        bind!(on_speed, |state, app, index| {
            if let Some(rate) = RATES.get(index as usize)
                && let Some(session) = state.session(id)
            {
                session.command(Control::Speed(*rate));
                session.preferred_speed = index;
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
        bind!(on_previews, |state, app, index| {
            state.library.preview_mode = index.clamp(0, 2);
            state.library.changed();
            for session in state.viewers.values().chain(std::iter::once(&state.inline)) {
                session
                    .transport(&app)
                    .set_preview_mode(state.library.preview_mode);
            }
            state.save_library(&app, true);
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

    fn streams(resolution: &str) -> Vec<Choice> {
        quality::initial(
            &Sources {
                original: crate::cloud::https_url("https://example.org/original"),
                stream: crate::cloud::https_url(&format!("https://example.org/{resolution}")),
                resolution: resolution.to_owned(),
            },
            true,
            0,
        )
    }

    #[test]
    fn startup_waits_briefly_for_1080p_without_opening_the_original() {
        let now = Instant::now();
        let mut start = VideoStart::default();
        let mut choices = streams("720p");
        assert_eq!(start.select(&choices, true, now), StartAction::Wait);
        assert!(start.tried.is_empty());
        quality::merge(&mut choices, streams("1080p"));
        let later = now + Duration::from_millis(1800);
        assert_eq!(start.select(&choices, false, later), StartAction::Play(2));
        assert_eq!(start.tried, [2]);

        let mut immediate = VideoStart::default();
        assert_eq!(
            immediate.select(&streams("1080p"), true, now),
            StartAction::Play(1)
        );
    }

    #[test]
    fn late_choices_cannot_restart_playback_and_failed_sources_are_not_retried() {
        let now = Instant::now();
        let mut start = VideoStart::default();
        let mut choices = streams("720p");
        assert_eq!(start.select(&choices, true, now), StartAction::Wait);
        let delayed = now + Duration::from_millis(1800);
        assert_eq!(start.select(&choices, true, delayed), StartAction::Wait);
        let later = now + QUALITY_GRACE;
        assert_eq!(start.select(&choices, true, later), StartAction::Play(0));
        quality::merge(&mut choices, streams("1080p"));
        assert_eq!(start.select(&choices, false, later), StartAction::Wait);
        start.prerolled = true;
        start.deadline = Some(later);
        assert_eq!(start.select(&choices, false, later), StartAction::Play(2));
        assert!(!start.prerolled);
        let expired = later + Duration::from_secs(16);
        assert_eq!(start.select(&choices, false, expired), StartAction::Play(1));
        start.deadline = Some(expired);
        assert_eq!(start.select(&choices, false, expired), StartAction::Failed);
    }

    #[test]
    fn late_preroll_gets_a_separate_bounded_seek_window() {
        let now = Instant::now();
        let mut opening = VideoStart::default();
        let mut choices = streams("1080p");
        choices.truncate(1);
        assert_eq!(opening.select(&choices, false, now), StartAction::Play(0));
        let seek_at = now + Duration::from_secs(14);
        opening.prerolled = true;
        opening.seeking(seek_at);
        assert_eq!(
            opening.select(&choices, false, seek_at + Duration::from_secs(16)),
            StartAction::Wait
        );
        assert_eq!(
            opening.select(
                &choices,
                false,
                seek_at + crate::media::SEEK_TIMEOUT + Duration::from_secs(3)
            ),
            StartAction::Failed
        );
    }

    #[test]
    fn newer_jump_survives_an_in_flight_reconnect() {
        let now = Instant::now();
        let mut session = Session {
            paused: true,
            recovering: Some(27.),
            seek: Some(PendingSeek::new(27., 100., now, false)),
            ..Default::default()
        };
        assert!(!session.newer_seek_pending());
        session.seek = Some(PendingSeek::new(65., 100., now, true));
        assert!(session.newer_seek_pending());
        session.remember_interruption(17.);
        assert_eq!(session.resume_at, Some(65.));
        assert!(session.paused);
    }

    #[test]
    fn loading_keeps_the_cover_until_the_requested_frame_arrives() {
        let now = Instant::now();
        let mut seek = PendingSeek::new(75.4, 90., now, false);
        assert!(!seek.accepts_frame(Some(75)));
        assert_eq!(seek.take_due(now), Some(75.4));
        assert!(!seek.accepts_frame(Some(0)));
        assert!(seek.accepts_frame(Some(75)));
        assert!(seek.accepts_frame(Some(74)));
        assert_eq!(format_rate(0), "");
        assert_eq!(format_rate(1536), "1.5 KB/s");
        assert_eq!(format_rate(1572864), "1.50 MB/s");
    }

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
    fn failed_jump_keeps_the_requested_frame_and_transport_across_retries() {
        let entry = Entry {
            id: "sample".into(),
            revision: "v1".into(),
            kind: Kind::Video,
            ..Entry::root()
        };
        for paused in [true, false] {
            let mut session = Session {
                paused,
                current: Some(entry.clone()),
                seek: Some(PendingSeek::new(74.25, 96., Instant::now(), false)),
                ..Session::default()
            };
            let history = Some(36.4);
            session.remember_interruption(36.4);
            assert!(session.seek.is_none());
            assert_eq!(
                session.restart_point(&entry, history),
                (Some(74.25), paused)
            );
            // A second failure while re-opening reports zero. This is not
            // a new playhead and must not erase the pending recovery.
            session.remember_interruption(0.);
            assert_eq!(
                session.restart_point(&entry, history),
                (Some(74.25), paused)
            );
            let changed = Entry {
                revision: "v2".into(),
                ..entry.clone()
            };
            let other = Entry {
                id: "another".into(),
                ..entry.clone()
            };
            assert_eq!(session.restart_point(&changed, None), (None, false));
            assert_eq!(session.restart_point(&other, Some(5.)), (Some(5.), false));
            session.player_failed = false;
            assert_eq!(session.restart_point(&entry, history), (history, false));
        }
    }

    #[test]
    fn retry_uses_the_live_playhead_unless_there_is_a_pending_seek() {
        let mut session = Session::default();
        session.remember_interruption(52.125);
        assert_eq!(session.resume_at, Some(52.125));
        session.seek = Some(PendingSeek::new(0., 90., Instant::now(), false));
        session.remember_interruption(52.125);
        assert_eq!(session.resume_at, Some(0.));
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
        assert!(controller.viewers[&1].timeline.suspended);
        assert!(!controller.viewers[&2].paused);
        assert!(!controller.viewers[&2].timeline.suspended);
        assert!(!controller.viewers[&3].paused);
    }
}
