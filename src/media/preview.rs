// Timeline previews use a separate, silent decoder. Only the latest pointer
// position matters, even if opening the stream takes several seconds.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

// Keep the quick image close to the pointer even for unusually long GOPs.
pub fn preview_radius(duration: f32) -> i32 {
    ((duration * 0.05) as i32).clamp(2, 15)
}

pub struct PreviewWorker {
    wake: mpsc::SyncSender<()>,
    target: Arc<AtomicI32>,
    pub frames: mpsc::Receiver<(i32, Option<Arc<Pixels>>)>,
    pub nearby: mpsc::Receiver<(i32, Pixels)>,
    stopped: Arc<AtomicBool>,
}

impl PreviewWorker {
    pub fn start(urls: Vec<Url>, expected: i32) -> Self {
        Self::with_recorder(urls, expected, |_, _| {})
    }

    pub fn with_recorder(
        urls: Vec<Url>,
        expected: i32,
        record: impl Fn(i32, &Pixels) + Send + 'static,
    ) -> Self {
        let (wake, input) = mpsc::sync_channel(1);
        let (output, frames) = mpsc::channel();
        let (ahead, nearby) = mpsc::sync_channel(8);
        let stopped = Arc::new(AtomicBool::new(false));
        let cancelled = stopped.clone();
        let target = Arc::new(AtomicI32::new(-1));
        let wanted = target.clone();
        thread::spawn(move || {
            let mut sources = urls.into_iter();
            // Preroll once. A hover then needs only a seek, not a second
            // network handshake and decoder startup.
            let mut decoder = sources
                .next()
                .and_then(|url| PreviewDecoder::open(&url, cancelled.clone(), expected).ok());
            while input.recv().is_ok() && !cancelled.load(Ordering::Acquire) {
                let second = wanted.load(Ordering::Acquire);
                if second < 0 {
                    continue;
                }
                let current = || wanted.load(Ordering::Acquire) == second;
                let pixels = loop {
                    if !current() || cancelled.load(Ordering::Acquire) {
                        break None;
                    }
                    if let Some(reader) = &decoder
                        && let Ok(frame) = reader.frame(second, &current, &ahead)
                    {
                        break Some(frame);
                    }
                    // A superseded seek isn't a stream error. Keep the decoder
                    // and flush it with the latest target on the next wakeup.
                    if !current() || cancelled.load(Ordering::Acquire) {
                        break None;
                    }
                    let Some(other) = sources.next() else {
                        break None;
                    };
                    decoder = PreviewDecoder::open(&other, cancelled.clone(), expected).ok();
                };
                if current() {
                    let pixels = pixels.map(Arc::new);
                    if output.send((second, pixels.clone())).is_err() {
                        break;
                    }
                    // Never put a disk write on the path to displaying the frame.
                    if let Some(pixels) = pixels
                        && current()
                        && !cancelled.load(Ordering::Acquire)
                        && let Some(reader) = &decoder
                    {
                        record(second, &pixels);
                        reader.neighbors(second, &current, &ahead);
                    }
                }
            }
        });
        Self {
            wake,
            target,
            frames,
            nearby,
            stopped,
        }
    }

