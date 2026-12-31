use crate::cloud::{Cloud, Entry, Kind, Page, SortBy, SortOrder};
use crate::media::{Pipeline, Pixels, sample_pixels};
use anyhow::{Context, Result, bail, ensure};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::{AppSink, AppSrc, AppSrcCallbacks, AppStreamType};
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbImage};
use reqwest::blocking::Client;
use reqwest::{StatusCode, Url, header};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Condvar, Mutex, Weak,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

pub mod strip;

const WIDTH: u32 = 384;
const HEIGHT: u32 = 216;
const BLOCK: u64 = 128 * 1024;
const MAX_BLOCK: u64 = 512 * 1024;
const MIN_PLAYBACK_BLOCK: u64 = 32 * 1024;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const FRAME_TIMEOUT: Duration = Duration::from_secs(16);
const MAX_CACHE: u64 = 256 * 1024 * 1024;

#[derive(Clone)]
pub struct Job {
    pub account: String,
    pub entry: Entry,
    pub generation: u64,
}

impl Job {
    pub fn key(&self) -> String {
        let version = if self.entry.kind == Kind::Folder {
            "largest-video-v2"
        } else {
            "midpoint-v1"
        };
        hex_hash(&[version, &self.entry.id, &self.entry.revision])
    }
}

pub struct JobResult {
    pub key: String,
    pub item_id: String,
    pub generation: u64,
    pub pixels: Option<Pixels>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct RequestKey {
    account: String,
    generation: u64,
    image: String,
}

struct Request {
    key: RequestKey,
    job: Job,
    cancelled: Arc<AtomicBool>,
}

impl Request {
    fn cancelled(&self, generation: &AtomicU64) -> bool {
        self.cancelled.load(Ordering::Acquire)
            || generation.load(Ordering::Acquire) != self.job.generation
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Cache,
    Reading,
    Remote,
    Generating,
    Done,
}

struct Requested {
    request: Arc<Request>,
    stage: Stage,
}

#[derive(Default)]
struct Queue {
    requested: HashMap<RequestKey, Requested>,
    cache: VecDeque<RequestKey>,
    remote: VecDeque<RequestKey>,
    closed: bool,
}

impl Queue {
    fn take(&mut self, remote: bool) -> Option<Arc<Request>> {
        let pending = if remote {
            &mut self.remote
        } else {
            &mut self.cache
        };
        while let Some(key) = pending.pop_front() {
            if let Some(item) = self.requested.get_mut(&key) {
                let expected = if remote { Stage::Remote } else { Stage::Cache };
                if item.stage == expected {
                    item.stage = if remote {
                        Stage::Generating
                    } else {
                        Stage::Reading
                    };
                    return Some(item.request.clone());
                }
            }
        }
        None
    }

    fn current(&mut self, request: &Arc<Request>) -> Option<&mut Requested> {
        self.requested
            .get_mut(&request.key)
            .filter(|item| Arc::ptr_eq(&item.request, request))
    }

    fn cancel(&mut self) {
        for item in self.requested.values() {
            item.request.cancelled.store(true, Ordering::Release);
        }
        self.requested.clear();
        self.cache.clear();
        self.remote.clear();
    }
}

pub struct Thumbnails {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    generation: Arc<AtomicU64>,
    pub results: mpsc::Receiver<JobResult>,
    cache: Arc<DiskCache>,
    frames: Arc<Frames>,
}

impl Thumbnails {
    pub fn replace_cloud(&mut self, cloud: Cloud, http: Client) {
        *self = Self::start(cloud, self.cache.root.clone(), http);
    }

    pub fn start(cloud: Cloud, cache: PathBuf, http: Client) -> Self {
        Self::with_generator(cache, move |cache, frames, request| {
            thumbnail(&cloud, &http, cache, frames, request).ok()
        })
    }

    fn with_generator(
        cache: PathBuf,
        generate: impl Fn(&DiskCache, &Frames, &Arc<Request>) -> Option<Pixels> + Send + Sync + 'static,
    ) -> Self {
        let generate = Arc::new(generate);
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let cache = Arc::new(DiskCache {
            root: cache,
            generation: generation.clone(),
            accounts: Mutex::new(HashMap::new()),
        });
        let frames = Arc::new(Frames::default());
        let (output, results) = mpsc::channel();
        // A slow range read needn't occupy a CLI slot. Frames limits each
        // stage independently. Keep one worker exclusively for disk hits.
        for worker in 0..=2 * STAGE_LIMIT {
            let remote = worker != 0;
            let queue = queue.clone();
            let generation = generation.clone();
            let generate = generate.clone();
            let output = output.clone();
            let cache = cache.clone();
            let frames = frames.clone();
            thread::spawn(move || {
                let (lock, signal) = &*queue;
                loop {
                    let request = {
                        let mut queue = lock.lock().unwrap();
                        loop {
                            if queue.closed {
                                return;
                            }
                            if let Some(request) = queue.take(remote) {
                                break request;
                            }
                            queue = signal.wait(queue).unwrap();
                        }
                    };
                    if request.cancelled(&generation) {
                        continue;
                    }
                    let pixels = if remote {
                        let pixels = generate(&cache, &frames, &request);
                        if let Some(pixels) = &pixels
                            && request.job.entry.kind == Kind::Folder
                            && !request.cancelled(&generation)
                        {
                            let _ = cache.save(&request.key, pixels);
                        }
                        pixels
                    } else {
                        load_cache(
                            &cache.path(&request.key),
                            request.job.entry.kind == Kind::Folder,
                        )
                    };
                    let mut queue = lock.lock().unwrap();
                    if request.cancelled(&generation) || queue.closed {
                        continue;
                    }
                    let Some(item) = queue.current(&request) else {
                        continue;
                    };
                    if !remote && pixels.is_none() {
                        item.stage = Stage::Remote;
                        queue.remote.push_back(request.key.clone());
                        signal.notify_all();
                    } else {
                        item.stage = Stage::Done;
                        let _ = output.send(JobResult {
                            key: request.key.image.clone(),
                            item_id: request.job.entry.id.clone(),
                            generation: request.job.generation,
                            pixels,
                        });
                    }
                }
            });
        }
        Self {
            queue,
            generation,
            results,
            cache,
            frames,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn visible(&self, jobs: Vec<Job>) {
        let (lock, signal) = &*self.queue;
        let mut queue = lock.lock().unwrap();
        let mut desired = HashSet::new();
        let mut ordered = Vec::new();
        for job in preview_order(jobs) {
            if job.generation != self.generation() || ordered.len() >= 36 {
                continue;
            }
            let key = RequestKey {
                account: job.account.clone(),
                generation: job.generation,
                image: job.key(),
            };
            if desired.insert(key.clone()) {
                ordered.push(key.clone());
                queue
                    .requested
                    .entry(key.clone())
                    .or_insert_with(|| Requested {
                        request: Arc::new(Request {
                            key,
                            job,
                            cancelled: Arc::new(AtomicBool::new(false)),
                        }),
                        stage: Stage::Cache,
                    });
            }
        }
        queue.requested.retain(|key, item| {
            let retain = desired.contains(key);
            if !retain {
                item.request.cancelled.store(true, Ordering::Release);
            }
            retain
        });
        queue.cache.clear();
        queue.remote.clear();
        for key in ordered {
            match queue.requested[&key].stage {
                Stage::Cache => queue.cache.push_back(key),
                Stage::Remote => queue.remote.push_back(key),
                _ => {}
            }
        }
        signal.notify_all();
    }

    pub fn reset(&self, account: Option<&str>) {
        {
            let (lock, _) = &*self.queue;
            let mut queue = lock.lock().unwrap();
            self.generation.fetch_add(1, Ordering::AcqRel);
            queue.cancel();
        }
        self.frames.clear();
        if let Some(id) = account {
            self.cache.clear(id);
        }
    }
}

// Start both kinds of visible work in the first wave, keeping the selected
// item first. Otherwise folder-first sorting can starve files, or vice versa.
fn preview_order(jobs: Vec<Job>) -> impl Iterator<Item = Job> {
    let mut folders_first = jobs
        .first()
        .is_some_and(|job| job.entry.kind == Kind::Folder);
    let (mut folders, mut files) = jobs
        .into_iter()
        .partition::<VecDeque<_>, _>(|job| job.entry.kind == Kind::Folder);
    std::iter::from_fn(move || {
        let job = if folders_first {
            folders.pop_front().or_else(|| files.pop_front())
        } else {
            files.pop_front().or_else(|| folders.pop_front())
        };
        folders_first = !folders_first;
        job
    })
}

impl Drop for Thumbnails {
    fn drop(&mut self) {
        let (lock, signal) = &*self.queue;
        let mut queue = lock.lock().unwrap();
        self.generation.fetch_add(1, Ordering::AcqRel);
        queue.cancel();
        queue.closed = true;
        signal.notify_all();
    }
}

fn hex_hash(parts: &[&str]) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update(part.len().to_le_bytes());
        digest.update(part.as_bytes());
    }
    format!("{:x}", digest.finalize())
}

fn load_cache(path: &Path, folder: bool) -> Option<Pixels> {
    load_sized_cache(path, folder, (WIDTH, HEIGHT))
}

fn load_sized_cache(path: &Path, folder: bool, (width, height): (u32, u32)) -> Option<Pixels> {
    if !cache_fresh(path, folder) {
        return None;
    }
    decode_image(&fs::read(path).ok()?, width, height).ok()
}

#[derive(Default)]
struct CacheIndex {
    bytes: u64,
    files: HashMap<PathBuf, (SystemTime, u64)>,
    oldest: VecDeque<(SystemTime, PathBuf)>,
}

impl CacheIndex {
    fn scan(folder: &Path) -> Result<Self> {
        let mut files: Vec<_> = fs::read_dir(folder)?
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension()?.to_str()? != "jpg" {
                    return None;
                }
                let meta = entry.metadata().ok()?;
                Some((meta.modified().ok()?, meta.len(), path))
            })
            .collect();
        files.sort_by_key(|(modified, _, _)| *modified);
        let mut index = Self::default();
        for (modified, bytes, path) in files {
            index.insert(path, modified, bytes);
        }
        Ok(index)
    }

