use anyhow::{Context, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::AppSink;
use gstreamer_video::{VideoFrame, VideoFrameExt, VideoInfo};
use reqwest::Url;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

// A byte-range request can take longer than opening the first frame. Give
// the decoder one bounded seek window, including any earlier keyframe reads.
pub(crate) const SEEK_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

pub fn sample_pixels(sample: &gst::Sample) -> Option<Pixels> {
    let info = VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = VideoFrame::from_buffer_readable(sample.buffer_owned()?, &info).ok()?;
    let width = frame.width();
    let height = frame.height();
    let row = width as usize * 3;
    let stride = usize::try_from(frame.plane_stride()[0]).ok()?;
    let source = frame.plane_data(0).ok()?;
    if stride < row
        || width == 0
        || height == 0
        || source.len() < stride * (height as usize - 1) + row
    {
        return None;
    }
    let mut rgb = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        rgb.extend_from_slice(&source[y * stride..y * stride + row]);
    }
    Some(Pixels { width, height, rgb })
}

fn video_sink() -> Result<(gst::Bin, AppSink)> {
    // Keep audio in sync when only the video decoder falls behind.
    // Give frames 85 ms of scheduling slack, then drop late frames.
    let chain = "videoconvertscale ! video/x-raw,format=RGB,width=(int)[1,1920],height=(int)[1,1080],pixel-aspect-ratio=1/1 ! appsink name=frames sync=true qos=true max-lateness=85000000 max-buffers=1 drop=true";
    let bin = gst::parse::bin_from_description(chain, true)?;
    let app = bin
        .by_name("frames")
        .and_then(|element| element.downcast::<AppSink>().ok())
        .context("GStreamer appsink unavailable")?;
    Ok((bin, app))
}

pub mod adaptive;
pub mod buffer;
pub mod captions;
pub mod preview;
pub mod quality;
pub(crate) mod seeking;
mod transport;

pub struct Pipeline(pub gst::Element);

impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

pub enum Control {
    Open {
        serial: u64,
        url: Url,
        paused: bool,
        ranged: bool,
    },
    Stop,
    SetPlaying(bool),
    Seek(f32),
    Speed(f64),
    Volume(f32),
    Audio(usize),
    Subtitle(usize),
}

pub enum Playback {
    Sequential {
        serial: u64,
    },
    Buffered {
        serial: u64,
        spans: buffer::Spans,
    },
    Status {
        serial: u64,
        position: f32,
        duration: f32,
        buffer_percent: i32,
        bytes_per_second: u64,
        waiting_for_frame: bool,
        message: &'static str,
    },
    Ended {
        serial: u64,
    },
    RateFailed {
        serial: u64,
        requested: f64,
        retained: f64,
    },
    SeekFailed {
        serial: u64,
    },
    Tracks {
        serial: u64,
        audio: Vec<String>,
        subtitles: Vec<String>,
    },
    Failed {
        serial: u64,
        message: &'static str,
    },
}

pub struct VideoFrameUpdate {
    pub serial: u64,
    pub second: Option<i32>,
    pub pixels: Pixels,
}

type LatestFrame = Arc<Mutex<Option<VideoFrameUpdate>>>;

pub(crate) fn sample_second(sample: &gst::Sample) -> Option<i32> {
    let pts = sample.buffer()?.pts()?;
    let time = sample
        .segment()?
        .downcast_ref::<gst::ClockTime>()?
        .to_stream_time(pts)?;
    i32::try_from(time.seconds()).ok()
}

pub struct Player {
    pub commands: mpsc::Sender<Control>,
    pub states: mpsc::Receiver<Playback>,
    pub frame: LatestFrame,
}

struct Track {
    id: String,
    label: String,
}

// Count only bytes delivered by the main playback source. Preview decoders
// have independent pipelines and never contribute to this reading.
struct ReadRate {
    bytes: Arc<AtomicU64>,
    since: Instant,
    per_second: u64,
}

impl ReadRate {
    fn new(now: Instant) -> Self {
        Self {
            bytes: Arc::new(AtomicU64::new(0)),
            since: now,
            per_second: 0,
        }
    }

    fn attach(&self, pipeline: &gst::Element) {
        let counter = self.bytes.clone();
        pipeline.connect("source-setup", false, move |values| {
            let source = values.get(1)?.get::<gst::Element>().ok()?;
            if source.factory().is_some_and(|f| f.name() == "souphttpsrc")
                && source.has_property_with_type("timeout", u32::static_type())
            {
                source.set_property("timeout", 25u32);
            }
            let pad = source.static_pad("src")?;
            let bytes = counter.clone();
            pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                if let Some(buffer) = info.buffer() {
                    bytes.fetch_add(buffer.size() as u64, Ordering::Relaxed);
                }
                gst::PadProbeReturn::Ok
            });
            None
        });
    }

    fn reset(&mut self, now: Instant) {
        self.since = now;
        self.bytes.store(0, Ordering::Relaxed);
        self.per_second = 0;
    }

    fn sample(&mut self, now: Instant) -> u64 {
        let elapsed = now.saturating_duration_since(self.since);
        if elapsed >= Duration::from_millis(400) {
            let bytes = self.bytes.swap(0, Ordering::Relaxed);
            self.per_second = (bytes as f64 / elapsed.as_secs_f64()).round() as u64;
            self.since = now;
        }
        self.per_second
    }
}

