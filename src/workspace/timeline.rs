use super::*;
use crate::media::preview::{PreviewWorker, preview_radius};
use reqwest::Url;

// Cache recent playback and requested previews together, only for this file.
// At most 72 frames of 256x144 RGB (7.6 MiB). Nothing is written to disk.
const CACHE_SIZE: usize = 72;
const SETTLE: Duration = Duration::from_millis(75);
const SWEEP_INTERVAL: Duration = Duration::from_millis(450);
const WARMUP: Duration = Duration::from_millis(350);
const IDLE: Duration = Duration::from_secs(45);

// A stationary hover starts immediately. During a sweep, let a seek get
// far enough to return a frame instead of cancelling it on every pixel.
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

    fn allow(&mut self, now: Instant) -> bool {
        if self.sweeping
            && self
                .pointer
                .is_some_and(|(_, t)| now.duration_since(t) < SETTLE)
            && self
                .last_seek
                .is_some_and(|t| now.duration_since(t) < SWEEP_INTERVAL)
        {
            return false;
        }
        self.last_seek = Some(now);
        true
    }
}

#[derive(Default)]
pub(super) struct Timeline {
    motion: Motion,
    urls: Vec<Url>,
    worker: Option<PreviewWorker>,
    cache: VecDeque<(i32, Image)>,
    requested: Option<i32>,
    opened: Option<Instant>,
    last_use: Option<Instant>,
    last_played: Option<i32>,
}

impl Timeline {
    pub(super) fn reset(&mut self, deck: &Transport, urls: Vec<Url>) {
        *self = Self {
            urls,
            ..Self::default()
        };
        deck.set_preview_frame(Image::default());
        deck.set_preview_second(-1);
        deck.set_preview_failed(false);
    }

    fn insert(&mut self, second: i32, image: Image) {
        self.cache.retain(|(time, _)| *time != second);
        self.cache.push_back((second, image));
        if self.cache.len() > CACHE_SIZE {
            self.cache.pop_front();
        }
    }

    // A frame already decoded for playback costs no extra stream request.
    pub(super) fn record(&mut self, second: Option<i32>, pixels: &Pixels) {
        let Some(second) = second else { return };
        if self.urls.is_empty() || self.last_played == Some(second) {
            return;
        }
        self.last_played = Some(second);
        if !self.cache.iter().any(|(time, _)| *time == second) {
            self.insert(second, reduced_frame(pixels));
        }
    }

    fn show(deck: &Transport, second: i32, image: Image) {
        deck.set_preview_frame(image);
        deck.set_preview_second(second);
        deck.set_preview_failed(false);
    }

    pub(super) fn tick(&mut self, deck: &Transport, visible: bool) {
        if self.urls.is_empty() {
            return;
        }
        let ready =
            visible && deck.get_seekable() && deck.get_show_frame() && !deck.get_loading_source();
        let target = if ready { deck.get_hover_second() } else { -1 };
        let now = Instant::now();
        self.motion.observe(target, now);
        let radius = preview_radius(deck.get_duration());
        if deck.get_preview_radius() != radius {
            deck.set_preview_radius(radius);
        }
        if ready && self.opened.is_none() {
            self.opened = Some(now);
        }
        if ready
            && self.worker.is_none()
            && self.last_use.is_none()
            && deck.get_buffer_percent() == 100
            && self.opened.is_some_and(|t| t.elapsed() >= WARMUP)
        {
            self.worker = Some(PreviewWorker::start(self.urls.clone()));
            self.last_use = Some(now);
        }
        while let Some((second, pixels)) = self
            .worker
            .as_ref()
            .and_then(|worker| worker.frames.try_recv().ok())
        {
            if let Some(pixels) = pixels {
                let image = to_image(&pixels);
                self.insert(second, image.clone());
                if target == second {
                    Self::show(deck, second, image);
                }
            } else if target == second {
                deck.set_preview_failed(true);
            }
        }
        while let Some((second, pixels)) = self
            .worker
            .as_ref()
            .and_then(|worker| worker.nearby.try_recv().ok())
        {
            let image = to_image(&pixels);
            let shown = deck.get_preview_second();
            if close_to(second, target, radius)
                && (shown < 0 || second.abs_diff(target) < shown.abs_diff(target))
            {
                Self::show(deck, second, image.clone());
            }
            self.insert(second, image);
        }
        if target < 0 {
            if self.requested.take().is_some()
                && let Some(worker) = &self.worker
            {
                worker.request(-1);
            }
            if (!ready || !deck.get_is_playing())
                && self.last_use.is_some_and(|t| t.elapsed() >= IDLE)
            {
                self.worker = None;
            }
            return;
        }
        if self.requested == Some(target) && deck.get_preview_second() == target {
            return;
        }
        if let Some(index) = self.cache.iter().position(|(s, _)| *s == target) {
            let (_, image) = self.cache.remove(index).unwrap();
            Self::show(deck, target, image.clone());
            self.cache.push_back((target, image));
            self.requested = Some(target);
            if let Some(worker) = &self.worker {
                worker.request(-1);
            }
            return;
        }
        if self.requested == Some(target) {
            return;
        }
        deck.set_preview_failed(false);
        if let Some((second, image)) = self
            .cache
            .iter()
            .filter(|(time, _)| close_to(*time, target, radius))
            .min_by_key(|(time, _)| time.abs_diff(target))
        {
            Self::show(deck, *second, image.clone());
        }
        if !self.motion.allow(now) {
            return;
        }
        self.requested = Some(target);
        self.last_use = Some(now);
        self.worker
            .get_or_insert_with(|| PreviewWorker::start(self.urls.clone()))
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
            if motion.allow(now) {
                issued.push(i);
            }
        }
        assert_eq!(issued, [0, 10]);
        assert!(motion.allow(first + Duration::from_millis(17 * 45) + SETTLE));
        motion.observe(-1, first + Duration::from_secs(1));
        motion.observe(121, first + Duration::from_secs(1));
        assert!(motion.allow(first + Duration::from_secs(1)));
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
        assert!(timeline.cache.is_empty());
        for second in 0..=CACHE_SIZE as i32 {
            timeline.record(Some(second), &pixels);
            timeline.record(Some(second), &pixels);
        }
        assert_eq!(timeline.cache.len(), CACHE_SIZE);
        assert_eq!(timeline.cache.front().unwrap().0, 1);
        timeline.record(Some(6), &pixels);
        assert_eq!(
            timeline
                .cache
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