    fn insert(&mut self, path: PathBuf, modified: SystemTime, bytes: u64) {
        if let Some((_, previous)) = self.files.insert(path.clone(), (modified, bytes)) {
            self.bytes -= previous;
            self.oldest.retain(|(_, old)| *old != path);
        }
        self.bytes += bytes;
        self.oldest.push_back((modified, path));
    }

    fn evict(&mut self) {
        while self.bytes > MAX_CACHE {
            let Some((_, path)) = self.oldest.pop_front() else {
                break;
            };
            if fs::remove_file(&path).is_ok()
                && let Some((_, bytes)) = self.files.remove(&path)
            {
                self.bytes -= bytes;
            }
        }
    }
}

struct DiskCache {
    root: PathBuf,
    generation: Arc<AtomicU64>,
    // This lock serializes publication with logout, independently of the queue.
    accounts: Mutex<HashMap<String, CacheIndex>>,
}

impl DiskCache {
    fn path(&self, key: &RequestKey) -> PathBuf {
        self.root
            .join(hex_hash(&[&key.account]))
            .join(format!("{}.jpg", key.image))
    }

    fn save(&self, key: &RequestKey, pixels: &Pixels) -> Result<()> {
        let image = RgbImage::from_raw(pixels.width, pixels.height, pixels.rgb.clone())
            .context("Invalid thumbnail dimensions")?;
        let mut encoded = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(image).write_to(&mut encoded, ImageFormat::Jpeg)?;
        let mut accounts = self.accounts.lock().unwrap();
        ensure!(
            self.generation.load(Ordering::Acquire) == key.generation,
            "Preview cancelled"
        );
        let path = self.path(key);
        let directory = path.parent().context("Missing thumbnail directory")?;
        crate::platform::directory()
            .recursive(true)
            .create(directory)?;
        let index = match accounts.entry(key.account.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(CacheIndex::scan(directory)?)
            }
        };
        let temp = path.with_extension(format!("{}.part", std::process::id()));
        let result = (|| -> Result<()> {
            let mut file = crate::platform::private_output().open(&temp)?;
            file.write_all(encoded.get_ref())?;
            drop(file);
            fs::rename(&temp, &path)?;
            index.insert(path, SystemTime::now(), encoded.get_ref().len() as u64);
            index.evict();
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    fn clear(&self, account: &str) {
        let mut accounts = self.accounts.lock().unwrap();
        accounts.remove(account);
        let _ = fs::remove_dir_all(self.root.join(hex_hash(&[account])));
    }
}

fn cache_fresh(path: &Path, folder: bool) -> bool {
    let age = path
        .metadata()
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok());
    let lifetime = if folder { 12 * 3600 } else { 7 * 24 * 3600 };
    age.is_some_and(|age| age.as_secs() < lifetime)
}

#[derive(Default)]
struct FrameState {
    interested: Vec<Weak<AtomicBool>>,
    complete: bool,
    aborted: bool,
    pixels: Option<Pixels>,
}

#[derive(Default)]
struct Frame {
    state: Mutex<FrameState>,
    ready: Condvar,
}

impl Frame {
    fn needed(&self) -> bool {
        self.state.lock().unwrap().interested.iter().any(|request| {
            request
                .upgrade()
                .is_some_and(|cancelled| !cancelled.load(Ordering::Acquire))
        })
    }

    fn finish(&self, pixels: Option<Pixels>, aborted: bool) {
        let mut state = self.state.lock().unwrap();
        state.pixels = pixels;
        state.aborted = aborted;
        state.complete = true;
        self.ready.notify_all();
    }

    fn wait(&self, cancelled: impl Fn() -> bool) -> Result<Option<Pixels>> {
        let mut state = self.state.lock().unwrap();
        while !state.complete && !cancelled() {
            state = self
                .ready
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap()
                .0;
        }
        ensure!(!cancelled(), "Preview cancelled");
        if state.aborted {
            Ok(None)
        } else {
            state
                .pixels
                .clone()
                .map(Some)
                .context("No preview available")
        }
    }
}

const STAGE_LIMIT: usize = 4;

#[derive(Default)]
struct Slots {
    busy: Mutex<usize>,
    ready: Condvar,
}

impl Slots {
    fn run<T>(&self, cancelled: &impl Fn() -> bool, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut busy = self
            .ready
            .wait_while(self.busy.lock().unwrap(), |n| *n >= STAGE_LIMIT)
            .unwrap();
        *busy += 1;
        drop(busy);
        let result = if cancelled() {
            Err(anyhow::anyhow!("Preview cancelled"))
        } else {
            work()
        };
        *self.busy.lock().unwrap() -= 1;
        self.ready.notify_one();
        result
    }
}

#[derive(Default)]
struct Frames {
    entries: Mutex<VecDeque<(RequestKey, Arc<Frame>)>>,
    metadata: Slots,
    decoding: Slots,
}

impl Frames {
    fn acquire(&self, key: RequestKey, interested: &Arc<AtomicBool>) -> (Arc<Frame>, bool) {
        let mut entries = self.entries.lock().unwrap();
        let existing = entries.iter().position(|(entry, _)| *entry == key);
        let (frame, owner) = if let Some(index) = existing {
            let (_, frame) = entries.remove(index).unwrap();
            (frame, false)
        } else {
            (Arc::new(Frame::default()), true)
        };
        {
            let mut state = frame.state.lock().unwrap();
            state.interested.retain(|request| {
                request
                    .upgrade()
                    .is_some_and(|flag| !flag.load(Ordering::Acquire))
            });
            state.interested.push(Arc::downgrade(interested));
        }
        entries.push_back((key, frame.clone()));
        while entries.len() > 64 {
            let Some(index) = entries
                .iter()
                .position(|(_, frame)| frame.state.lock().unwrap().complete)
            else {
                break;
            };
            entries.remove(index);
        }
        (frame, owner)
    }

