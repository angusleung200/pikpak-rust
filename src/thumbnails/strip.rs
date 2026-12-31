// Build a sparse overview independently of the interactive seek decoder.
// Each job shares the existing range reader's 16 MiB limit across all frames.
use super::*;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicI32;

pub const MAX_TILES: usize = 384;
const PAUSED: i32 = -2;
const NO_HOVER: i32 = -1;
const SAVED_HOVERS: usize = 24;
const TILE: (u32, u32) = (192, 108);
const TIME_LIMIT: Duration = Duration::from_secs(180);

#[derive(Clone)]
pub struct Source {
    cache: Arc<DiskCache>,
    client: Client,
    key: RequestKey,
}

impl Thumbnails {
    pub fn strip_source(&self, job: Job, client: Client) -> Source {
        Source {
            cache: self.cache.clone(),
            client,
            key: RequestKey {
                account: job.account,
                generation: job.generation,
                image: hex_hash(&["timeline-v1", &job.entry.id, &job.entry.revision]),
            },
        }
    }
}

pub enum Frame {
    Overview(i32, Pixels),
    Hover(i32, Pixels),
}

pub struct Strip {
    pub frames: mpsc::Receiver<Frame>,
    stop: Arc<AtomicBool>,
    focus: Arc<AtomicI32>,
}

impl Drop for Strip {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Strip {
    pub fn update(&self, active: bool, target: i32) {
        self.focus
            .store(if active { target } else { PAUSED }, Ordering::Release);
    }
}

// Breadth-first bisection covers the whole bar before filling smaller gaps.
// Targets are in seconds. The *decoded* timestamp is used when showing a tile.
fn positions(seconds: i32) -> Vec<i32> {
    // Preserve the old prefix so the first 96 slots still hit the disk cache.
    let limit = if seconds < 30 {
        seconds.max(0) as usize
    } else {
        ((seconds / 5) as usize).clamp(8, MAX_TILES)
    };
    let mut pending = VecDeque::from([(0, seconds)]);
    let mut result = Vec::with_capacity(limit);
    while let Some((lo, hi)) = pending.pop_front() {
        if hi <= lo {
            continue;
        }
        let mid = lo + (hi - lo) / 2;
        result.push(mid);
        if result.len() == limit {
            break;
        }
        pending.push_back((lo, mid));
        pending.push_back((mid + 1, hi));
    }
    result
}

// After the wide first pass, alternate between filling the area under
// the mouse and advancing across the rest of the movie.
fn next_slot(pending: &mut VecDeque<i32>, focus: i32, completed: usize) -> Option<i32> {
    if focus >= 0 && completed >= 31 && completed % 2 == 1 {
        let index = pending
            .iter()
            .enumerate()
            .min_by_key(|(_, t)| t.abs_diff(focus))?
            .0;
        pending.remove(index)
    } else {
        pending.pop_front()
    }
}

// Keyframe seeks can land on the same image many times. Use actual
// timestamps, including the ends, to find places needing accurate seeks.
fn next_detail(times: &BTreeSet<i32>, duration: i32, focus: i32) -> Option<(i32, i32)> {
    if times.is_empty() || times.len() >= MAX_TILES {
        return None;
    }
    let spacing = ((duration - 1) / MAX_TILES as i32 + 1).max(2);
    let mut left = 0;
    let mut best = None;
    let mut score = (0, std::cmp::Reverse(u32::MAX));
    for right in times.iter().copied().chain(std::iter::once(duration)) {
        let gap = right - left;
        let mid = left + gap / 2;
        let rank = (gap, std::cmp::Reverse(mid.abs_diff(focus)));
        if gap > spacing && rank > score {
            score = rank;
            // On shorter clips, several adjacent seconds fit in one read.
            // Share the budget across the gaps instead of decoding an entire GOP.
            best = Some(if gap <= 16 && spacing <= 3 {
                (left + 1, mid.min(left + 3))
            } else {
                (mid, mid)
            });
        }
        left = right;
    }
    best
}

impl Source {
    fn key(&self, duration: i32, slot: &str, stamp: i32) -> RequestKey {
        RequestKey {
            image: format!("{}-{duration}-{slot}-{stamp}", self.key.image),
            ..self.key.clone()
        }
    }

    // Called on the interactive decoder thread, only for completed requests.
    pub fn remember(&self, duration: i32, second: i32, pixels: &Pixels) {
        if (0..duration).contains(&second) {
            let _ = self.cache.save(&self.key(duration, "hit", second), pixels);
        }
    }

    pub fn start(
        &self,
        urls: Vec<Url>,
        duration: i32,
        persist: bool,
        network_ready: bool,
    ) -> Strip {
        let (send, frames) = mpsc::sync_channel(16);
        let strip = Strip {
            frames,
            stop: Arc::new(AtomicBool::new(false)),
            focus: Arc::new(AtomicI32::new(if network_ready {
                NO_HOVER
            } else {
                PAUSED
            })),
        };
        let stop = strip.stop.clone();
        let focus = strip.focus.clone();
        let source = self.clone();
        thread::spawn(move || {
            let generation = source.cache.generation.clone();
            let epoch = source.key.generation;
            let cancelled =
                move || stop.load(Ordering::Acquire) || generation.load(Ordering::Acquire) != epoch;
            let _ = source.build(urls, duration, persist, send, focus, cancelled);
        });
        strip
    }

