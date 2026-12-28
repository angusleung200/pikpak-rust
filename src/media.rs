use anyhow::{Context, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::AppSink;
use gstreamer_video::{VideoFrame, VideoFrameExt, VideoInfo};
use reqwest::Url;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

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
    let chain = "videoconvertscale ! video/x-raw,format=RGB,width=(int)[1,1920],height=(int)[1,1080],pixel-aspect-ratio=1/1 ! appsink name=frames sync=true max-buffers=1 drop=true";
    let bin = gst::parse::bin_from_description(chain, true)?;
    let app = bin
        .by_name("frames")
        .and_then(|element| element.downcast::<AppSink>().ok())
        .context("GStreamer appsink unavailable")?;
    Ok((bin, app))
}

pub mod captions;
pub mod preview;
pub mod quality;

pub struct Pipeline(pub gst::Element);

impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

pub enum Control {
    Open { serial: u64, url: Url, paused: bool },
    Stop,
    SetPlaying(bool),
    Seek(f32),
    Speed(f64),
    Volume(f32),
    Audio(usize),
    Subtitle(usize),
}

pub enum Playback {
    Status {
        serial: u64,
        position: f32,
        duration: f32,
        buffer_percent: i32,
        message: &'static str,
    },
    Ended {
        serial: u64,
    },
    RateFailed {
        serial: u64,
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

fn sample_second(sample: &gst::Sample) -> Option<i32> {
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

struct Active {
    serial: u64,
    pipeline: Pipeline,
    sink: AppSink,
    bus: gst::Bus,
    playing: bool,
    speed: f64,
    buffer_percent: i32,
    ended: bool,
    video_id: Option<String>,
    audio: Vec<Track>,
    subs: Vec<Track>,
    audio_index: usize,
    sub_index: usize,
}

impl Active {
    fn open(serial: u64, url: Url, volume: f64, paused: bool) -> Result<Self> {
        let (bin, sink) = video_sink()?;
        let pipeline = Pipeline(
            gst::ElementFactory::make("playbin3")
                .property("uri", url.as_str())
                .property("video-sink", &bin)
                .property("volume", volume)
                .build()?,
        );
        if let Ok(tempo) = gst::ElementFactory::make("scaletempo").build() {
            pipeline.0.set_property("audio-filter", &tempo);
        }
        let bus = pipeline.0.bus().context("Player message bus unavailable")?;
        pipeline.0.set_state(if paused {
            gst::State::Paused
        } else {
            gst::State::Playing
        })?;
        Ok(Self {
            serial,
            pipeline,
            sink,
            bus,
            playing: !paused,
            speed: 1.0,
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

    fn status(&self, message: &'static str) -> Playback {
        Playback::Status {
            serial: self.serial,
            position: self.position(),
            duration: self.duration(),
            buffer_percent: self.buffer_percent,
            message,
        }
    }

    fn seek(&mut self, seconds: f32) -> bool {
        if !seconds.is_finite() {
            return false;
        }
        let duration = self.duration();
        let target = seconds.max(0.0).min(if duration > 0.0 {
            duration
        } else {
            seconds.max(0.0)
        });
        if self
            .pipeline
            .0
            .seek(
                self.speed,
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::SeekType::Set,
                gst::ClockTime::from_mseconds((target * 1000.0) as u64),
                gst::SeekType::None,
                gst::ClockTime::NONE,
            )
            .is_ok()
        {
            self.ended = false;
            true
        } else {
            false
        }
    }

    fn set_transport(&self) {
        let state = if self.playing && self.buffer_percent == 100 {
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
                let label = track_name(&stream, "Audio", self.audio.len() + 1);
                self.audio.push(Track { id, label });
            } else if stream_kind.contains(gst::StreamType::TEXT) {
                let label = track_name(&stream, "Subtitle", self.subs.len() + 1);
                self.subs.push(Track { id, label });
            }
        }
        Playback::Tracks {
            serial: self.serial,
            audio: self.audio.iter().map(|track| track.label.clone()).collect(),
            subtitles: std::iter::once("Subtitles off".to_owned())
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
            }) => {
                current.take();
                current = Active::open(serial, url, volume, paused).ok();
                if current.is_none() {
                    let _ = output.send(Playback::Failed {
                        serial,
                        message: "Unable to start playback. Press Play to retry.",
                    });
                }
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
                                active.seek(0.0);
                            }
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
        let preroll = active.sink.try_pull_preroll(gst::ClockTime::ZERO);
        if let Some(sample) = active
            .sink
            .try_pull_sample(gst::ClockTime::ZERO)
            .or(preroll)
            && let Some(pixels) = sample_pixels(&sample)
            && let Ok(mut frame) = latest.lock()
        {
            *frame = Some(VideoFrameUpdate {
                serial: active.serial,
                second: sample_second(&sample),
                pixels,
            });
        }
        let mut failed = false;
        while let Some(message) = active.bus.pop() {
            match message.view() {
                gst::MessageView::Error(_) => {
                    active.playing = false;
                    let _ = output.send(Playback::Failed {
                        serial: active.serial,
                        message: "Playback stopped. Press Play to retry or switch quality.",
                    });
                    failed = true;
                    break;
                }
                gst::MessageView::Eos(_) => {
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
        if failed {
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
            let _ = output.send(active.status(message));
            last_status = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        quality::probe(&local, 0., &stop).unwrap();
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
        let worker = preview::PreviewWorker::start(vec![url.join("missing.mp4").unwrap(), url]);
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
        let worker = preview::PreviewWorker::start(vec![fixture_url()]);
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

    #[test]
    #[ignore = "requires a local seekable HTTPS fixture of at least 5 seconds"]
    fn paused_seeks_stay_paused_and_resume_from_the_requested_frame() {
        let url = fixture_url();
        let player = Player::start();
        let send = |command| player.commands.send(command).unwrap();
        send(Control::Volume(0.0));
        send(Control::Open {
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
}