    fn forget_failure(&self, key: &RequestKey, frame: &Arc<Frame>) {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|(entry, current)| entry != key || !Arc::ptr_eq(current, frame));
    }

    fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }
}

pub fn https_client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .referer(false)
        .redirect(reqwest::redirect::Policy::limited(4))
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(7))
        .build()?)
}

fn thumbnail(
    cloud: &Cloud,
    client: &Client,
    cache: &DiskCache,
    frames: &Frames,
    request: &Arc<Request>,
) -> Result<Pixels> {
    let cancelled_request = || request.cancelled(&cache.generation);
    if request.job.entry.kind != Kind::Folder {
        return media_thumbnail(cloud, client, cache, frames, request, &request.job.entry);
    }
    let candidates = cover_candidates(&request.job.entry, |id, cursor| {
        frames.metadata.run(&cancelled_request, || {
            cloud.metadata_page(id, cursor, &cancelled_request)
        })
    })?;
    for entry in candidates {
        ensure!(!cancelled_request(), "Preview cancelled");
        if let Ok(pixels) = media_thumbnail(cloud, client, cache, frames, request, &entry) {
            return Ok(pixels);
        }
    }
    bail!("No usable folder cover")
}

fn media_thumbnail(
    cloud: &Cloud,
    client: &Client,
    cache: &DiskCache,
    frames: &Frames,
    request: &Arc<Request>,
    candidate: &Entry,
) -> Result<Pixels> {
    let cancelled_request = || request.cancelled(&cache.generation);
    let key = RequestKey {
        account: request.job.account.clone(),
        generation: request.job.generation,
        image: hex_hash(&["midpoint-v1", &candidate.id, &candidate.revision]),
    };
    loop {
        ensure!(!cancelled_request(), "Preview cancelled");
        let (frame, owner) = frames.acquire(key.clone(), &request.cancelled);
        if owner {
            let active_generation = cache.generation.clone();
            let job_generation = request.job.generation;
            let active_frame = frame.clone();
            let interrupted = Arc::new(AtomicBool::new(false));
            let cancellation = interrupted.clone();
            let cancelled = move || {
                let stopped = active_generation.load(Ordering::Acquire) != job_generation
                    || !active_frame.needed();
                if stopped {
                    cancellation.store(true, Ordering::Release);
                }
                stopped
            };
            let pixels = (|| -> Result<Pixels> {
                ensure!(!cancelled(), "Preview cancelled");
                if let Some(pixels) = load_cache(&cache.path(&key), false) {
                    return Ok(pixels);
                }
                let sources = frames.metadata.run(&cancelled, || {
                    cloud.preview_sources(&candidate.id, &cancelled)
                })?;
                let original = sources.original.context("No original preview source")?;
                let pixels = frames.decoding.run(&cancelled, || match candidate.kind {
                    Kind::Video => midpoint(client.clone(), original, cancelled.clone()),
                    Kind::Image => remote_image(client, original, WIDTH, HEIGHT),
                    _ => bail!("No previewable media"),
                })?;
                ensure!(!cancelled(), "Preview cancelled");
                let _ = cache.save(&key, &pixels);
                Ok(pixels)
            })()
            .ok();
            let failed = pixels.is_none();
            frame.finish(pixels, failed && interrupted.load(Ordering::Acquire));
            if failed {
                frames.forget_failure(&key, &frame);
            }
        }
        if let Some(pixels) = frame.wait(cancelled_request)? {
            return Ok(pixels);
        }
        // A newly visible original can outlive a cancelled folder-cover owner.
        frames.forget_failure(&key, &frame);
    }
}

// Scan all pages, but retain only the best candidates. Prefer a direct
// video. If there is none, check at most two descendant directories.
fn cover_candidates(
    root: &Entry,
    mut page: impl FnMut(&str, &str) -> Result<Page>,
) -> Result<Vec<Entry>> {
    let order = SortOrder {
        by: SortBy::Size,
        descending: true,
    };
    let mut pending = VecDeque::from([(root.id.clone(), 0)]);
    let mut seen = HashSet::new();
    let mut videos = Vec::new();
    let mut image = None;
    while let Some((id, depth)) = pending.pop_front() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let mut cursor = String::new();
        let mut cursors = HashSet::new();
        loop {
            let batch = page(&id, &cursor)?;
            for entry in batch.entries {
                match entry.kind {
                    Kind::Video => videos.push(entry),
                    Kind::Image if image.is_none() => image = Some(entry),
                    Kind::Folder if depth < 2 && pending.len() < 2 => {
                        pending.push_back((entry.id, depth + 1));
                    }
                    _ => {}
                }
            }
            videos.sort_by(|a, b| order.compare(a, b));
            videos.dedup_by(|a, b| a.id == b.id);
            videos.truncate(3);
            cursor = batch.next;
            if cursor.is_empty() || !cursors.insert(cursor.clone()) {
                break;
            }
        }
        if (depth == 0 && !videos.is_empty()) || seen.len() >= 3 {
            break;
        }
    }
    videos.extend(image);
    Ok(videos)
}

pub fn remote_image(client: &Client, url: Url, width: u32, height: u32) -> Result<Pixels> {
    let response = client
        .get(url)
        .send()
        .map_err(|_| anyhow::anyhow!("Could not fetch image"))?
        .error_for_status()
        .map_err(|_| anyhow::anyhow!("Image unavailable"))?;
    ensure!(
        response.content_length().unwrap_or(0) <= MAX_BYTES,
        "Image is too large for preview"
    );
    let mut bytes = Vec::new();
    response.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Image is too large for preview"
    );
    decode_image(&bytes, width, height)
}

fn decode_image(bytes: &[u8], width: u32, height: u32) -> Result<Pixels> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(80 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?.thumbnail(width, height).into_rgb8();
    Ok(Pixels {
        width: image.width(),
        height: image.height(),
        rgb: image.into_raw(),
    })
}

struct Ranges {
    client: Client,
    url: Url,
    deadline: Instant,
    size: u64,
    remaining: Option<Arc<AtomicU64>>,
    read_ahead: u64,
    playback_limit: Option<u64>,
    max_blocks: usize,
    blocks: VecDeque<(u64, Vec<u8>)>,
}

impl Ranges {
    fn open(client: Client, url: Url, deadline: Instant, read_ahead: u64) -> Result<Self> {
        Self::with_budget(
            client,
            url,
            deadline,
            read_ahead,
            Arc::new(AtomicU64::new(MAX_BYTES)),
        )
    }

    fn with_budget(
        client: Client,
        url: Url,
        deadline: Instant,
        read_ahead: u64,
        remaining: Arc<AtomicU64>,
    ) -> Result<Self> {
        Self::start(client, url, deadline, read_ahead, Some(remaining))?
            .context("Source does not support ranges")
    }