    pub fn request(&self, second: i32) {
        if self.target.swap(second, Ordering::AcqRel) != second && second >= 0 {
            let _ = self.wake.try_send(());
        }
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

struct PreviewDecoder {
    pipeline: Pipeline,
    sink: AppSink,
    bus: gst::Bus,
    stop: Arc<AtomicBool>,
    seeker: seeking::Seeker,
}

impl PreviewDecoder {
    fn open(url: &Url, stop: Arc<AtomicBool>, expected: i32) -> Result<Self> {
        let ranged = quality::transport_stream(url);
        let mut decoder = Self::open_source(url, stop.clone(), ranged)?;
        let mut length = decoder.pipeline.0.query_duration::<gst::ClockTime>();
        if length.is_none_or(|d| d.is_zero())
            && !ranged
            && url.scheme() == "https"
            && !stop.load(Ordering::Acquire)
        {
            drop(decoder);
            decoder = Self::open_source(url, stop, true)?;
            length = decoder.pipeline.0.query_duration::<gst::ClockTime>();
        }
        if expected > 0 {
            anyhow::ensure!(
                length.is_some_and(|t| t.seconds().abs_diff(expected as u64) <= 2),
                "Preview duration mismatch"
            );
        }
        Ok(decoder)
    }

    fn open_source(url: &Url, stop: Arc<AtomicBool>, ranged: bool) -> Result<Self> {
        let bin = gst::parse::bin_from_description(
            "videoconvertscale add-borders=true ! video/x-raw,format=RGB,width=256,height=144,pixel-aspect-ratio=1/1 ! appsink name=preview sync=false max-buffers=1 drop=false wait-on-eos=false",
            true,
        )?;
        let sink = bin
            .by_name("preview")
            .and_then(|element| element.downcast::<AppSink>().ok())
            .context("Preview sink unavailable")?;
        let pipeline = Pipeline(
            gst::ElementFactory::make("playbin3")
                .property("uri", url.as_str())
                .property("video-sink", &bin)
                .property("volume", 0.0_f64)
                .build()?,
        );
        if ranged {
            crate::thumbnails::attach_range_source(&pipeline.0, url.clone(), false)?
                .context("Preview requires byte ranges")?;
        }
        pipeline.0.set_property_from_str("flags", "video");
        // A frame-threaded decoder otherwise reads many more frames before
        // returning even the very first keyframe over a slow connection.
        if let Some(bin) = pipeline.0.downcast_ref::<gst::Bin>() {
            bin.connect_deep_element_added(|_, _, element| {
                if element
                    .factory()
                    .is_some_and(|factory| factory.name().starts_with("avdec_"))
                    && element.has_property_with_type("max-threads", i32::static_type())
                {
                    element.set_property("max-threads", 1i32);
                }
            });
        }
        let bus = pipeline.0.bus().context("Preview bus unavailable")?;
        let decoder = Self {
            seeker: seeking::Seeker::attach(&pipeline.0),
            pipeline,
            sink,
            bus,
            stop,
        };
        decoder.pipeline.0.set_state(gst::State::Paused)?;
        decoder.pull(&|| true)?;
        Ok(decoder)
    }

    fn pull(&self, current: &impl Fn() -> bool) -> Result<gst::Sample> {
        let deadline = Instant::now() + Duration::from_secs(8);
        while current() && !self.stop.load(Ordering::Acquire) && Instant::now() < deadline {
            let sample = self
                .sink
                .try_pull_preroll(gst::ClockTime::from_mseconds(20));
            if self.seeker.retry(&self.pipeline.0)? {
                continue;
            }
            if let Some(sample) = sample {
                return Ok(sample);
            }
            if self
                .bus
                .pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos])
                .is_some()
            {
                break;
            }
        }
        anyhow::bail!("No video preview")
    }

