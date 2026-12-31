use super::*;
use crate::media::preview::{PreviewWorker, preview_radius};
use crate::{TimelineFrame, thumbnails::strip};
use reqwest::Url;

// Cache recent playback and requested previews together, only for this file.
// The 72 recent frames (7.6 MiB) are independent of the sparse overview.
const CACHE_SIZE: usize = 72;
const SETTLE: Duration = Duration::from_millis(100);
const SWEEP_INTERVAL: Duration = Duration::from_millis(450);
const WARMUP: Duration = Duration::from_millis(350);
const IDLE: Duration = Duration::from_secs(45);

// An uncovered hover starts immediately. With a local picture, wait for the
// pointer to settle before requesting the exact frame over the network.
#[derive(Default)]
struct Motion {
    pointer: Option<(i32, Instant)>,
    last_seek: Option<Instant>,
    sweeping: bool,
}

impl Motion {
    fn observe(&mut self, second: i32, now: Instant) {
        if second < 0 {
            *self = Self::default();
        } else if self.pointer.is_none_or(|(old, _)| old != second) {
            self.sweeping = self
                .pointer
                .is_some_and(|(_, t)| now.duration_since(t) < Duration::from_millis(150));
            self.pointer = Some((second, now));
        }
    }

    fn allow(&mut self, now: Instant, covered: bool) -> bool {
        let waiting = self
            .pointer
            .is_some_and(|(_, t)| now.duration_since(t) < SETTLE);
        let busy = self.sweeping
            && self
                .last_seek
                .is_some_and(|t| now.duration_since(t) < SWEEP_INTERVAL);
        if waiting && (covered || busy) {
            return false;
        }
        self.last_seek = Some(now);
        true
    }
}

// Two budgets: replaying a section must not evict the rest of the overview.
#[derive(Default)]
struct Shots {
    recent: VecDeque<(i32, Image)>,
    overview: std::collections::BTreeMap<i32, Image>,
    held: Option<(i32, TimelineFrame)>,
    version: i32,
}

impl Shots {
    fn insert(&mut self, second: i32, image: Image) {
        self.recent.retain(|(time, _)| *time != second);
        self.recent.push_back((second, image));
        if self.recent.len() > CACHE_SIZE {
            self.recent.pop_front();
        }
        self.version = self.version.wrapping_add(1);
    }

    fn pin(&mut self, second: i32, image: Image) {
        if self.overview.len() < strip::MAX_TILES && self.overview.insert(second, image).is_none() {
            self.version = self.version.wrapping_add(1);
        }
    }

    fn exact(&self, target: i32) -> bool {
        self.overview.contains_key(&target) || self.recent.iter().any(|(t, _)| *t == target)
    }

    // Keep the first visible picture while the decoder works towards the
    // requested second. Intermediate samples are useful on the next move,
    // but following each one here would animate a stationary hover.
    fn hold(&mut self, target: i32, duration: f32) {
        if target < 0 {
            self.held = None;
            return;
        }
        if let Some((at, frame)) = &self.held
            && *at == target
            && (frame.second == target || !self.exact(target))
        {
            return;
        }
        let frame = self.nearest(target, duration);
        self.held = frame.available.then_some((target, frame));
    }

    fn display(&self, target: i32, duration: f32) -> TimelineFrame {
        // Mouse events can arrive between controller ticks. A new target
        // always consults the cache immediately, even before the next tick.
        if let Some((at, frame)) = &self.held
            && *at == target
        {
            return frame.clone();
        }
        self.nearest(target, duration)
    }