    // None means the server declined the initial range probe. Failures
    // such as expired links, 5xx and malformed partial responses stay errors.
    fn start(
        client: Client,
        url: Url,
        deadline: Instant,
        read_ahead: u64,
        remaining: Option<Arc<AtomicU64>>,
    ) -> Result<Option<Self>> {
        let playback_limit = remaining.is_none().then_some(MAX_BLOCK);
        let mut ranges = Self {
            client,
            url,
            deadline,
            size: 0,
            remaining,
            read_ahead,
            playback_limit,
            max_blocks: 5,
            blocks: VecDeque::new(),
        };
        let initial = if playback_limit.is_some() {
            MIN_PLAYBACK_BLOCK
        } else {
            BLOCK
        };
        if !ranges.fetch(0, initial)? {
            return Ok(None);
        }
        let content = &ranges.blocks[0].1;
        let first = content
            .iter()
            .position(|byte| !byte.is_ascii_whitespace())
            .unwrap_or(0);
        ensure!(
            !content[first..].starts_with(b"#EXTM3U") && !content[first..].starts_with(b"<"),
            "Preview requires a seekable original"
        );
        Ok(Some(ranges))
    }

    fn fetch(&mut self, start: u64, requested: u64) -> Result<bool> {
        let remaining = self
            .remaining
            .as_ref()
            .map_or(u64::MAX, |b| b.load(Ordering::Relaxed));
        let length = if self.size == 0 {
            requested.min(remaining)
        } else {
            requested
                .min(self.size.saturating_sub(start))
                .min(remaining)
        };
        ensure!(length > 0, "Preview range budget exhausted");
        let mut request = self
            .client
            .get(self.url.clone())
            .header(
                header::RANGE,
                format!("bytes={start}-{}", start + length - 1),
            )
            .header(header::ACCEPT_ENCODING, "identity");
        if self.playback_limit.is_none() {
            let mut deadline = Duration::from_secs(5);
            if self.remaining.is_some() {
                deadline = deadline.min(self.deadline.saturating_duration_since(Instant::now()));
            }
            ensure!(!deadline.is_zero(), "Preview range budget exhausted");
            request = request.timeout(deadline);
        }
        // The blocking client's timeout applies to each read. A request
        // timeout would also cut off a response that is still making progress.
        let began = Instant::now();
        let response = request
            .send()
            .map_err(|_| anyhow::anyhow!("Preview range could not be read"))?;
        if self.size == 0
            && matches!(
                response.status(),
                StatusCode::OK | StatusCode::RANGE_NOT_SATISFIABLE
            )
        {
            return Ok(false);
        }
        ensure!(
            response.status() == StatusCode::PARTIAL_CONTENT,
            "Source does not support ranges"
        );
        let range = response
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .context("Missing content range")?;
        let (start_actual, end_actual, size) =
            content_range(range).context("Invalid content range")?;
        let count = length.min(size.saturating_sub(start));
        ensure!(
            start == start_actual
                && count > 0
                && end_actual == start + count - 1
                && size <= i64::MAX as u64
                && (self.size == 0 || self.size == size),
            "Unexpected preview byte range"
        );
        let mut data = Vec::new();
        response.take(count + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 == count, "Truncated preview byte range");
        self.size = size;
        if let Some(budget) = &self.remaining {
            budget.fetch_sub(count, Ordering::Relaxed);
        }
        if let Some(limit) = &mut self.playback_limit
            && count >= MIN_PLAYBACK_BLOCK
        {
            *limit = playback_block_limit(count, began.elapsed());
        }
        self.blocks.push_front((start, data));
        self.blocks.truncate(self.max_blocks);
        Ok(true)
    }

    // Fetch from the actual seek offset: a small index at EOF can cost just
    // a few KiB. Only increase read-ahead when the decoder reads sequentially.
    fn next_length(&self, position: u64, needed: u64) -> u64 {
        let sequential = self
            .blocks
            .front()
            .filter(|(start, bytes)| *start + bytes.len() as u64 == position)
            .map(|(_, bytes)| bytes.len() as u64 * 2)
            .unwrap_or(self.read_ahead);
        sequential
            .max(needed)
            .min(self.playback_limit.unwrap_or(MAX_BLOCK))
            .min(self.size.saturating_sub(position))
    }

    // The TS demuxer searches backwards in small steps for a keyframe.
    // Grow the window in the direction of that search, without downloading
    // cached bytes again. A sparse probe still starts at its exact offset.
    fn missing_range(&self, position: u64, needed: u64) -> (u64, u64) {
        let (mut lower, mut upper) = (0, self.size);
        for (start, bytes) in &self.blocks {
            if *start > position {
                upper = upper.min(*start);
            } else {
                lower = lower.max(*start + bytes.len() as u64);
            }
        }
        let gap = upper - position;
        if let Some((start, bytes)) = self.blocks.front()
            && *start == upper
            && gap <= self.read_ahead.max(needed)
        {
            let budget = self
                .remaining
                .as_ref()
                .map_or(u64::MAX, |b| b.load(Ordering::Relaxed));
            let length = (2 * bytes.len() as u64)
                .max(gap)
                .min(self.playback_limit.unwrap_or(MAX_BLOCK))
                .min(upper - lower)
                .min(budget);
            if length >= gap {
                return (upper - length, length);
            }
        }
        (position, self.next_length(position, needed).min(gap))
    }

    fn read(&mut self, mut position: u64, length: u32) -> Result<Vec<u8>> {
        let stop = position.saturating_add(u64::from(length)).min(self.size);
        ensure!(
            stop.saturating_sub(position) <= MAX_BYTES,
            "Preview request is too large"
        );
        let mut result = Vec::new();
        while position < stop {
            let index = match self.blocks.iter().position(|(start, bytes)| {
                *start <= position && position - start < bytes.len() as u64
            }) {
                Some(index) => index,
                None => {
                    let (start, len) = self.missing_range(position, stop - position);
                    ensure!(self.fetch(start, len)?, "Source stopped supporting ranges");
                    0
                }
            };
            let block = self.blocks.remove(index).unwrap();
            let start = block.0;
            let offset = (position - start) as usize;
            ensure!(offset < block.1.len(), "Incomplete range at seek position");
            let end = block.1.len().min((stop - start) as usize);
            result.extend_from_slice(&block.1[offset..end]);
            position = start + end as u64;
            self.blocks.push_front(block);
        }
        Ok(result)
    }
}

// Aim for one second of read-ahead. Tiny index probes do not reflect
// throughput, and fast connections retain the existing 512 KiB ceiling.
fn playback_block_limit(bytes: u64, elapsed: Duration) -> u64 {
    ((bytes as f64 / elapsed.as_secs_f64()) as u64).clamp(MIN_PLAYBACK_BLOCK, MAX_BLOCK)
}

fn content_range(header: &str) -> Option<(u64, u64, u64)> {
    let (bytes, size) = header.strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = bytes.split_once('-')?;
    Some((start.parse().ok()?, end.parse().ok()?, size.parse().ok()?))
}

pub fn midpoint(
    client: Client,
    url: Url,
    cancelled: impl Fn() -> bool + Send + Sync + Clone + 'static,
) -> Result<Pixels> {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let stop = cancelled.clone();
    with_video(
        Ranges::open(client, url, deadline, BLOCK)?,
        (WIDTH, HEIGHT),
        cancelled,
        |duration, seek, _| {
            let capture = |flags| -> Result<Pixels> {
                let (timestamp, pixels) = seek(duration / 2, flags)?;
                ensure!(
                    in_middle(timestamp, duration),
                    "Decoded frame is outside the middle of the video"
                );
                Ok(pixels)
            };
            if duration >= gst::ClockTime::from_seconds(30)
                && let Ok(frame) = capture(gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_NEAREST)
            {
                return Ok(frame);
            }
            ensure!(!stop() && Instant::now() < deadline, "Preview cancelled");
            capture(gst::SeekFlags::ACCURATE)
        },
    )
}