struct FrameWait {
    target: gst::ClockTime,
    since: Instant,
    retried: bool,
}

// Some demuxers let both sinks run dry without sending BUFFERING. In that
// case the position stops while the pipeline clock continues to advance.
#[derive(Default)]
enum Pacing {
    #[default]
    Idle,
    Advancing {
        position: gst::ClockTime,
        sampled: gst::ClockTime,
        reached: gst::ClockTime,
    },
    Rebuffering(gst::ClockTime),
}

impl Pacing {
    fn observe(
        &mut self,
        position: gst::ClockTime,
        running: gst::ClockTime,
        speed: f64,
        got_frame: bool,
    ) -> bool {
        let mut reached = running;
        if let Self::Advancing {
            position: last,
            sampled,
            reached: at,
        } = *self
            && running >= sampled
            && position >= last
        {
            if position == last && !got_frame {
                if running.saturating_sub(at) >= gst::ClockTime::from_mseconds(250) {
                    *self = Self::Rebuffering(at);
                    return true;
                }
                return false;
            }
            // The stall may have started between polls. Only credit the
            // amount of media actually played since the previous sample.
            if position > last {
                let elapsed = (running - sampled).nseconds();
                let played = ((position - last).nseconds() as f64 / speed) as u64;
                reached = sampled + gst::ClockTime::from_nseconds(played.min(elapsed));
            }
        }
        *self = Self::Advancing {
            position,
            sampled: running,
            reached,
        };
        false
    }

    fn holding(&self) -> bool {
        matches!(self, Self::Rebuffering(_))
    }
}

struct Active {
    pacing: Pacing,
    got_frame: bool,
    serial: u64,
    pipeline: Pipeline,
    sink: AppSink,
    bus: gst::Bus,
    playing: bool,
    speed: f64,
    read_rate: ReadRate,
    monitor: buffer::Monitor,
    sequential: bool,
    buffered_url: Option<Url>,
    seeker: seeking::Seeker,
    waiting: Option<FrameWait>,
    buffer_percent: i32,
    ended: bool,
    video_id: Option<String>,
    audio: Vec<Track>,
    subs: Vec<Track>,
    audio_index: usize,
    sub_index: usize,
}

impl Active {
    fn open(serial: u64, url: Url, volume: f64, paused: bool, ranged: bool) -> Result<Self> {
        let (bin, sink) = video_sink()?;
        let pipeline = Pipeline(
            gst::ElementFactory::make("playbin3")
                .property("uri", url.as_str())
                .property("video-sink", &bin)
                .property("volume", volume)
                .build()?,
        );
        // The sound device can change or drift during playback. Schedule
        // both sinks against the same monotonic clock, including after seeks.
        pipeline
            .0
            .downcast_ref::<gst::Pipeline>()
            .context("Missing playback pipeline")?
            .use_clock(Some(&gst::SystemClock::obtain()));
        let seeker = seeking::Seeker::attach(&pipeline.0);
        let mut monitor = buffer::Monitor::default();
        if ranged {
            // A server that ignores Range needs the original URI and a
            // push pipeline. The ring buffer would try to pull offsets again.
            monitor.ranges =
                crate::thumbnails::attach_range_source(&pipeline.0, url.clone(), true)?;
        } else if url.scheme() == "https" {
            pipeline
                .0
                .set_property("ring-buffer-max-size", buffer::CAPACITY);
        }
        if let Ok(tempo) = gst::ElementFactory::make("scaletempo").build() {
            pipeline.0.set_property("audio-filter", &tempo);
        }
        let bus = pipeline.0.bus().context("Player message bus unavailable")?;
        let read_rate = ReadRate::new(Instant::now());
        if url.scheme() == "https" {
            read_rate.attach(&pipeline.0);
        }
        pipeline.0.set_state(if paused {
            gst::State::Paused
        } else {
            gst::State::Playing
        })?;
        Ok(Self {
            pacing: Pacing::Idle,
            got_frame: false,
            serial,
            pipeline,
            sink,
            bus,
            playing: !paused,
            speed: 1.0,
            read_rate,
            sequential: ranged && monitor.ranges.is_none(),
            buffered_url: (!ranged && url.scheme() == "https").then_some(url),
            monitor,
            seeker,
            waiting: None,
            buffer_percent: 100,
            ended: false,
            video_id: None,
            audio: Vec::new(),
            subs: Vec::new(),
            audio_index: 0,
            sub_index: 0,
        })
    }