    // Load in the same wide-to-narrow order as the network pass. Keep the
    // recently requested seconds separate so they cannot crowd out the strip.
    fn restore(
        &self,
        duration: i32,
        targets: &[i32],
        send: &mpsc::SyncSender<Frame>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(HashSet<i32>, BTreeSet<i32>)> {
        let prefix = format!("{}-{duration}-", self.key.image);
        let root = self.cache.path(&self.key);
        let directory = root.parent().context("Missing preview path")?;
        let mut slots = HashMap::new();
        let mut hits = Vec::new();
        let mut details = Vec::new();
        if let Ok(files) = fs::read_dir(directory) {
            for file in files.flatten() {
                ensure!(!cancelled(), "Preview cancelled");
                let name = file.file_name();
                let Some((slot, stamp)) = name
                    .to_str()
                    .and_then(|s| s.strip_prefix(&prefix))
                    .and_then(|s| s.strip_suffix(".jpg"))
                    .and_then(|s| s.split_once('-'))
                else {
                    continue;
                };
                let Ok(stamp) = stamp.parse::<i32>() else {
                    continue;
                };
                if !(0..duration).contains(&stamp) {
                    continue;
                }
                if slot == "hit" {
                    if let Ok(modified) = file.metadata().and_then(|m| m.modified()) {
                        hits.push((modified, stamp, file.path()));
                    }
                } else if slot == "detail" {
                    details.push((stamp, file.path()));
                } else if let Ok(slot) = slot.parse::<i32>() {
                    slots.insert(slot, (stamp, file.path()));
                }
            }
        }

        let mut filled = HashSet::new();
        let mut stamps = BTreeSet::new();
        hits.sort_unstable_by_key(|h| std::cmp::Reverse(h.0));
        for (_, second, path) in hits.into_iter().take(SAVED_HOVERS) {
            ensure!(!cancelled(), "Preview cancelled");
            if let Some(pixels) = load_sized_cache(&path, false, (256, 144)) {
                send.send(Frame::Hover(second, pixels))
                    .map_err(|_| anyhow::anyhow!("Closed"))?;
            }
        }
        for slot in targets {
            ensure!(!cancelled(), "Preview cancelled");
            let Some((stamp, path)) = slots.get(slot) else {
                continue;
            };
            if stamps.contains(stamp) && cache_fresh(path, false) {
                filled.insert(*slot);
            } else if let Some(frame) = load_sized_cache(path, false, TILE) {
                filled.insert(*slot);
                stamps.insert(*stamp);
                send.send(Frame::Overview(*stamp, frame))
                    .map_err(|_| anyhow::anyhow!("Closed"))?;
            }
        }
        for (stamp, path) in details {
            ensure!(!cancelled(), "Preview cancelled");
            if stamps.len() < MAX_TILES
                && !stamps.contains(&stamp)
                && let Some(frame) = load_sized_cache(&path, false, TILE)
            {
                stamps.insert(stamp);
                send.send(Frame::Overview(stamp, frame))
                    .map_err(|_| anyhow::anyhow!("Closed"))?;
            }
        }
        Ok((filled, stamps))
    }

    fn build(
        &self,
        urls: Vec<Url>,
        duration: i32,
        persist: bool,
        send: mpsc::SyncSender<Frame>,
        focus: Arc<AtomicI32>,
        cancelled: impl Fn() -> bool + Clone + Send + Sync + 'static,
    ) -> Result<()> {
        let deadline = Instant::now() + TIME_LIMIT;
        let wait = || -> Result<()> {
            while focus.load(Ordering::Acquire) == PAUSED
                && !cancelled()
                && Instant::now() < deadline
            {
                thread::sleep(Duration::from_millis(100));
            }
            ensure!(!cancelled() && Instant::now() < deadline, "Preview stopped");
            Ok(())
        };
        let targets = positions(duration);
        let (filled, mut stamps) = if persist {
            self.restore(duration, &targets, &send, &cancelled)?
        } else {
            Default::default()
        };
        let spacing = (duration / (targets.len().max(1) as i32 * 2)).max(1) as u32;
        let covered = |times: &BTreeSet<i32>, second: i32| {
            times
                .range(
                    second.saturating_sub_unsigned(spacing - 1)
                        ..=second.saturating_add_unsigned(spacing - 1),
                )
                .next()
                .is_some()
        };
        let pending: VecDeque<_> = targets
            .into_iter()
            .filter(|t| !filled.contains(t) && !covered(&stamps, *t))
            .collect();
        if stamps.len() >= MAX_TILES
            || (pending.is_empty() && next_detail(&stamps, duration, NO_HOVER).is_none())
        {
            return Ok(());
        }
        // HLS and sequential streams may play fine but lack byte-range seeks.
        // Try the next rendition only if this source yielded no new pictures.
        let remaining = Arc::new(AtomicU64::new(MAX_BYTES));
        for url in urls.into_iter().filter(|url| url.scheme() == "https") {
            wait()?;
            let Ok(mut ranges) = Ranges::with_budget(
                self.client.clone(),
                url,
                deadline,
                32 * 1024,
                remaining.clone(),
            ) else {
                continue;
            };
            let before = stamps.len();
            let mut pending = pending.clone();
            // Revisiting an earlier GOP should reuse its bytes. The shared
            // 16 MiB transfer budget also caps the compressed data in memory.
            ranges.max_blocks = MAX_TILES;
            let result = with_video(ranges, TILE, cancelled.clone(), |length, capture, scan| {
                ensure!(
                    length.seconds().abs_diff(duration as u64) <= 2,
                    "Preview duration mismatch"
                );
                let mut completed = filled.len();
                while stamps.len() < MAX_TILES {
                    wait()?;
                    let Some(slot) =
                        next_slot(&mut pending, focus.load(Ordering::Acquire), completed)
                    else {
                        break;
                    };
                    if covered(&stamps, slot) {
                        continue;
                    }
                    completed += 1;
                    let flags = if duration < 30 {
                        gst::SeekFlags::ACCURATE
                    } else {
                        gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_NEAREST
                    };
                    let (at, pixels) = capture(gst::ClockTime::from_seconds(slot as u64), flags)?;
                    if cancelled() {
                        break;
                    }
                    let stamp = at.seconds() as i32;
                    if !(0..duration).contains(&stamp) {
                        continue;
                    }
                    if persist {
                        let key = self.key(duration, &slot.to_string(), stamp);
                        let _ = self.cache.save(&key, &pixels);
                    }
                    if stamps.insert(stamp) {
                        send.send(Frame::Overview(stamp, pixels))
                            .map_err(|_| anyhow::anyhow!("Closed"))?;
                    }
                }
                // Spend only the remaining byte/time budget on finer detail.
                while let Some((first, last)) =
                    next_detail(&stamps, duration, focus.load(Ordering::Acquire))
                {
                    wait()?;
                    let old_len = stamps.len();
                    scan(first, last, &mut |stamp, pixels| {
                        wait()?;
                        if (0..duration).contains(&stamp)
                            && stamps.len() < MAX_TILES
                            && stamps.insert(stamp)
                        {
                            if persist {
                                let _ = self
                                    .cache
                                    .save(&self.key(duration, "detail", stamp), &pixels);
                            }
                            send.send(Frame::Overview(stamp, pixels))
                                .map_err(|_| anyhow::anyhow!("Closed"))?;
                        }
                        Ok(())
                    })?;
                    if stamps.len() == old_len {
                        break;
                    }
                }
                Ok(())
            });
            if result.is_ok() || stamps.len() > before {
                return result;
            }
        }
        bail!("No seekable preview source")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_pass_covers_separated_positions_and_work_is_bounded() {
        let targets = positions(3600);
        assert_eq!(targets.len(), MAX_TILES);
        assert_eq!(&targets[..7], &[1800, 900, 2700, 450, 1350, 2250, 3150]);
        assert_eq!(targets.iter().collect::<HashSet<_>>().len(), targets.len());
        assert_eq!(positions(1), vec![0]);
        assert!(positions(0).is_empty());
    }

    #[test]
    fn pointer_priority_preserves_initial_coverage_and_alternates_with_global_work() {
        let mut slots = VecDeque::from([400, 100, 300, 200, 500]);
        assert_eq!(next_slot(&mut slots, 205, 29), Some(400));
        assert_eq!(next_slot(&mut slots, 205, 31), Some(200));
        assert_eq!(next_slot(&mut slots, 495, 32), Some(100));
        assert_eq!(next_slot(&mut slots, 495, 33), Some(500));
        assert_eq!(next_slot(&mut slots, NO_HOVER, 35), Some(300));
        assert_eq!(next_slot(&mut slots, 20, 37), None);
    }

    #[test]
    fn sparse_keyframes_get_detail_near_the_pointer_without_exceeding_the_limit() {
        let mut times = (0..180).step_by(12).collect::<BTreeSet<_>>();
        assert_eq!(next_detail(&times, 180, 90), Some((85, 87)));
        times.extend(85..=87);
        assert_ne!(next_detail(&times, 180, 90), Some((85, 87)));
        while let Some((start, end)) = next_detail(&times, 180, NO_HOVER) {
            let before = times.len();
            times.extend(start..=end);
            assert!(times.len() > before);
        }
        assert!((0..180).all(|second| times.contains(&second) || times.contains(&(second - 1))));
        let full = (0..MAX_TILES as i32).collect();
        assert_eq!(next_detail(&full, 7200, 3600), None);
        assert_eq!(next_detail(&BTreeSet::new(), 120, 60), None);
    }
}