// Some HTTP transport streams are seekable only when the demuxer can
// pull arbitrary byte offsets. Keep the same rolling buffer as the
// thumbnail reader, without writing the stream to a temporary file.
pub(crate) struct CachedInput(Arc<Mutex<(Ranges, u64)>>);
impl CachedInput {
    pub(crate) fn coverage(&self) -> Option<crate::media::buffer::Spans> {
        let guard = self.0.try_lock().ok()?;
        let ranges = &guard.0;
        Some(crate::media::buffer::normalize(
            ranges
                .blocks
                .iter()
                .map(|(p, bytes)| (*p as i64, *p as i64 + bytes.len() as i64)),
            ranges.size as i64,
        ))
    }
}
pub(crate) fn attach_range_source(
    playbin: &gst::Element,
    url: Url,
    playback: bool,
) -> Result<Option<CachedInput>> {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut ranges = if playback {
        let Some(mut ranges) = Ranges::start(https_client()?, url, deadline, BLOCK, None)? else {
            return Ok(None);
        };
        ranges.max_blocks = (crate::media::buffer::CAPACITY / MAX_BLOCK) as usize;
        ranges
    } else {
        Ranges::open(https_client()?, url, deadline, BLOCK)?
    };
    ranges.remaining = None;
    let size = ranges.size;
    let state = Arc::new(Mutex::new((ranges, 0u64)));
    let input = CachedInput(state.clone());
    playbin.set_property("uri", "appsrc://");
    playbin.connect("source-setup", false, move |values| {
        let source = values
            .get(1)?
            .get::<gst::Element>()
            .ok()?
            .downcast::<AppSrc>()
            .ok()?;
        set_range_callbacks(&source, state.clone(), size, || false);
        None
    });
    Ok(Some(input))
}

fn set_range_callbacks(
    source: &AppSrc,
    state: Arc<Mutex<(Ranges, u64)>>,
    size: u64,
    stopped: impl Fn() -> bool + Send + Sync + 'static,
) {
    source.set_stream_type(AppStreamType::RandomAccess);
    source.set_format(gst::Format::Bytes);
    source.set_size(size as i64);
    source.set_max_bytes(MAX_BLOCK);
    let seek_state = state.clone();
    source.set_callbacks(
        AppSrcCallbacks::builder()
            .seek_data(move |_, offset| {
                if offset > size {
                    return false;
                }
                seek_state.lock().unwrap().1 = offset;
                true
            })
            .need_data(move |source, length| {
                if stopped() {
                    let _ = source.end_of_stream();
                    return;
                }
                let mut state = state.lock().unwrap();
                let offset = state.1;
                match state.0.read(offset, length) {
                    Ok(data) if !data.is_empty() => {
                        state.1 = offset + data.len() as u64;
                        let mut buffer = gst::Buffer::from_mut_slice(data);
                        let buffer_mut = buffer.get_mut().unwrap();
                        buffer_mut.set_offset(offset);
                        buffer_mut.set_offset_end(state.1);
                        drop(state);
                        let _ = source.push_buffer(buffer);
                    }
                    Err(_) if state.0.remaining.is_none() => {
                        // A failed request is not the natural end of the file.
                        // In a playlist EOS would silently advance to the next video.
                        drop(state);
                        gst::element_error!(
                            source,
                            gst::ResourceError::Read,
                            ("Unable to read media data")
                        );
                        let _ = source.end_of_stream();
                    }
                    _ => {
                        let _ = source.end_of_stream();
                    }
                }
            })
            .build(),
    );
}

type Capture<'a> = dyn Fn(gst::ClockTime, gst::SeekFlags) -> Result<(gst::ClockTime, Pixels)> + 'a;

type Scan<'a> = dyn Fn(i32, i32, &mut dyn FnMut(i32, Pixels) -> Result<()>) -> Result<()> + 'a;

// Keep one demuxer, index and byte budget for all seeks in a preview job.
fn with_video<T>(
    ranges: Ranges,
    (width, height): (u32, u32),
    cancelled: impl Fn() -> bool + Send + Sync + 'static,
    render: impl FnOnce(gst::ClockTime, &Capture<'_>, &Scan<'_>) -> Result<T>,
) -> Result<T> {
    let deadline = ranges.deadline;
    let size = ranges.size;
    // Recognized containers can feed the video track directly. This skips
    // generic type probes at the middle and tail, and avoids audio read-ahead.
    let header = &ranges.blocks[0].1;
    let container = if header.get(4..8) == Some(b"ftyp") {
        "qtdemux name=demux demux.video_0 ! "
    } else if header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        "matroskademux name=demux demux.video_0 ! "
    } else {
        ""
    };
    let state = Arc::new(Mutex::new((ranges, 0u64)));
    let closed = Arc::new(AtomicBool::new(false));
    let check = {
        let closed = closed.clone();
        Arc::new(move || {
            closed.load(Ordering::Acquire) || cancelled() || Instant::now() >= deadline
        })
    };
    let pipeline = Pipeline(gst::parse::launch(&format!(
        "appsrc name=source ! {container}decodebin ! videoconvert ! videoscale add-borders=true ! video/x-raw,format=RGB,width={width},height={height},pixel-aspect-ratio=1/1 ! appsink name=frames sync=false max-buffers=1 drop=false wait-on-eos=false"
    ))?);
    let bin = pipeline
        .0
        .downcast_ref::<gst::Bin>()
        .context("Preview pipeline unavailable")?;
    // Frame threading buffers many future frames per decoder. A preview
    // needs just one, and several independent decoders run in parallel.
    bin.connect_deep_element_added(|_, _, element| {
        if element
            .factory()
            .is_some_and(|factory| factory.name().starts_with("avdec_"))
            && element.has_property_with_type("max-threads", i32::static_type())
        {
            element.set_property("max-threads", 1i32);
        }
    });
    let sink = bin
        .by_name("frames")
        .and_then(|el| el.downcast::<AppSink>().ok())
        .context("Preview sink unavailable")?;
    let source = bin
        .by_name("source")
        .and_then(|el| el.downcast::<AppSrc>().ok())
        .context("Preview input unavailable")?;
    let seeker = crate::media::seeking::Seeker::attach(&pipeline.0);
    let stopped = check.clone();
    set_range_callbacks(&source, state, size, move || stopped());
    let result = (|| {
        pipeline.0.set_state(gst::State::Paused)?;
        let bus = pipeline
            .0
            .bus()
            .context("Preview message bus unavailable")?;
        let pull = || -> Result<gst::Sample> {
            let until = Instant::now() + FRAME_TIMEOUT;
            while !check() && Instant::now() < until {
                let sample = sink.try_pull_preroll(gst::ClockTime::from_mseconds(100));
                if seeker.retry(&pipeline.0)? {
                    continue;
                }
                if let Some(sample) = sample {
                    return Ok(sample);
                }
                if bus
                    .pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos])
                    .is_some()
                {
                    bail!("Preview decoder could not read the original");
                }
            }
            bail!("Preview timed out")
        };
        drop(pull()?);
        let duration = pipeline
            .0
            .query_duration::<gst::ClockTime>()
            .filter(|time| !time.is_zero())
            .context("Video duration unavailable")?;
        let capture = |target, flags| -> Result<(gst::ClockTime, Pixels)> {
            ensure!(!check(), "Preview cancelled");
            if seeker.needs_preroll() {
                ensure!(
                    seeker.seek(&pipeline.0, 1.0, target),
                    "Cannot seek in preview"
                );
            } else {
                pipeline
                    .0
                    .seek_simple(gst::SeekFlags::FLUSH | flags, target)?;
            }
            let sample = pull()?;
            let pts = sample
                .buffer()
                .and_then(|b| b.pts())
                .context("Frame timestamp unavailable")?;
            let timestamp = sample
                .segment()
                .and_then(|s| s.downcast_ref::<gst::ClockTime>())
                .and_then(|s| s.to_stream_time(pts))
                .unwrap_or(pts);
            let pixels = sample_pixels(&sample).context("Frame could not be decoded")?;
            Ok((timestamp, pixels))
        };
        // A long GOP can cost several MiB to reach a single frame. Collect
        // intervening seconds on the same connection while decoding forward.
        let scan = |first: i32, last: i32, publish: &mut dyn FnMut(i32, Pixels) -> Result<()>| {
            let (at, frame) = capture(
                gst::ClockTime::from_seconds(first as u64),
                gst::SeekFlags::ACCURATE,
            )?;
            let mut previous = at.seconds() as i32;
            publish(previous, frame)?;
            if previous >= last {
                return Ok(());
            }
            pipeline.0.set_state(gst::State::Playing)?;
            let result = (|| -> Result<()> {
                let until = Instant::now() + FRAME_TIMEOUT;
                while !check() && Instant::now() < until {
                    if let Some(sample) = sink.try_pull_sample(gst::ClockTime::from_mseconds(50)) {
                        if let Some(second) = crate::media::sample_second(&sample)
                            && second > previous
                            && let Some(pixels) = sample_pixels(&sample)
                        {
                            publish(second, pixels)?;
                            previous = second;
                            if second >= last {
                                return Ok(());
                            }
                        }
                    } else if sink.is_eos()
                        || bus.pop_filtered(&[gst::MessageType::Error]).is_some()
                    {
                        break;
                    }
                }
                bail!("Preview scan interrupted")
            })();
            pipeline.0.set_state(gst::State::Paused)?;
            result
        };
        render(duration, &capture, &scan)
    })();
    closed.store(true, Ordering::Release);
    result
}