    fn position(&self) -> f32 {
        self.pipeline
            .0
            .query_position::<gst::ClockTime>()
            .map(|time| time.mseconds() as f32 / 1000.0)
            .unwrap_or(0.0)
    }

    fn duration(&self) -> f32 {
        self.pipeline
            .0
            .query_duration::<gst::ClockTime>()
            .map(|time| time.mseconds() as f32 / 1000.0)
            .unwrap_or(0.0)
    }

    fn recover_clock(&mut self) {
        let Pacing::Rebuffering(restart) = self.pacing else {
            return;
        };
        // Wait for both sinks to preroll without blocking the control thread.
        let (_, current, pending) = self.pipeline.0.state(gst::ClockTime::ZERO);
        if current == gst::State::Paused && pending == gst::State::VoidPending {
            // Adjust running time only. A seek here would lose frames, flush
            // the cache and fail on sources that only play sequentially.
            self.pipeline.0.set_start_time(restart);
            self.pacing = Pacing::Idle;
            self.set_transport();
        }
    }

    fn status(&mut self, message: &'static str) -> Playback {
        let got_frame = std::mem::take(&mut self.got_frame);
        let position = self.pipeline.0.query_position::<gst::ClockTime>();
        if self.playing
            && !self.ended
            && self.buffer_percent == 100
            && self.waiting.is_none()
            && self.video_id.is_some()
            && !self.pacing.holding()
            && let Some(pos) = position.filter(|t| *t > gst::ClockTime::ZERO)
            // A flushing seek can report PLAYING while its new segment is
            // still pending. The old running time must never cross that boundary.
            && let (Ok(gst::StateChangeSuccess::Success), gst::State::Playing, gst::State::VoidPending)
                = self.pipeline.0.state(gst::ClockTime::ZERO)
            && let Some(running) = self.pipeline.0.current_running_time()
            && self.pacing.observe(pos, running, self.speed, got_frame)
        {
            self.set_transport();
        }
        Playback::Status {
            serial: self.serial,
            position: position.map_or(0., |t| t.mseconds() as f32 / 1000.),
            duration: self.duration(),
            buffer_percent: self.buffer_percent,
            bytes_per_second: self.read_rate.sample(Instant::now()),
            waiting_for_frame: self.waiting.is_some() && !self.ended,
            message: if self.playing && self.pacing.holding() {
                "Buffering…"
            } else {
                message
            },
        }
    }

    fn seek(&mut self, seconds: f32) -> bool {
        if self.sequential || !seconds.is_finite() {
            return false;
        }
        let duration = self.duration();
        let target = seconds.max(0.0).min(if duration > 0.0 {
            // EOS has no frame to preroll when a paused drag ends at 100%.
            (duration - 0.05).max(0.)
        } else {
            seconds.max(0.0)
        });
        let time = gst::ClockTime::from_mseconds((target * 1000.0) as u64);
        // Freeze the playback clock until the new video frame is decoded.
        // Audio must not run ahead while an earlier GOP is being read.
        let previous_pacing = std::mem::take(&mut self.pacing);
        let waiting = self.waiting.take();
        self.waiting = self.video_id.as_ref().map(|_| FrameWait {
            target: time,
            since: Instant::now(),
            retried: false,
        });
        if self.playing && self.waiting.is_some() && waiting.is_none() {
            self.set_transport();
        }
        if self.seeker.seek(&self.pipeline.0, self.speed, time) {
            self.ended = false;
            self.read_rate.reset(Instant::now());
            true
        } else {
            self.waiting = waiting;
            self.pacing = previous_pacing;
            self.set_transport();
            false
        }
    }

    fn retry_seek(&mut self, have_frame: bool) -> Result<bool> {
        let Some(wait) = &mut self.waiting else {
            return Ok(false);
        };
        if self.seeker.retry(&self.pipeline.0)? {
            return Ok(true);
        }
        if have_frame {
            return Ok(false);
        }
        let elapsed = wait.since.elapsed();
        anyhow::ensure!(elapsed < SEEK_TIMEOUT, tr!("Seek timed out"));
        // FLV's keyframe index is sometimes incomplete on the first pass.
        // Reissue the same target once if the decoder never prerolls.
        if elapsed >= Duration::from_secs(3)
            && !wait.retried
            && self.buffer_percent == 100
            && self.seeker.is_flash()
        {
            wait.retried = true;
            anyhow::ensure!(
                self.seeker.seek(&self.pipeline.0, self.speed, wait.target),
                tr!("Seek failed")
            );
            return Ok(true);
        }
        Ok(false)
    }