    fn nearest(&self, target: i32, duration: f32) -> TimelineFrame {
        if target < 0 {
            return TimelineFrame::default();
        }
        let normal = preview_radius(duration);
        // A sparse overview may initially have only the first eight samples.
        // Never use a random distant image just to fill the popup.
        let radius = if self.overview.is_empty() {
            normal
        } else {
            normal.max((duration / 12.0).ceil().min(120.) as i32)
        };
        // Only the predecessor and successor can be the closest pinned frame.
        let neighbors = self
            .overview
            .range(..=target)
            .next_back()
            .into_iter()
            .chain(self.overview.range(target..).next());
        self.recent
            .iter()
            .map(|(t, frame)| (*t, frame))
            .chain(neighbors.map(|(t, frame)| (*t, frame)))
            .filter(|(time, _)| close_to(*time, target, radius))
            .min_by_key(|(time, _)| time.abs_diff(target))
            .map(|(second, picture)| TimelineFrame {
                available: true,
                second,
                picture: picture.clone(),
            })
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub(super) struct Timeline {
    motion: Motion,
    urls: Vec<Url>,
    preview_not_before: Option<Instant>,
    pub(super) source: Option<strip::Source>,
    strip: Option<strip::Strip>,
    mode: i32,
    pub(super) suspended: bool,
    worker: Option<PreviewWorker>,
    shots: Rc<RefCell<Shots>>,
    requested: Option<i32>,
    opened: Option<Instant>,
    last_use: Option<Instant>,
    last_played: Option<i32>,
}

impl Timeline {
    pub(super) fn seek_preview(&self, seconds: f32, duration: f32) -> TimelineFrame {
        let target = seconds.floor() as i32;
        // A nearby hover image can be seconds away. Enlarging it here
        // makes the real landing frame look like a second jump.
        let shot = self.shots.borrow().nearest(target, duration);
        if !shot.available || shot.second != target {
            return TimelineFrame::default();
        }
        shot
    }

    pub(super) fn set_sources(
        &mut self,
        deck: &Transport,
        urls: Vec<Url>,
        preview_not_before: Option<Instant>,
    ) {
        // A typed 1080p address can start playback before the smaller
        // renditions arrive. Restore cached frames without opening 1080p twice.
        self.preview_not_before = preview_not_before;
        if self.urls == urls {
            return;
        }
        if !urls.is_empty()
            && self.urls.first() == urls.first()
            && !self.shots.borrow().overview.is_empty()
        {
            // A late fallback URL does not invalidate a working low stream.
            self.urls = urls;
            return;
        }
        // A late quality list can improve a provisional source. Retain the
        // pictures already displayed, but disconnect the old decoders.
        self.strip = None;
        self.worker = None;
        self.requested = None;
        self.motion = Motion::default();
        self.last_use = None;
        self.shots.borrow_mut().held = None;
        self.urls = urls;
        deck.set_failed_second(-1);
        let weak = Rc::downgrade(&self.shots);
        deck.on_frame_at(move |target, duration, _version| {
            weak.upgrade()
                .map(|cache| cache.borrow().display(target, duration))
                .unwrap_or_default()
        });
        deck.set_preview_version(self.shots.borrow().version);
    }

    pub(super) fn record(&mut self, second: Option<i32>, pixels: &Pixels) {
        let Some(second) = second else { return };
        if self.urls.is_empty() || self.last_played == Some(second) {
            return;
        }
        self.last_played = Some(second);
        let mut shots = self.shots.borrow_mut();
        if !shots.exact(second) {
            shots.insert(second, reduced_frame(pixels));
        }
    }

    fn worker(&mut self, duration: i32) -> &PreviewWorker {
        self.worker.get_or_insert_with(|| {
            let urls = self.urls.clone();
            if self.mode == 0
                && let Some(source) = self.source.clone()
            {
                PreviewWorker::with_recorder(urls, duration, move |second, pixels| {
                    source.remember(duration, second, pixels);
                })
            } else {
                PreviewWorker::start(urls, duration)
            }
        })
    }

    fn preload(&mut self, deck: &Transport, ready: bool, target: i32, now: Instant) {
        let mode = deck.get_preview_mode();
        if self.mode != mode {
            self.mode = mode;
            self.strip = None;
            self.worker = None;
            self.requested = None;
            self.last_use = None;
            self.shots.borrow_mut().held = None;
            if mode == 2 {
                let mut shots = self.shots.borrow_mut();
                shots.overview.clear();
                shots.version = shots.version.wrapping_add(1);
            }
        }
        if mode == 2 {
            return;
        }
        if ready && self.opened.is_none() {
            self.opened = Some(now);
        }
        let stable = ready
            && self.preview_not_before.is_none_or(|until| now >= until)
            && deck.get_show_frame()
            && !deck.get_loading_source()
            && !deck.get_seeking()
            && deck.get_buffer_percent() == 100;
        let active = !self.suspended || target >= 0;
        let duration = deck.get_duration().ceil() as i32;
        if self.strip.is_none()
            && duration > 0
            && ready
            && (stable || mode == 0)
            && active
            && let Some(source) = &self.source
        {
            // Restore local pictures while the main pipeline buffers. Wait for
            // the first picture before competing for bandwidth on a cold start.
            self.strip = Some(source.start(self.urls.clone(), duration, mode == 0, stable));
        }
        if let Some(strip) = &self.strip {
            strip.update(stable && active, target);
            // Bound UI work even when many disk hits arrive together.
            for frame in strip.frames.try_iter().take(12) {
                let mut shots = self.shots.borrow_mut();
                match frame {
                    strip::Frame::Overview(second, pixels) => shots.pin(second, to_image(&pixels)),
                    strip::Frame::Hover(second, pixels) => shots.insert(second, to_image(&pixels)),
                }
            }
        }
        if stable
            && active
            && self.worker.is_none()
            && self.last_use.is_none()
            && self.opened.is_some_and(|t| t.elapsed() >= WARMUP)
        {
            self.worker(duration);
            self.last_use = Some(now);
        }
    }

    fn cancel_seek(&mut self) {
        if self.requested.take().is_some()
            && let Some(worker) = &self.worker
        {
            worker.request(-1);
        }
    }

    pub(super) fn tick(&mut self, deck: &Transport, visible: bool) {
        if self.urls.is_empty() {
            return;
        }
        let ready = visible && deck.get_seekable();
        let target = if !ready {
            -1
        } else if deck.get_hover_second() >= 0 {
            deck.get_hover_second()
        } else if deck.get_film_open() {
            deck.get_film_second()
        } else {
            -1
        };
        let now = Instant::now();
        self.motion.observe(target, now);
        self.shots.borrow_mut().hold(target, deck.get_duration());
        self.preload(deck, ready, target, now);
        if let Some(worker) = &self.worker {
            while let Ok((second, frame)) = worker.frames.try_recv() {
                if let Some(pixels) = frame {
                    self.shots.borrow_mut().insert(second, to_image(&pixels));
                } else if second == target {
                    deck.set_failed_second(second);
                }
            }
            while let Ok((second, pixels)) = worker.nearby.try_recv() {
                self.shots.borrow_mut().insert(second, to_image(&pixels));
            }
        }
        let version = self.shots.borrow().version;
        if deck.get_preview_version() != version {
            self.shots.borrow_mut().hold(target, deck.get_duration());
            deck.set_preview_version(version);
        }
        if target < 0 {
            self.cancel_seek();
            if (!ready || !deck.get_is_playing())
                && self.last_use.is_some_and(|t| t.elapsed() >= IDLE)
            {
                self.worker = None;
            }
            return;
        }
        let picture = self.shots.borrow().display(target, deck.get_duration());
        if picture.available && picture.second == target {
            if self.requested != Some(target) {
                self.cancel_seek();
            }
            return;
        }
        if self.requested == Some(target)
            || self.preview_not_before.is_some_and(|until| now < until)
        {
            return;
        }
        if deck.get_failed_second() >= 0 {
            deck.set_failed_second(-1);
        }
        if !self.motion.allow(now, picture.available) {
            if picture.available {
                self.cancel_seek();
            }
            return;
        }
        self.requested = Some(target);
        self.last_use = Some(now);
        self.worker(deck.get_duration().ceil() as i32)
            .request(target);
    }
}

fn close_to(second: i32, target: i32, radius: i32) -> bool {
    target >= 0 && second >= 0 && second.abs_diff(target) <= radius as u32
}

// Sample only the destination pixels, once per played second, rather than
// copying a full-resolution frame into the preview cache.
fn reduced_frame(pixels: &Pixels) -> Image {
    let scale = (256.0 / pixels.width as f32)
        .min(144.0 / pixels.height as f32)
        .min(1.0);
    let width = (pixels.width as f32 * scale).round().max(1.0) as usize;
    let height = (pixels.height as f32 * scale).round().max(1.0) as usize;
    let mut image = SharedPixelBuffer::<Rgb8Pixel>::new(width as u32, height as u32);
    let dst = image.make_mut_bytes();
    for y in 0..height {
        let row = y * pixels.height as usize / height * pixels.width as usize;
        for x in 0..width {
            let offset = (row + x * pixels.width as usize / width) * 3;
            let index = (y * width + x) * 3;
            dst[index..index + 3].copy_from_slice(&pixels.rgb[offset..offset + 3]);
        }
    }
    Image::from_rgb8(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_pointer_limits_seeks_and_settles_on_the_last_target() {
        let mut motion = Motion::default();
        let first = Instant::now();
        let mut issued = Vec::new();
        for i in 0..18 {
            let now = first + Duration::from_millis(i * 45);
            motion.observe(i as i32, now);
            if motion.allow(now, false) {
                issued.push(i);
            }
        }
        assert_eq!(issued, [0, 10]);
        assert!(motion.allow(first + Duration::from_millis(17 * 45) + SETTLE, false));
        motion.observe(-1, first + Duration::from_secs(1));
        motion.observe(121, first + Duration::from_secs(1));
        assert!(motion.allow(first + Duration::from_secs(1), false));
    }

    #[test]
    fn a_cached_sweep_waits_for_the_final_hover_before_seeking() {
        let mut motion = Motion::default();
        let first = Instant::now();
        for i in 0..40 {
            let now = first + Duration::from_millis(i * 50);
            motion.observe(i as i32, now);
            assert!(!motion.allow(now, true));
        }
        assert!(motion.allow(first + Duration::from_millis(39 * 50) + SETTLE, true));
    }

    #[test]
    fn the_loading_still_only_shows_the_requested_second() {
        let timeline = Timeline::default();
        timeline.shots.borrow_mut().pin(75, Image::default());
        assert!(!timeline.seek_preview(76.75, 180.).available);
        let shot = timeline.seek_preview(75.75, 180.);
        assert!(shot.available);
        assert_eq!(shot.second, 75);
        assert!(!timeline.seek_preview(87., 180.).available);
        assert!(!timeline.seek_preview(1., 180.).available);
    }

    #[test]
    fn a_stationary_hover_shows_only_the_first_frame_and_the_exact_second() {
        let mut shots = Shots::default();
        shots.hold(90, 180.);
        assert!(!shots.display(90, 180.).available);
        shots.pin(84, Image::default());
        shots.hold(90, 180.);
        for t in 85..90 {
            shots.insert(t, Image::default());
            shots.hold(90, 180.);
            assert_eq!(shots.display(90, 180.).second, 84);
            assert_eq!(shots.display(t, 180.).second, t);
        }
        shots.pin(91, Image::default());
        shots.hold(90, 180.);
        assert_eq!(shots.display(90, 180.).second, 84);
        shots.insert(90, Image::default());
        shots.hold(90, 180.);
        assert_eq!(shots.display(90, 180.).second, 90);
        for t in 100..200 {
            shots.insert(t, Image::default());
        }
        shots.hold(90, 180.);
        assert_eq!(shots.display(90, 180.).second, 90);
        shots.hold(-1, 180.);
        assert!(!shots.display(-1, 180.).available);
        assert_eq!(shots.display(90, 180.).second, 91);
    }

    #[test]
    fn overview_survives_recent_frame_eviction_and_respects_the_target() {
        let mut shots = Shots::default();
        shots.pin(84, Image::default());
        for second in 200..300 {
            shots.insert(second, Image::default());
        }
        assert_eq!(shots.recent.len(), CACHE_SIZE);
        assert!(shots.exact(84));
        assert_eq!(shots.nearest(95, 300.).second, 84);
        assert!(!shots.nearest(120, 300.).available);
        assert!(!shots.nearest(-1, 300.).available);
        shots.insert(95, Image::default());
        assert_eq!(shots.nearest(95, 300.).second, 95);
    }

    #[test]
    fn provisional_images_must_be_close_to_the_current_target() {
        assert!(close_to(84, 90, preview_radius(180.)));
        assert!(!close_to(84, 150, preview_radius(180.)));
        assert!(!close_to(-1, 0, preview_radius(60.)));
        assert!(!close_to(0, -1, preview_radius(60.)));
        assert!(!close_to(15, 18, preview_radius(30.)));
        assert!(!close_to(900, 916, preview_radius(7200.)));
    }

    #[test]
    fn playback_frames_are_sampled_once_per_second_and_bounded_per_video() {
        let mut timeline = Timeline {
            urls: vec![Url::parse("https://example.invalid/film").unwrap()],
            ..Timeline::default()
        };
        let pixels = Pixels {
            width: 2,
            height: 1,
            rgb: vec![42; 6],
        };
        timeline.record(None, &pixels);
        assert!(timeline.shots.borrow().recent.is_empty());
        for second in 0..=CACHE_SIZE as i32 {
            timeline.record(Some(second), &pixels);
            timeline.record(Some(second), &pixels);
        }
        assert_eq!(timeline.shots.borrow().recent.len(), CACHE_SIZE);
        assert_eq!(timeline.shots.borrow().recent.front().unwrap().0, 1);
        timeline.record(Some(6), &pixels);
        assert_eq!(
            timeline
                .shots
                .borrow()
                .recent
                .iter()
                .filter(|(second, _)| *second == 6)
                .count(),
            1
        );
    }

    #[test]
    fn small_previews_keep_the_source_aspect_ratio() {
        for (width, height, expected) in [
            (640, 360, (256, 144)),
            (270, 480, (81, 144)),
            (20, 20, (20, 20)),
        ] {
            let frame = reduced_frame(&Pixels {
                width,
                height,
                rgb: vec![0; (width * height * 3) as usize],
            });
            assert_eq!((frame.size().width, frame.size().height), expected);
        }
    }
}