fn in_middle(timestamp: gst::ClockTime, duration: gst::ClockTime) -> bool {
    !duration.is_zero()
        && timestamp.nseconds().abs_diff(duration.nseconds() / 2) <= duration.nseconds() / 20
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_ID: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "pikpak-thumbnail-test-{}-{}",
                std::process::id(),
                TEST_ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn green() -> Pixels {
        Pixels {
            width: 4,
            height: 4,
            rgb: [0, 250, 0].repeat(16),
        }
    }

    fn job(id: &str, kind: Kind) -> Job {
        Job {
            account: "synthetic-account".into(),
            generation: 0,
            entry: Entry {
                id: id.into(),
                kind,
                revision: "fixture-v1".into(),
                ..Entry::root()
            },
        }
    }

    fn key(job: &Job) -> RequestKey {
        RequestKey {
            account: job.account.clone(),
            generation: job.generation,
            image: job.key(),
        }
    }

    fn disk_cache(root: &Path) -> DiskCache {
        DiskCache {
            root: root.to_owned(),
            generation: Arc::new(AtomicU64::new(0)),
            accounts: Mutex::new(HashMap::new()),
        }
    }

    type PreviewGate = Arc<(Mutex<bool>, Condvar)>;

    fn blocked_previews(root: &Path) -> (Thumbnails, mpsc::Receiver<String>, PreviewGate) {
        let (started, incoming) = mpsc::channel();
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let gate = release.clone();
        let thumbnails =
            Thumbnails::with_generator(root.to_owned(), move |cache, frames, request| {
                frames
                    .decoding
                    .run(&|| request.cancelled(&cache.generation), || {
                        started.send(request.job.entry.id.clone()).unwrap();
                        let (lock, signal) = &*gate;
                        let mut released = lock.lock().unwrap();
                        while !*released {
                            released = signal.wait(released).unwrap();
                        }
                        Ok(green())
                    })
                    .ok()
            });
        (thumbnails, incoming, release)
    }

    fn release(gate: &PreviewGate) {
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
    }

    #[test]
    fn folder_cover_ranks_videos_across_pages_before_images_and_unknown_sizes() {
        let entry = |id: &str, kind, bytes| Entry {
            id: id.into(),
            name: id.into(),
            kind,
            bytes,
            ..Entry::root()
        };
        let mut requests = Vec::new();
        let candidates = cover_candidates(&Entry::root(), |_, cursor| {
            requests.push(cursor.to_owned());
            if cursor.is_empty() {
                Ok(Page {
                    entries: vec![
                        entry("A trailer", Kind::Video, Some(500)),
                        entry("Cover", Kind::Image, Some(100_000)),
                        entry("Unknown", Kind::Video, None),
                        entry("Nested", Kind::Folder, None),
                    ],
                    next: "second".into(),
                })
            } else {
                Ok(Page {
                    entries: vec![
                        entry("Film 10", Kind::Video, Some(5500)),
                        entry("Film 2", Kind::Video, Some(5500)),
                        entry("Z feature", Kind::Video, Some(9900)),
                    ],
                    next: "second".into(),
                })
            }
        })
        .unwrap();
        assert_eq!(requests, ["", "second"]);
        let titles: Vec<_> = candidates.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(titles, ["Z feature", "Film 2", "Film 10", "Cover"]);
        let folder = job("film", Kind::Folder);
        let video = job("film", Kind::Video);
        assert_ne!(folder.key(), video.key());
        assert_eq!(
            video.key(),
            hex_hash(&["midpoint-v1", "film", "fixture-v1"])
        );
    }

    #[test]
    fn folder_without_direct_video_uses_largest_scanned_child_video() {
        let candidates = cover_candidates(&Entry::root(), |folder, _| {
            let entries = match folder {
                "" => vec![
                    job("a", Kind::Folder).entry,
                    job("b", Kind::Folder).entry,
                    job("photo", Kind::Image).entry,
                ],
                "a" | "b" => vec![Entry {
                    bytes: Some(if folder == "a" { 12 } else { 24 }),
                    ..job(folder, Kind::Video).entry
                }],
                _ => panic!("unrelated folder"),
            };
            Ok(Page {
                entries,
                next: String::new(),
            })
        })
        .unwrap();
        assert_eq!(candidates[0].id, "b");
    }

    #[test]
    fn the_first_wave_includes_both_files_and_covers_without_losing_selection() {
        let mut visible = vec![job("selected", Kind::Folder)];
        visible.extend((0..5).map(|n| job(&format!("folder-{n}"), Kind::Folder)));
        visible.extend((0..3).map(|n| job(&format!("film-{n}"), Kind::Video)));
        let request_order: Vec<_> = preview_order(visible).map(|j| j.entry.id).collect();
        assert_eq!(
            &request_order[..4],
            ["selected", "film-0", "folder-0", "film-1"]
        );
        assert_eq!(request_order.len(), 9);
        assert_eq!(request_order.last().unwrap(), "folder-4");
    }

    #[test]
    fn playback_windows_follow_progress_and_stay_inside_the_cache_limit() {
        let limit = playback_block_limit(MAX_BLOCK, Duration::from_millis(6400));
        assert_eq!(limit, 80 * 1024);
        assert_eq!(
            playback_block_limit(BLOCK, Duration::from_millis(20)),
            MAX_BLOCK
        );
        assert_eq!(
            playback_block_limit(BLOCK, Duration::from_secs(9)),
            MIN_PLAYBACK_BLOCK
        );
        let ranges = Ranges {
            client: https_client().unwrap(),
            url: Url::parse("https://example.invalid/video.ts").unwrap(),
            deadline: Instant::now(),
            size: 10 * MAX_BLOCK,
            remaining: None,
            read_ahead: BLOCK,
            playback_limit: Some(limit),
            max_blocks: 5,
            blocks: VecDeque::from([(MAX_BLOCK, vec![0; BLOCK as usize])]),
        };
        assert_eq!(ranges.next_length(MAX_BLOCK + BLOCK, 4096), limit);
        assert_eq!(
            ranges.missing_range(MAX_BLOCK - 37_600, 18_800),
            (MAX_BLOCK - limit, limit)
        );
        assert_eq!(ranges.next_length(ranges.size - 31, 4096), 31);
    }

    // Only the test client can use cleartext, on a single loopback connection.
    fn range_probe(status: u16) -> Result<Option<Ranges>> {
        use std::io::{BufRead, BufReader};
        use std::net::TcpListener;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let url = Url::parse(&format!("http://{}/sample.ts", listener.local_addr()?))?;
        let server = thread::spawn(move || -> Result<()> {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut lines = BufReader::new(&stream).lines();
            while let Some(Ok(line)) = lines.next() {
                if line.is_empty() {
                    break;
                }
            }
            if status != 206 {
                write!(
                    stream,
                    "HTTP/1.1 {status} Test\r\nContent-Length: 0\r\n\r\n"
                )?;
                return Ok(());
            }
            write!(
                stream,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-32767/65536\r\nContent-Length: 32768\r\n\r\n"
            )?;
            // More than five seconds in total, less than two between reads.
            for _ in 0..8 {
                thread::sleep(Duration::from_millis(750));
                stream.write_all(&[0x47; 4096])?;
            }
            Ok(())
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()?;
        let result = Ranges::start(client, url, Instant::now(), BLOCK, None);
        server.join().unwrap()?;
        result
    }

    #[test]
    fn only_an_ignored_or_rejected_range_allows_sequential_playback() {
        for status in [200, 416] {
            assert!(range_probe(status).unwrap().is_none());
        }
        for status in [401, 403, 404, 503] {
            assert!(range_probe(status).is_err());
        }
    }

    #[test]
    #[ignore = "six-second loopback transfer with continuous progress"]
    fn slow_foreground_range_can_outlive_the_preview_deadline() {
        let mut ranges = range_probe(206).unwrap().unwrap();
        assert_eq!(ranges.playback_limit, Some(MIN_PLAYBACK_BLOCK));
        assert_eq!(ranges.read(32766, 2).unwrap(), [0x47, 0x47]);
    }

    #[test]
    fn sparse_ranges_start_at_the_requested_byte_and_grow_only_for_sequential_reads() {
        let mut ranges = Ranges {
            client: https_client().unwrap(),
            url: Url::parse("https://example.invalid/video").unwrap(),
            size: 12_893_054,
            remaining: Some(Arc::new(AtomicU64::new(MAX_BYTES))),
            read_ahead: BLOCK,
            playback_limit: None,
            max_blocks: 5,
            deadline: Instant::now(),
            blocks: VecDeque::from([(500_608, vec![1; BLOCK as usize])]),
        };
        assert_eq!(ranges.next_length(500_608 + BLOCK, 4096), BLOCK * 2);
        assert_eq!(ranges.next_length(3_567_424, 65_536), BLOCK);
        assert_eq!(ranges.next_length(3_567_424, MAX_BYTES), MAX_BLOCK);
        assert_eq!(ranges.next_length(ranges.size - 3750, 3750), 3750);
        ranges.read_ahead = 32 * 1024;
        assert_eq!(ranges.next_length(3_567_424, 4096), 32 * 1024);
        assert_eq!(ranges.next_length(3_567_424, 90_000), 90_000);
        ranges.blocks.push_front((500_608 + BLOCK, vec![2; 128]));
        assert_eq!(ranges.read(500_608 + BLOCK - 2, 4).unwrap(), [1, 1, 2, 2]);
        assert_eq!(
            ranges.remaining.as_ref().unwrap().load(Ordering::Relaxed),
            MAX_BYTES
        );
    }

    #[test]
    fn reverse_probes_fill_only_the_uncached_gap_and_respect_the_budget() {
        let mut ranges = Ranges {
            client: https_client().unwrap(),
            url: Url::parse("https://example.invalid/video").unwrap(),
            size: 8 * MAX_BLOCK,
            remaining: None,
            read_ahead: BLOCK,
            playback_limit: None,
            max_blocks: 5,
            deadline: Instant::now(),
            blocks: VecDeque::from([(MAX_BLOCK, vec![1; BLOCK as usize])]),
        };
        let probe = MAX_BLOCK - 37_600;
        assert_eq!(
            ranges.missing_range(probe, 18_800),
            (MAX_BLOCK - 2 * BLOCK, 2 * BLOCK)
        );
        ranges
            .blocks
            .push_back((MAX_BLOCK - 90_000, vec![2; 40_000]));
        assert_eq!(
            ranges.missing_range(probe, 18_800),
            (MAX_BLOCK - 50_000, 50_000)
        );
        ranges.remaining = Some(Arc::new(AtomicU64::new(40_000)));
        assert_eq!(
            ranges.missing_range(probe, 18_800),
            (MAX_BLOCK - 40_000, 40_000)
        );
        ranges.remaining = Some(Arc::new(AtomicU64::new(12_000)));
        assert_eq!(ranges.missing_range(probe, 18_800), (probe, 37_600));
        assert_eq!(
            ranges.missing_range(2 * MAX_BLOCK, 4096),
            (2 * MAX_BLOCK, BLOCK)
        );
    }

    #[test]
    fn warm_hits_arrive_while_all_four_remote_workers_are_busy() {
        let directory = TestDirectory::new();
        let warm = job("warm", Kind::Image);
        disk_cache(&directory.0)
            .save(&key(&warm), &green())
            .unwrap();
        let (thumbnails, started, gate) = blocked_previews(&directory.0);
        let cold: Vec<_> = (0..4)
            .map(|i| job(&format!("folder-{i}"), Kind::Folder))
            .collect();
        thumbnails.visible(cold.clone());
        let active: HashSet<_> = (0..4)
            .map(|_| started.recv_timeout(Duration::from_secs(2)).unwrap())
            .collect();
        assert_eq!(active.len(), 4);
        let mut visible = cold.clone();
        visible.extend([warm.clone(), warm.clone()]);
        thumbnails.visible(visible.clone());
        thumbnails.visible(visible);
        let hit = thumbnails
            .results
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(hit.item_id, "warm");
        let pixel = hit.pixels.unwrap();
        assert!(pixel.rgb[1] > 240 && pixel.rgb[0] < 10);
        release(&gate);
        let completed: HashSet<_> = (0..4)
            .map(|_| {
                thumbnails
                    .results
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .item_id
            })
            .collect();
        assert_eq!(completed, active);
        assert!(started.try_recv().is_err());
        assert!(thumbnails.results.try_recv().is_err());
    }

    #[test]
    fn navigation_discards_obsolete_queued_work_and_active_results() {
        let directory = TestDirectory::new();
        let warm = job("new-view", Kind::Image);
        disk_cache(&directory.0)
            .save(&key(&warm), &green())
            .unwrap();
        let (thumbnails, started, gate) = blocked_previews(&directory.0);
        let cold: Vec<_> = (0..8)
            .map(|i| job(&format!("old-{i}"), Kind::Image))
            .collect();
        thumbnails.visible(cold);
        for _ in 0..4 {
            started.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        thumbnails.visible(vec![warm]);
        let result = thumbnails
            .results
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(result.item_id, "new-view");
        release(&gate);
        assert!(started.recv_timeout(Duration::from_millis(100)).is_err());
        assert!(
            thumbnails
                .results
                .recv_timeout(Duration::from_millis(100))
                .is_err()
        );
    }

    #[test]
    fn logout_prevents_old_workers_from_publishing_or_recreating_cache() {
        let directory = TestDirectory::new();
        let warm = job("warm", Kind::Image);
        disk_cache(&directory.0)
            .save(&key(&warm), &green())
            .unwrap();
        let (thumbnails, started, gate) = blocked_previews(&directory.0);
        thumbnails.visible(vec![job("old", Kind::Folder)]);
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        thumbnails.reset(Some(&warm.account));
        release(&gate);
        assert!(
            thumbnails
                .results
                .recv_timeout(Duration::from_millis(100))
                .is_err()
        );
        assert!(!directory.0.join(hex_hash(&[&warm.account])).exists());
        // A request from the previous session must not be queued after reset.
        thumbnails.visible(vec![warm]);
        assert!(started.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn cache_publication_waiting_on_logout_cannot_write_stale_pixels() {
        let directory = TestDirectory::new();
        let cache = Arc::new(disk_cache(&directory.0));
        let request = key(&job("old-session", Kind::Video));
        let gate = cache.accounts.lock().unwrap();
        let writer_cache = cache.clone();
        let writer_key = request.clone();
        let (started, incoming) = mpsc::channel();
        let writer = thread::spawn(move || {
            started.send(()).unwrap();
            writer_cache.save(&writer_key, &green())
        });
        incoming.recv().unwrap();
        cache.generation.fetch_add(1, Ordering::AcqRel);
        drop(gate);
        cache.clear(&request.account);
        assert!(writer.join().unwrap().is_err());
        assert!(!cache.path(&request).parent().unwrap().exists());
    }

    #[test]
    fn cache_eviction_keeps_the_account_below_its_byte_limit() {
        let directory = TestDirectory::new();
        let cache = disk_cache(&directory.0);
        let request = key(&job("new", Kind::Image));
        let account = cache.path(&request).parent().unwrap().to_owned();
        fs::create_dir_all(&account).unwrap();
        let old = account.join("old.jpg");
        fs::File::create(&old)
            .unwrap()
            .set_len(MAX_CACHE + 1)
            .unwrap();
        cache.save(&request, &green()).unwrap();
        assert!(!old.exists());
        assert!(load_cache(&cache.path(&request), false).is_some());
        let bytes: u64 = fs::read_dir(account)
            .unwrap()
            .flatten()
            .map(|entry| entry.metadata().unwrap().len())
            .sum();
        assert!(bytes <= MAX_CACHE);
    }

    #[test]
    fn rejects_preroll_and_end_frames_as_thumbnails() {
        let duration = gst::ClockTime::from_mseconds(10_000);
        for time in [0, 1000, 4499, 5501, 9000] {
            assert!(!in_middle(gst::ClockTime::from_mseconds(time), duration));
        }
        for time in [4500, 4950, 5000, 5090, 5500] {
            assert!(in_middle(gst::ClockTime::from_mseconds(time), duration));
        }
        assert!(!in_middle(gst::ClockTime::ZERO, gst::ClockTime::ZERO));
    }

    #[test]
    fn midpoint_uses_a_window_smaller_than_the_whole_source() {
        assert_eq!(
            content_range("bytes 262144-524287/4000000000"),
            Some((262144, 524287, 4_000_000_000))
        );
        assert_eq!(content_range("bytes 0-9/*"), None);
        assert_eq!(content_range("octets 0-9/10"), None);
    }

    #[test]
    fn saved_hover_requires_the_same_account_file_revision_and_duration() {
        let directory = TestDirectory::new();
        let thumbs = Thumbnails::with_generator(directory.0.clone(), |_, _, _| None);
        let http = https_client().unwrap();
        let original = job("film", Kind::Video);
        let source = thumbs.strip_source(original.clone(), http.clone());
        source.remember(180, 90, &green());
        let read = |job: Job, duration, persist| {
            // A non-HTTPS URL cannot open on the HTTPS-only client.
            let offline = Url::parse("file:///synthetic.mp4").unwrap();
            let work = thumbs.strip_source(job, http.clone()).start(
                vec![offline],
                duration,
                persist,
                true,
            );
            match work.frames.recv_timeout(Duration::from_secs(3)) {
                Ok(strip::Frame::Hover(time, pixels)) => {
                    assert!(pixels.rgb[1] > 200);
                    Some(time)
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => None,
                _ => panic!("unexpected preview result"),
            }
        };
        assert_eq!(read(original.clone(), 180, true), Some(90));
        assert_eq!(read(original.clone(), 180, false), None);
        assert_eq!(read(original.clone(), 181, true), None);
        assert_eq!(read(job("other", Kind::Video), 180, true), None);
        let mut other = original.clone();
        other.account = "other".into();
        assert_eq!(read(other, 180, true), None);
        let mut changed = original.clone();
        changed.entry.revision = "fixture-v2".into();
        assert_eq!(read(changed, 180, true), None);
        thumbs.reset(Some(&original.account));
        source.remember(180, 90, &green());
        let mut fresh = original;
        fresh.generation = thumbs.generation();
        assert_eq!(read(fresh, 180, true), None);
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 0);
    }

    #[test]
    #[ignore = "requires a local 12-second HTTPS fixture with red, green and blue thirds"]
    fn detail_scans_reuse_the_decoder_and_keep_each_frames_actual_time() {
        gst::init().unwrap();
        let url = Url::parse(&std::env::var("PIKPAK_TEST_FIXTURE_URL").unwrap()).unwrap();
        let ranges = Ranges::open(
            https_client().unwrap(),
            url,
            Instant::now() + FRAME_TIMEOUT,
            BLOCK,
        )
        .unwrap();
        with_video(
            ranges,
            (192, 108),
            || false,
            |_, _, scan| {
                for (first, last) in [(7, 9), (2, 4), (10, 10)] {
                    let mut seconds = Vec::new();
                    scan(first, last, &mut |second, pixels| {
                        let index = (54 * 192 + 96) * 3 + (second / 4) as usize;
                        assert!(pixels.rgb[index] > 180);
                        seconds.push(second);
                        Ok(())
                    })?;
                    assert_eq!(seconds, (first..=last).collect::<Vec<_>>());
                }
                Ok(())
            },
        )
        .unwrap();
    }

    #[test]
    #[ignore = "requires a local 12-second HTTPS fixture with red, green and blue thirds"]
    fn a_preloaded_timeline_reopens_offline_and_memory_mode_leaves_no_files() {
        gst::init().unwrap();
        let directory = TestDirectory::new();
        let thumbs = Thumbnails::with_generator(directory.0.clone(), |_, _, _| None);
        let source = thumbs.strip_source(job("film", Kind::Video), https_client().unwrap());
        let url = Url::parse(&std::env::var("PIKPAK_TEST_FIXTURE_URL").unwrap()).unwrap();
        let collect = |url: Url, persist| {
            let urls = if persist {
                vec![url]
            } else {
                vec![url.join("missing-low.mp4").unwrap(), url]
            };
            let strip = source.start(urls, 12, persist, true);
            let mut times = Vec::new();
            loop {
                match strip.frames.recv_timeout(Duration::from_secs(10)) {
                    Ok(strip::Frame::Overview(time, pixels)) => {
                        assert_eq!((pixels.width, pixels.height), (192, 108));
                        let center = &pixels.rgb[(54 * 192 + 96) * 3..][..3];
                        assert!(center[(time / 4) as usize] > 180, "{time}: {center:?}");
                        times.push(time);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    _ => panic!("unexpected timeline preview result"),
                }
            }
            times
        };
        let memory = collect(url.clone(), false);
        assert_eq!(memory.len(), 12);
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 0);
        let saved = collect(url, true);
        assert_eq!(saved, memory);
        assert_eq!(collect(Url::parse("file:///offline").unwrap(), true), saved);
    }

    #[test]
    #[ignore = "requires a local HTTPS fixture with red, green and blue thirds"]
    fn decodes_the_green_middle_of_a_range_served_video() {
        gst::init().unwrap();
        let address = std::env::var("PIKPAK_TEST_FIXTURE_URL").unwrap();
        let frame = midpoint(
            https_client().unwrap(),
            Url::parse(&address).unwrap(),
            || false,
        )
        .expect("decode the frame at half the video duration");
        let pixel = &frame.rgb[(frame.width as usize * 100 + 120) * 3..][..3];
        assert!(
            pixel[1] > 180 && pixel[0] < 45 && pixel[2] < 45,
            "center pixel: {pixel:?}"
        );
    }
}