    fn set_transport(&mut self) {
        if !self.pacing.holding() {
            self.pacing = Pacing::Idle;
        }
        let state = if self.playing
            && self.waiting.is_none()
            && self.buffer_percent == 100
            && !self.pacing.holding()
        {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        let _ = self.pipeline.0.set_state(state);
    }

    fn collection(&mut self, streams: &gst::StreamCollection) -> Playback {
        self.video_id = None;
        self.audio.clear();
        self.subs.clear();
        for stream in streams.iter() {
            let Some(id) = stream.stream_id().map(|id| id.to_string()) else {
                continue;
            };
            let stream_kind = stream.stream_type();
            if stream_kind.contains(gst::StreamType::VIDEO) && self.video_id.is_none() {
                self.video_id = Some(id);
            } else if stream_kind.contains(gst::StreamType::AUDIO) {
                let label = track_name(&stream, tr!("Audio"), self.audio.len() + 1);
                self.audio.push(Track { id, label });
            } else if stream_kind.contains(gst::StreamType::TEXT) {
                let label = track_name(&stream, tr!("Subtitle"), self.subs.len() + 1);
                self.subs.push(Track { id, label });
            }
        }
        Playback::Tracks {
            serial: self.serial,
            audio: self.audio.iter().map(|track| track.label.clone()).collect(),
            subtitles: std::iter::once(tr!("Subtitles off").to_owned())
                .chain(self.subs.iter().map(|track| track.label.clone()))
                .collect(),
        }
    }

    fn select_tracks(&self) {
        let audio = self
            .audio
            .get(self.audio_index)
            .map(|track| track.id.as_str());
        let text = self
            .sub_index
            .checked_sub(1)
            .and_then(|index| self.subs.get(index))
            .map(|track| track.id.as_str());
        let ids: Vec<_> = [self.video_id.as_deref(), audio, text]
            .into_iter()
            .flatten()
            .collect();
        if !ids.is_empty() {
            self.pipeline
                .0
                .send_event(gst::event::SelectStreams::new(ids));
        }
    }
}

fn track_name(stream: &gst::Stream, kind: &str, number: usize) -> String {
    let language = stream.tags().and_then(|tags| {
        tags.get::<gst::tags::LanguageCode>()
            .map(|value| value.get().to_string())
    });
    if let Some(code) = language {
        format!("{kind} {number} · {code}")
    } else {
        format!("{kind} {number}")
    }
}

impl Player {
    pub fn start() -> Self {
        let (commands, input) = mpsc::channel();
        let (output, states) = mpsc::channel();
        let frame: LatestFrame = Arc::new(Mutex::new(None));
        let latest = frame.clone();
        thread::spawn(move || run_player(input, output, latest));
        Self {
            commands,
            states,
            frame,
        }
    }
}

fn open_player(
    output: &mpsc::Sender<Playback>,
    serial: u64,
    url: Url,
    volume: f64,
    paused: bool,
    ranged: bool,
) -> Option<Active> {
    let active = Active::open(serial, url, volume, paused, ranged).ok();
    if active.as_ref().is_some_and(|a| a.sequential) {
        let _ = output.send(Playback::Sequential { serial });
    } else if active.is_none() {
        let _ = output.send(Playback::Failed {
            serial,
            message: tr!("Unable to start playback. Press Play to retry."),
        });
    }
    active
}

fn needs_range_probe(message: &gst::message::Element) -> bool {
    let Some(headers) = message
        .structure()
        .filter(|s| {
            s.name() == "http-headers" && s.get::<u32>("http-status-code").ok() == Some(200)
        })
        .and_then(|s| s.get::<gst::Structure>("response-headers").ok())
    else {
        return false;
    };
    let mut transport = false;
    for (name, value) in headers.iter() {
        let Ok(text) = value.get::<&str>() else {
            continue;
        };
        if name.eq_ignore_ascii_case("Accept-Ranges") && text.trim().eq_ignore_ascii_case("bytes") {
            return false;
        }
        if name.eq_ignore_ascii_case("Content-Type") {
            let mime = text.split(';').next().unwrap_or_default().trim();
            transport = mime.eq_ignore_ascii_case("video/mp2t");
        }
    }
    transport
}

fn run_player(input: mpsc::Receiver<Control>, output: mpsc::Sender<Playback>, latest: LatestFrame) {
    let mut current: Option<Active> = None;
    let mut volume = 0.8;
    let mut last_status = Instant::now();
    loop {
        match input.recv_timeout(Duration::from_millis(12)) {
            Ok(Control::Open {
                serial,
                url,
                paused,
                ranged,
            }) => {
                current.take();
                current = open_player(&output, serial, url, volume, paused, ranged);
            }
            Ok(Control::Stop) => {
                current.take();
            }
            Ok(Control::Volume(level)) => {
                volume = f64::from(level.clamp(0.0, 1.0));
                if let Some(active) = &current {
                    active.pipeline.0.set_property("volume", volume);
                }
            }
            Ok(control) => {
                if let Some(active) = &mut current {
                    match control {
                        Control::SetPlaying(playing) => {
                            if playing && active.ended {
                                if active.sequential {
                                    // Replay from a fresh connection, never a byte seek.
                                    active.ended =
                                        active.pipeline.0.set_state(gst::State::Ready).is_err();
                                } else {
                                    active.seek(0.0);
                                }
                            }
                            active.monitor.invalidate();
                            active.playing = playing && !active.ended;
                            active.set_transport();
                        }
                        Control::Speed(rate) => {
                            let old = active.speed;
                            active.speed = rate;
                            if !active.ended && !active.seek(active.position()) {
                                active.speed = old;
                                let _ = output.send(Playback::RateFailed {
                                    serial: active.serial,
                                    requested: rate,
                                    retained: old,
                                });
                            }
                        }
                        Control::Seek(seconds) => {
                            if !active.seek(seconds) {
                                let _ = output.send(Playback::SeekFailed {
                                    serial: active.serial,
                                });
                            }
                        }
                        Control::Audio(index) => {
                            active.audio_index = index;
                            active.select_tracks();
                        }
                        Control::Subtitle(index) => {
                            active.sub_index = index;
                            active.select_tracks();
                        }
                        _ => {}
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let Some(active) = &mut current else { continue };
        active.recover_clock();
        let preroll = active.sink.try_pull_preroll(gst::ClockTime::ZERO);
        let sample = active
            .sink
            .try_pull_sample(gst::ClockTime::ZERO)
            .or(preroll);
        match active.retry_seek(sample.is_some()) {
            Ok(true) => continue,
            Ok(false) => {}
            Err(_) => {
                let _ = output.send(Playback::Failed {
                    serial: active.serial,
                    message: tr!("Cannot decode this position. Retry or switch quality."),
                });
                current.take();
                continue;
            }
        }
        if let Some(sample) = sample
            && let Some(pixels) = sample_pixels(&sample)
            && let Ok(mut frame) = latest.lock()
        {
            active.got_frame = true;
            active.buffered_url = None;
            if active.waiting.take().is_some() && active.playing {
                active.set_transport();
            }
            *frame = Some(VideoFrameUpdate {
                serial: active.serial,
                second: sample_second(&sample),
                pixels,
            });
        }
        let mut failed = false;
        let mut probe = None;
        while let Some(message) = active.bus.pop() {
            match message.view() {
                // Some signed URLs have no TS suffix. Probe before the ring
                // buffer waits for the entire stream during type detection.
                gst::MessageView::Element(e)
                    if active.buffered_url.is_some() && needs_range_probe(e) =>
                {
                    probe = active.buffered_url.take();
                    break;
                }
                gst::MessageView::Error(_) => {
                    if active.buffered_url.is_some() && active.seeker.is_transport() {
                        probe = active.buffered_url.take();
                        break;
                    }
                    active.playing = false;
                    let _ = output.send(Playback::Failed {
                        serial: active.serial,
                        message: tr!("Playback stopped. Press Play to retry or switch quality."),
                    });
                    failed = true;
                    break;
                }
                gst::MessageView::Eos(_) => {
                    active.pacing = Pacing::Idle;
                    active.waiting = None;
                    active.ended = true;
                    active.playing = false;
                    active.set_transport();
                    let _ = output.send(Playback::Ended {
                        serial: active.serial,
                    });
                    let _ = output.send(active.status("Finished"));
                }
                gst::MessageView::Buffering(buffering) => {
                    let was_buffering = active.buffer_percent < 100;
                    active.buffer_percent = buffering.percent().clamp(0, 100);
                    if was_buffering != (active.buffer_percent < 100) {
                        active.set_transport();
                    }
                }
                gst::MessageView::StreamCollection(streams) => {
                    let _ = output.send(active.collection(&streams.stream_collection()));
                }
                _ => {}
            }
        }
        if let Some(url) = probe {
            let (serial, paused) = (active.serial, !active.playing);
            current.take();
            current = open_player(&output, serial, url, volume, paused, true);
        } else if failed {
            current.take();
        } else if last_status.elapsed() >= Duration::from_millis(100) {
            let message = if active.ended {
                "Finished"
            } else if active.buffer_percent < 100 {
                "Buffering…"
            } else if active.playing {
                ""
            } else {
                "Paused"
            };
            if !active.sequential
                && let Some(spans) = active.monitor.changed(&active.pipeline.0)
            {
                let _ = output.send(Playback::Buffered {
                    serial: active.serial,
                    spans,
                });
            }
            let _ = output.send(active.status(message));
            last_status = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_restarts_at_the_media_boundary_after_a_stall_at_any_speed() {
        let ms = gst::ClockTime::from_mseconds;
        for (rate, media_delta) in [(0.5, 20), (1.0, 40), (2.0, 80)] {
            let mut pacing = Pacing::Idle;
            assert!(!pacing.observe(ms(68_000), ms(1000), rate, true));
            let end = ms(68_000 + media_delta);
            assert!(!pacing.observe(end, ms(1100), rate, true));
            assert!(!pacing.observe(end, ms(1200), rate, false));
            assert!(pacing.observe(end, ms(1300), rate, false));
            assert!(matches!(pacing, Pacing::Rebuffering(t) if t == ms(1040)));
        }
    }

    #[test]
    fn a_moving_track_or_a_clock_reset_is_not_an_underrun() {
        let ms = gst::ClockTime::from_mseconds;
        let mut pacing = Pacing::Idle;
        for tick in 1..=10 {
            assert!(!pacing.observe(ms(300), ms(tick * 100), 1., true));
        }
        for tick in 1..=10 {
            assert!(!pacing.observe(ms(300 + tick * 100), ms(1000 + tick * 100), 1., false));
        }
        assert!(!pacing.observe(ms(70), ms(0), 1., false));
        assert!(!pacing.observe(ms(70), ms(150), 1., false));
        assert!(!pacing.holding());
    }

    #[test]
    fn read_rate_samples_real_bytes_and_resets_after_idle_or_seek() {
        let start = Instant::now();
        let mut rate = ReadRate::new(start);
        assert_eq!(rate.sample(start), 0);
        rate.bytes.store(512 * 1024, Ordering::Relaxed);
        assert_eq!(rate.sample(start + Duration::from_millis(500)), 1024 * 1024);
        assert_eq!(rate.sample(start + Duration::from_millis(600)), 1024 * 1024);
        assert_eq!(rate.sample(start + Duration::from_secs(1)), 0);
        rate.bytes.store(5555, Ordering::Relaxed);
        rate.reset(start + Duration::from_secs(2));
        assert_eq!(rate.sample(start + Duration::from_secs(3)), 0);
    }

    fn status_after(player: &Player, check: impl Fn(f32, f32, &str) -> bool) -> (f32, f32) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let timeout = deadline.saturating_duration_since(Instant::now());
            let update = player.states.recv_timeout(timeout).expect("player status");
            match update {
                Playback::Status {
                    position,
                    duration,
                    message,
                    ..
                } if check(position, duration, message) => {
                    return (position, duration);
                }
                Playback::Failed { message, .. } => panic!("{message}"),
                Playback::SeekFailed { .. } => panic!("seek failed"),
                _ => {}
            }
        }
    }

    fn fixture_url() -> Url {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            gst::init().unwrap();
            if let Some(anchors) = std::env::var_os("SSL_CERT_FILE") {
                use gio::prelude::TlsBackendExt;
                let database =
                    gio::TlsFileDatabase::new(std::path::PathBuf::from(anchors)).unwrap();
                gio::TlsBackend::default().set_default_database(Some(&database));
            }
        });
        Url::parse(&std::env::var("PIKPAK_TEST_FIXTURE_URL").unwrap()).unwrap()
    }

    #[test]
    #[ignore = "requires a local HTTPS fixture with FFmpeg available"]
    fn prepared_quality_has_a_seekable_private_copy_and_cleans_up() {
        let url = fixture_url();
        let (out, _) = mpsc::channel();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (dir, local) = quality::prepare(url, &stop, &out).unwrap();
        let switch = quality::Switch {
            serial: 2,
            duration: 0.,
            position: 2.,
            video: true,
            allow_copy: false,
        };
        let player = switch.open(local.clone(), &stop).unwrap();
        drop(player);
        let path = local.to_file_path().unwrap();
        assert!(path.is_file());
        drop(dir);
        assert!(!path.exists());
    }

    #[test]
    #[ignore = "requires a local HTTPS fixture of at least 10 seconds"]
    fn double_speed_survives_a_seek() {
        let url = fixture_url();
        let player = Player::start();
        let send = |cmd| player.commands.send(cmd).unwrap();
        send(Control::Volume(0.0));
        send(Control::Open {
            ranged: false,
            serial: 5,
            url,
            paused: true,
        });
        status_after(&player, |_, d, m| d > 9. && m == "Paused");
        send(Control::Speed(2.));
        send(Control::Seek(2.));
        status_after(&player, |p, _, m| (p - 2.).abs() < 0.15 && m == "Paused");
        send(Control::SetPlaying(true));
        let (start, _) = status_after(&player, |p, _, _| p > 2.1);
        let now = Instant::now();
        let (end, _) = status_after(&player, |p, _, _| p >= start + 1.5);
        let rate = (end - start) / now.elapsed().as_secs_f32();
        assert!((1.55..2.55).contains(&rate), "Measured rate {rate}");
        send(Control::Stop);
    }

    #[test]
    #[ignore = "requires a local 12-second HTTPS fixture with red, green and blue thirds"]
    fn timeline_previews_follow_nonsequential_seeks_and_skip_a_missing_rendition() {
        let url = fixture_url();
        let worker = preview::PreviewWorker::start(vec![url.join("missing.mp4").unwrap(), url], 12);
        for (target, channel) in [(1, 0), (10, 2), (5, 1), (0, 0)] {
            worker.request(target);
            let (time, pixels) = worker.frames.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(time, target);
            let frame = pixels.expect("preview decoded");
            let center = ((frame.height / 2 * frame.width + frame.width / 2) * 3) as usize;
            let pixel = &frame.rgb[center..center + 3];
            assert!(
                pixel[channel] > 175
                    && pixel[(channel + 1) % 3] < 60
                    && pixel[(channel + 2) % 3] < 60,
                "wrong frame for second {time}: {pixel:?}"
            );
        }
    }

    #[test]
    #[ignore = "requires a local 12-second seekable HTTPS video"]
    fn preview_worker_coalesces_motion_and_reads_ahead_from_the_final_position() {
        let worker = preview::PreviewWorker::start(vec![fixture_url()], 12);
        for second in [1, 9, 3, 8, 6] {
            worker.request(second);
        }
        let (second, frame) = worker.frames.recv_timeout(Duration::from_secs(8)).unwrap();
        assert_eq!(second, 6);
        assert!(frame.is_some());
        let (next, _) = worker.nearby.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(next, 7);
        worker.request(-1);
        worker.request(2);
        assert_eq!(
            worker
                .frames
                .recv_timeout(Duration::from_secs(4))
                .unwrap()
                .0,
            2
        );
    }

    #[cfg(unix)]
    fn reconnect_fixture() -> (tempfile::TempDir, crate::cloud::Cloud, crate::cloud::Entry) {
        let tmp = tempfile::tempdir().unwrap();
        let cloud = crate::cloud::Cloud {
            binary: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/pikpak.sh")
                .into_os_string(),
            profile: tmp.path().join("profile"),
        };
        std::fs::write(
            tmp.path().join("reply-get --raw"),
            r#"{"id":"clip","kind":"drive#file","name":"test.mp4","size":8192,"hash":"v1"}"#,
        )
        .unwrap();
        let entry = cloud.entry("clip").unwrap();
        (tmp, cloud, entry)
    }

    #[test]
    #[cfg(unix)]
    fn seek_recovery_rejects_a_replaced_file_before_requesting_a_url() {
        let (tmp, cloud, mut entry) = reconnect_fixture();
        entry.revision = "old".into();
        let sources = crate::cloud::Sources {
            original: crate::cloud::https_url("https://example.invalid/expired"),
            stream: None,
            resolution: String::new(),
        };
        let choices = quality::initial(&sources, true, 720);
        let check = quality::Check::recover(
            0,
            &choices[0],
            cloud,
            entry,
            quality::Switch {
                serial: 2,
                position: 6.,
                duration: 12.,
                video: true,
                allow_copy: false,
            },
        );
        let result = check.incoming.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(result, quality::Checked::RefreshFailed(message)
            if message.contains("item changed")));
        let calls = std::fs::read(tmp.path().join("calls")).unwrap();
        assert!(!String::from_utf8_lossy(&calls).contains("--url-type"));
    }

    #[test]
    #[cfg(unix)]
    #[ignore = "requires a local 12-second HTTPS fixture with red, green and blue thirds"]
    fn refreshed_source_decodes_at_the_jump_before_resuming() {
        let url = fixture_url();
        let (tmp, cloud, entry) = reconnect_fixture();
        std::fs::write(
            tmp.path().join("reply-get --url-type=all"),
            serde_json::json!({"download_url":url.as_str()}).to_string(),
        )
        .unwrap();
        let sources = crate::cloud::Sources {
            original: Some(url.join("expired.mp4").unwrap()),
            stream: None,
            resolution: String::new(),
        };
        let choices = quality::initial(&sources, true, 720);
        let check = quality::Check::recover(
            0,
            &choices[0],
            cloud,
            entry,
            quality::Switch {
                serial: 23,
                position: 6.,
                duration: 12.,
                video: true,
                allow_copy: false,
            },
        );
        let quality::Checked::Ready(ready) = check
            .incoming
            .recv_timeout(Duration::from_secs(15))
            .unwrap()
        else {
            panic!("the renewed source should be ready at the requested position")
        };
        assert!(ready.local.is_none());
        assert!(ready.refreshed.as_ref() == Some(&url));
        let frame = ready.player.frame.lock().unwrap().take().unwrap();
        assert_eq!((frame.serial, frame.second), (23, Some(6)));
        assert!(frame.pixels.rgb[1] > 175);
        status_after(&ready.player, |p, _, m| {
            (p - 6.).abs() < 0.1 && m == "Paused"
        });
        ready
            .player
            .commands
            .send(Control::SetPlaying(true))
            .unwrap();
        status_after(&ready.player, |p, _, m| p > 6.1 && m.is_empty());
    }

    #[test]
    #[ignore = "requires a local 12-second HTTPS fixture with red, green and blue thirds"]
    fn direct_switch_keeps_the_target_paused_and_reuses_the_same_decoder() {
        let url = fixture_url();
        let request = quality::Switch {
            serial: 19,
            duration: 12.,
            position: 9.,
            video: true,
            allow_copy: false,
        };
        let check = quality::Check::start(2, url, request);
        let quality::Checked::Ready(ready) = check
            .incoming
            .recv_timeout(Duration::from_secs(15))
            .unwrap()
        else {
            panic!("a seekable stream must switch without preparing a copy");
        };
        assert!(ready.local.is_none());
        let frame = ready
            .player
            .frame
            .lock()
            .unwrap()
            .take()
            .expect("target still");
        assert_eq!(frame.serial, 19);
        assert_eq!(frame.second, Some(9));
        assert!(frame.pixels.rgb[2] > 175);
        status_after(&ready.player, |p, _, m| {
            (p - 9.).abs() < 0.1 && m == "Paused"
        });
        ready
            .player
            .commands
            .send(Control::SetPlaying(true))
            .unwrap();
        status_after(&ready.player, |p, _, m| p > 9.1 && m.is_empty());
    }

    #[test]
    #[ignore = "requires a local 12-second HTTPS fixture with red, green and blue thirds"]
    fn a_mismatched_rendition_does_not_publish_or_download_a_temporary_copy() {
        let request = quality::Switch {
            serial: 42,
            duration: 240.,
            position: 7.,
            video: true,
            allow_copy: true,
        };
        let check = quality::Check::start(1, fixture_url(), request);
        assert!(matches!(
            check.incoming.recv_timeout(Duration::from_secs(15)),
            Ok(quality::Checked::Failed)
        ));
    }

    #[test]
    #[ignore = "requires a local seekable HTTPS fixture of at least 5 seconds"]
    fn paused_seeks_stay_paused_and_resume_from_the_requested_frame() {
        let url = fixture_url();
        let player = Player::start();
        let send = |command| player.commands.send(command).unwrap();
        send(Control::Volume(0.0));
        send(Control::Open {
            ranged: false,
            serial: 1,
            url,
            paused: true,
        });
        let (_, duration) = status_after(&player, |_, d, message| d >= 5.0 && message == "Paused");
        let target = duration / 2.0;
        send(Control::Seek(target));
        let paused = |p: f32, _: f32, msg: &str| (p - target).abs() < 0.15 && msg == "Paused";
        status_after(&player, paused);
        status_after(&player, paused);
        send(Control::SetPlaying(true));
        status_after(&player, |p, _, msg| p > target + 0.2 && msg.is_empty());
        send(Control::SetPlaying(false));
        let (position, _) = status_after(&player, |_, _, msg| msg == "Paused");
        let (still, _) = status_after(&player, |_, _, msg| msg == "Paused");
        assert!((position - still).abs() < 0.05);
        send(Control::Stop);
    }

    #[test]
    #[ignore = "requires FFmpeg with libx265, tsdemux and HEVC playback"]
    fn long_gop_transport_seek_decodes_the_requested_picture_before_resuming() {
        gst::init().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("video.ts");
        // Compare actual pixel content, not just the position query. A decoder
        // with missing reference pictures can report the right time on gray.
        let video = concat!(
            "testsrc2=s=320x180:r=24:d=36,",
            "drawbox=x=90:y=50:w=140:h=80:t=fill:color=black,",
            "drawbox=x=90:y=50:w=140:h=80:t=fill:color=red:enable='between(t,30,31)',",
            "drawbox=x=90:y=50:w=140:h=80:t=fill:color=lime:enable='between(t,9,10)',",
            "drawbox=x=90:y=50:w=140:h=80:t=fill:color=blue:enable='between(t,18,19)'"
        );
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                video,
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000:cl=stereo",
                "-t",
                "36",
                "-c:a",
                "aac",
                "-c:v",
                "libx265",
                "-preset",
                "ultrafast",
                "-x265-params",
                "pools=2:frame-threads=2:keyint=384:min-keyint=384:scenecut=0:log-level=error",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let player = Player::start();
        let send = |command| player.commands.send(command).unwrap();
        send(Control::Volume(0.0));
        send(Control::Open {
            serial: 1,
            url: Url::from_file_path(&path).unwrap(),
            paused: true,
            ranged: false,
        });
        status_after(&player, |_, d, msg| d > 34. && msg == "Paused");
        for (channel, target) in [30.5_f32, 9.5, 18.5].into_iter().enumerate() {
            *player.frame.lock().unwrap() = None;
            send(Control::Seek(target));
            status_after(&player, |pos, _, msg| {
                (pos - target).abs() < 0.15
                    && msg == "Paused"
                    && player.frame.lock().unwrap().is_some()
            });
            let frame = player.frame.lock().unwrap().take().unwrap();
            assert_eq!(frame.second, Some(target as i32));
            let p = &frame.pixels;
            let center = ((p.height / 2 * p.width + p.width / 2) * 3) as usize;
            assert!(
                p.rgb[center + channel] > 180 && p.rgb[center + (channel + 1) % 3] < 70,
                "Wrong picture at {target}s"
            );
        }
        send(Control::SetPlaying(true));
        status_after(&player, |pos, _, msg| {
            (18.7..19.2).contains(&pos) && msg.is_empty()
        });
        send(Control::Stop);
    }
}