    // Read at most two adjacent seconds from the current stream, without
    // another random seek. Stop immediately when the pointer moves on.
    fn neighbors(
        &self,
        second: i32,
        current: &impl Fn() -> bool,
        output: &mpsc::SyncSender<(i32, Pixels)>,
    ) {
        if !current()
            || self.stop.load(Ordering::Acquire)
            || self.pipeline.0.set_state(gst::State::Playing).is_err()
        {
            return;
        }
        let deadline = Instant::now() + Duration::from_millis(350);
        let mut last = second;
        while current() && !self.stop.load(Ordering::Acquire) && Instant::now() < deadline {
            let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::from_mseconds(15)) else {
                if self.sink.is_eos() {
                    break;
                }
                continue;
            };
            let Some(time) = sample_second(&sample) else {
                break;
            };
            if time > second + 2 || time < second {
                break;
            }
            if time > last {
                if let Some(pixels) = sample_pixels(&sample) {
                    let _ = output.try_send((time, pixels));
                }
                last = time;
                if time == second + 2 {
                    break;
                }
            }
        }
        let _ = self.pipeline.0.set_state(gst::State::Paused);
    }

    fn frame(
        &self,
        second: i32,
        current: &impl Fn() -> bool,
        output: &mpsc::SyncSender<(i32, Pixels)>,
    ) -> Result<Pixels> {
        let target = gst::ClockTime::from_seconds(second as u64);
        let duration = self
            .pipeline
            .0
            .query_duration::<gst::ClockTime>()
            .map_or(0.0, |d| d.mseconds() as f32 / 1000.);
        if !self.seeker.needs_preroll()
            && duration >= 30.0
            && self
                .pipeline
                .0
                .seek_simple(
                    gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_BEFORE,
                    target,
                )
                .is_ok()
        {
            let first = self.pull(current)?;
            if let Some(time) = sample_second(&first)
                && (0..=preview_radius(duration)).contains(&(second - time))
                && let Some(frame) = sample_pixels(&first)
            {
                if time == second {
                    return Ok(frame);
                }
                if current() {
                    let _ = output.try_send((time, frame));
                    // The stream is already positioned at the preceding keyframe.
                    // Advance along this connection instead of fetching it twice.
                    self.pipeline.0.set_state(gst::State::Playing)?;
                    let result = self.refine(time, second, current, output);
                    let _ = self.pipeline.0.set_state(gst::State::Paused);
                    return result;
                }
            }
        }
        anyhow::ensure!(
            current() && !self.stop.load(Ordering::Acquire),
            "Preview cancelled"
        );
        anyhow::ensure!(
            self.seeker.seek(&self.pipeline.0, 1.0, target),
            "Preview seek failed"
        );
        let sample = self.pull(current)?;
        anyhow::ensure!(
            sample_second(&sample).is_some_and(|t| t.abs_diff(second) <= 1),
            "Wrong preview position"
        );
        sample_pixels(&sample).context("Cannot decode timeline image")
    }

    fn refine(
        &self,
        mut last: i32,
        target: i32,
        current: &impl Fn() -> bool,
        output: &mpsc::SyncSender<(i32, Pixels)>,
    ) -> Result<Pixels> {
        let deadline = Instant::now() + Duration::from_secs(16);
        while current() && !self.stop.load(Ordering::Acquire) && Instant::now() < deadline {
            let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::from_mseconds(15)) else {
                if self.sink.is_eos() {
                    break;
                }
                continue;
            };
            let Some(time) = sample_second(&sample) else {
                continue;
            };
            if time <= last {
                continue;
            }
            if time > target {
                break;
            }
            if let Some(pixels) = sample_pixels(&sample) {
                if time == target {
                    return Ok(pixels);
                }
                let _ = output.try_send((time, pixels));
                last = time;
            }
        }
        anyhow::bail!("Preview refinement interrupted")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires FFmpeg with libx264 and GStreamer video plugins"]
    fn long_gop_emits_the_keyframe_with_its_own_time_then_the_requested_second() {
        gst::init().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("seek.mp4");
        // Red keyframe at 10s, green at 13s. A stale frame marked as
        // exact, or a missing early frame, must both fail this test.
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:s=256x144:r=10:d=80",
                "-vf",
                "drawbox=c=lime:t=fill:enable='gte(t,13)'",
                "-c:v",
                "libx264",
                "-g",
                "100",
                "-sc_threshold",
                "0",
                "-threads",
                "2",
                "-preset",
                "veryfast",
            ])
            .arg(&file)
            .status()
            .unwrap();
        assert!(status.success());
        let worker = PreviewWorker::start(vec![Url::from_file_path(&file).unwrap()], 80);
        worker.request(13);
        let (first, coarse) = worker.nearby.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first, 10);
        assert!(coarse.rgb[0] > 180 && coarse.rgb[1] < 60);
        let (second, exact) = worker.frames.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(second, 13);
        let exact = exact.unwrap();
        assert!(exact.rgb[1] > 180 && exact.rgb[0] < 60);
    }
}
