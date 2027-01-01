use super::*;
use crate::cloud::{Cloud, Entry, Sources, https_url};
use anyhow::ensure;
use serde_json::Value;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

const DEFAULT_HEIGHT: u64 = 1080;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Original,
    Automatic,
    Rendition,
}

pub struct Choice {
    resolution_label: String,
    pub url: Url,
    pub height: Option<u64>,
    pub bitrate: Option<u64>,
    source: Source,
    pub local: Option<(tempfile::TempDir, Url)>,
}

impl Choice {
    pub fn label(&self) -> String {
        let value = &self.resolution_label;
        match self.source {
            Source::Automatic if value.is_empty() => tr!("Streaming").into(),
            Source::Automatic => tr!("Stream · {}", value),
            Source::Original if value.is_empty() => tr!("Original").into(),
            Source::Original => tr!("Original · {}p", value),
            Source::Rendition => value.clone(),
        }
    }

    pub fn playback_url(&self) -> &Url {
        self.local.as_ref().map(|(_, url)| url).unwrap_or(&self.url)
    }
}

fn resolution(label: &str) -> Option<u64> {
    let label = label.trim();
    let numeric = |s: &str| s.trim().parse::<u64>().ok().filter(|n| *n > 0);
    if let Some(n) = numeric(label) {
        return Some(n);
    }
    // The CLI may return dimensions (1920x1080) or a labelled quality
    // (Full HD 1080P). Never classify the width or the codec as a height.
    for part in label.split(|c: char| !c.is_ascii_alphanumeric()) {
        if let Some(n) = part.strip_suffix(['p', 'P']).and_then(numeric) {
            return Some(n);
        }
    }
    let (width, height) = label.split_once(['x', 'X', '×'])?;
    numeric(width)?;
    numeric(height.trim_end_matches(['p', 'P']))
}

// Keep original and stream addresses even if the automatic resolution duplicates
// one of the named renditions. For audio, retain the existing stream-first order.
pub fn initial(sources: &Sources, video: bool, original_height: u64) -> Vec<Choice> {
    let mut choices = Vec::new();
    if let Some(url) = &sources.stream
        && (!video || sources.stream != sources.original)
    {
        choices.push(Choice {
            resolution_label: sources.resolution.clone(),
            url: url.clone(),
            height: resolution(&sources.resolution),
            bitrate: None,
            source: Source::Automatic,
            local: None,
        });
    }
    if let Some(url) = &sources.original
        && (video || sources.stream != sources.original)
    {
        choices.push(Choice {
            resolution_label: if video && original_height > 0 {
                original_height.to_string()
            } else {
                String::new()
            },
            url: url.clone(),
            height: None,
            bitrate: None,
            source: Source::Original,
            local: None,
        });
        if video {
            choices.reverse();
        }
    }
    choices
}

pub fn merge(choices: &mut Vec<Choice>, extra: Vec<Choice>) {
    for choice in extra {
        if let Some(existing) = choices.iter_mut().find(|q| q.url == choice.url) {
            if choice.source == Source::Original
                || (existing.source == Source::Automatic && choice.source == Source::Rendition)
            {
                existing.resolution_label = choice.resolution_label;
                existing.height = choice.height;
                existing.bitrate = choice.bitrate;
                existing.source = choice.source;
            }
        } else {
            choices.push(choice);
        }
    }
}

// Keep the menu stable. A separately ranked index list determines which URL
// opens first and which ones can recover a failed startup.
pub fn startup_order(choices: &[Choice], adaptive: bool) -> Vec<usize> {
    let mut order = (0..choices.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| {
        let choice = &choices[index];
        let priority = match choice.height {
            // Auto quality needs a rendition with a known bitrate/height.
            // In normal mode try the source before a lower transcode.
            _ if choice.source == Source::Original => (if adaptive { 5 } else { 1 }, 0),
            Some(DEFAULT_HEIGHT) => (0, 0),
            Some(height) if height < DEFAULT_HEIGHT => (2, DEFAULT_HEIGHT - height),
            None => (3, 0),
            Some(height) => (4, height),
        };
        (priority, choice.source == Source::Automatic)
    });
    order
}

pub fn has_default(choices: &[Choice]) -> bool {
    choices.iter().any(|q| q.height == Some(DEFAULT_HEIGHT))
}

// The preview decoder and overview always follow this order, independently
// of the resolution chosen for the main player.
pub fn preview_urls(choices: &[Choice]) -> Vec<Url> {
    let mut candidates: Vec<_> = choices.iter().collect();
    candidates.sort_by_key(|q| (q.source == Source::Original, q.height.unwrap_or(u64::MAX)));
    candidates.into_iter().map(|q| q.url.clone()).collect()
}

pub fn list(cloud: &Cloud, id: &str) -> Result<(Vec<Choice>, Option<Url>)> {
    let data: Value = cloud.json(vec!["get".into(), "--raw".into(), "--".into(), id.into()])?;
    let cover = data["thumbnail_link"].as_str().and_then(https_url);
    Ok((renditions(&data), cover))
}

pub(super) fn renditions(data: &Value) -> Vec<Choice> {
    let mut result = Vec::new();
    for media in data["medias"].as_array().into_iter().flatten() {
        if media["is_visible"].as_bool() != Some(true)
            || media["need_more_quota"].as_bool() == Some(true)
            || media["is_origin"].as_bool() == Some(true)
        {
            continue;
        }
        let Some(url) = media["link"]["url"].as_str().and_then(https_url) else {
            continue;
        };
        // A nominal 1080p rendition can have fewer encoded rows when the
        // source is letterboxed. Prefer the advertised resolution.
        let Some(height) = media["resolution_name"]
            .as_str()
            .and_then(resolution)
            .or_else(|| media["media_name"].as_str().and_then(resolution))
            .or_else(|| media["video"]["height"].as_u64())
            .or_else(|| media["video"]["height"].as_str()?.parse().ok())
            .filter(|v| *v > 0)
        else {
            continue;
        };
        result.push((
            height,
            Choice {
                resolution_label: format!("{height}p"),
                url,
                height: Some(height),
                bitrate: media["video"]["bit_rate"]
                    .as_u64()
                    .or_else(|| media["video"]["bit_rate"].as_str()?.parse().ok())
                    .filter(|v| *v > 0),
                source: Source::Rendition,
                local: None,
            },
        ));
    }
    result.sort_by_key(|(height, _)| std::cmp::Reverse(*height));
    result.dedup_by_key(|(height, _)| *height);
    result.into_iter().map(|(_, choice)| choice).collect()
}

// A quality change starts the real decoder paused at the current position.
// The previous player remains available until the replacement has a frame.
pub struct Switch {
    pub serial: u64,
    pub position: f32,
    pub duration: f32,
    pub video: bool,
    pub allow_copy: bool,
}

pub struct Ready {
    pub player: Player,
    pub tracks: Option<(Vec<String>, Vec<String>)>,
    pub local: Option<(tempfile::TempDir, Url)>,
    pub refreshed: Option<Url>,
}

pub enum Checked {
    Ready(Box<Ready>),
    Preparing,
    Progress(i32),
    Failed,
    RefreshFailed(String),
}

pub struct Check {
    pub index: usize,
    pub incoming: mpsc::Receiver<Checked>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Check {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Check {
    // Reopen the same rendition in a fresh decoder. The signed URL can
    // change, but the file revision, requested time and quality must match.
    // This path never calls prepare() or starts a full temporary download.
    pub fn recover(
        index: usize,
        choice: &Choice,
        cloud: Cloud,
        entry: Entry,
        switch: Switch,
    ) -> Self {
        let (source, height) = (choice.source, choice.height);
        let (sender, incoming) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        thread::spawn(move || {
            let reopen = || -> Result<Ready> {
                let cancelled = || stop.load(Ordering::Acquire);
                let raw = cloud.playback_metadata(&entry, &cancelled)?;
                ensure!(!cancelled(), "Cancelled");
                let url = match source {
                    Source::Original => cloud.read_sources(&entry.id, Some(&cancelled))?.original,
                    Source::Automatic => cloud.read_sources(&entry.id, Some(&cancelled))?.stream,
                    Source::Rendition => renditions(&raw)
                        .into_iter()
                        .find(|c| c.height == height)
                        .map(|c| c.url),
                }
                .context(tr!("PikPak did not return a playable source."))?;
                ensure!(!cancelled(), "Cancelled");
                let mut ready = switch
                    .open_source(url.clone(), &stop, transport_stream(&url))
                    .map_err(|_| {
                        anyhow::anyhow!(tr!(
                            "Could not return to this position. Retry or switch quality."
                        ))
                    })?;
                ready.refreshed = Some(url);
                Ok(ready)
            };
            let _ = sender.send(match reopen() {
                Ok(ready) => Checked::Ready(Box::new(ready)),
                Err(error) => Checked::RefreshFailed(error.to_string()),
            });
        });
        Self {
            index,
            incoming,
            cancel,
        }
    }

    pub fn start(index: usize, url: Url, switch: Switch) -> Self {
        let (sender, incoming) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        thread::spawn(move || {
            let mut result = switch.open(url.clone(), &stop);
            if matches!(result, Err(Unavailable::Seek))
                && switch.allow_copy
                && url.scheme() == "https"
                && !stop.load(Ordering::Acquire)
            {
                let _ = sender.send(Checked::Preparing);
                if let Ok((dir, path)) = prepare(url, &stop, &sender) {
                    result = switch.open(path.clone(), &stop);
                    if let Ok(ready) = &mut result {
                        ready.local = Some((dir, path));
                    }
                }
            }
            let _ = sender.send(match result {
                Ok(ready) => Checked::Ready(Box::new(ready)),
                Err(_) => Checked::Failed,
            });
        });
        Self {
            index,
            incoming,
            cancel,
        }
    }
}

#[derive(Debug)]
pub(super) enum Unavailable {
    Stream,
    Seek,
    Sequential,
}

pub fn transport_stream(url: &Url) -> bool {
    url.scheme() == "https"
        && url.path().rsplit_once('.').is_some_and(|(_, suffix)| {
            ["ts", "m2ts", "mts"]
                .iter()
                .any(|ext| suffix.eq_ignore_ascii_case(ext))
        })
}

impl Switch {
    pub(super) fn open(
        &self,
        url: Url,
        stop: &AtomicBool,
    ) -> std::result::Result<Ready, Unavailable> {
        let ranged = transport_stream(&url);
        let result = self.open_source(url.clone(), stop, ranged);
        if matches!(result, Err(Unavailable::Sequential)) {
            // Changing quality must keep the playhead. A second open with
            // a ring buffer cannot make a sequential source seekable.
            return Err(Unavailable::Seek);
        }
        if url.scheme() == "https"
            && !stop.load(Ordering::Acquire)
            && (matches!(result, Err(Unavailable::Seek)) || (ranged && result.is_err()))
        {
            let retry = self.open_source(url, stop, !ranged);
            return match (result, retry) {
                (Err(Unavailable::Seek), Err(_)) => Err(Unavailable::Seek),
                (_, Err(Unavailable::Sequential)) => Err(Unavailable::Seek),
                (_, outcome) => outcome,
            };
        }
        result
    }

    fn open_source(
        &self,
        url: Url,
        stop: &AtomicBool,
        ranged: bool,
    ) -> std::result::Result<Ready, Unavailable> {
        let player = Player::start();
        let send = |command| {
            player
                .commands
                .send(command)
                .map_err(|_| Unavailable::Stream)
        };
        send(Control::Open {
            ranged,
            serial: self.serial,
            url,
            paused: true,
        })?;
        let start = Instant::now();
        let mut deadline = start + Duration::from_secs(15);
        let mut tracks = None;
        let mut sought = false;
        let mut decoded = false;
        while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
            let status = match player.states.recv_timeout(Duration::from_millis(60)) {
                Ok(status) => status,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err(Unavailable::Stream),
            };
            match status {
                Playback::Sequential { .. } => return Err(Unavailable::Sequential),
                Playback::Tracks {
                    audio, subtitles, ..
                } => tracks = Some((audio, subtitles)),
                Playback::Failed { .. } | Playback::Ended { .. } => {
                    return Err(Unavailable::Stream);
                }
                Playback::SeekFailed { .. } => return Err(Unavailable::Seek),
                Playback::Status {
                    position,
                    duration,
                    buffer_percent,
                    ..
                } => {
                    let mut frame = player.frame.lock().unwrap();
                    decoded |= frame.is_some();
                    if buffer_percent < 100 {
                        continue;
                    }
                    if duration <= 0. {
                        if decoded && start.elapsed() > Duration::from_millis(600) {
                            return Err(Unavailable::Seek);
                        }
                        continue;
                    }
                    if !compatible_duration(duration, self.duration) {
                        return Err(Unavailable::Stream);
                    }
                    let target = self.position.clamp(0., (duration - 0.05).max(0.));
                    if !sought && target > 0.1 {
                        if self.video && !decoded {
                            continue;
                        }
                        *frame = None;
                        send(Control::Seek(target))?;
                        sought = true;
                        deadline = Instant::now() + SEEK_TIMEOUT;
                        continue;
                    }
                    if (position - target).abs() > 0.75
                        || (self.video
                            && !frame.as_ref().is_some_and(|frame| {
                                frame.second.is_none_or(|t| t.abs_diff(target as i32) <= 1)
                            }))
                    {
                        continue;
                    }
                    drop(frame);
                    return Ok(Ready {
                        player,
                        tracks,
                        local: None,
                        refreshed: None,
                    });
                }
                Playback::RateFailed { .. } | Playback::Buffered { .. } => {}
            }
        }
        Err(if decoded || sought {
            Unavailable::Seek
        } else {
            Unavailable::Stream
        })
    }
}

pub(super) fn compatible_duration(actual: f32, expected: f32) -> bool {
    actual > 0. && (expected <= 0. || (actual - expected).abs() <= 1.0_f32.max(expected * 0.015))
}

// Only for an explicit opt-in to temporary downloads, never for previews.
pub(super) fn prepare(
    url: Url,
    stop: &AtomicBool,
    updates: &mpsc::Sender<Checked>,
) -> Result<(tempfile::TempDir, Url)> {
    let dir = tempfile::TempDir::new()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
    }
    let output = dir.path().join("quality.mkv");
    let mut response = crate::thumbnails::https_client()?
        .get(url)
        .timeout(Duration::from_secs(3600))
        .send()?
        .error_for_status()?;
    let total = response.content_length();
    let mut ffmpeg = crate::platform::background_process("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-protocol_whitelist",
            "pipe",
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-map",
            "0:a?",
            "-c",
            "copy",
            "-f",
            "matroska",
        ])
        .arg(&output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let copy = (|| -> Result<()> {
        let mut input = ffmpeg.stdin.take().context("Missing input")?;
        let mut buf = [0; 64 * 1024];
        let mut sent = 0u64;
        let mut last = 0;
        loop {
            ensure!(!stop.load(Ordering::Acquire), "Cancelled");
            let n = response.read(&mut buf)?;
            if n == 0 {
                break;
            }
            input.write_all(&buf[..n])?;
            sent += n as u64;
            if let Some(size) = total.filter(|s| *s > 0) {
                let percent = (sent.saturating_mul(100) / size).min(100) as i32;
                if percent != last {
                    let _ = updates.send(Checked::Progress(percent));
                    last = percent;
                }
            }
        }
        if let Some(size) = total {
            ensure!(size == sent, "Incomplete download");
        }
        Ok(())
    })();
    if copy.is_err() {
        let _ = ffmpeg.kill();
    }
    let status = ffmpeg.wait()?;
    copy?;
    ensure!(status.success(), "Remux failed");
    Ok((
        dir,
        Url::from_file_path(output).map_err(|_| anyhow::anyhow!("Invalid path"))?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> Sources {
        Sources {
            original: https_url("https://example.org/original"),
            stream: https_url("https://example.org/auto"),
            resolution: "720p".into(),
        }
    }

    #[test]
    fn video_prefers_1080p_but_previews_start_with_the_smallest_visible_stream() {
        let sources = sources();
        let mut choices = initial(&sources, true, 0);
        let data = serde_json::json!({"medias":[
            {"is_visible":true,"video":{"height":1080},"link":{"url":"https://example.org/hd"}},
            {"is_visible":true,"is_origin":true,"video":{"height":100},"link":{"url":"https://example.org/raw"}},
            {"is_visible":true,"resolution_name":"360P","link":{"url":"https://example.org/low"}},
            {"is_visible":false,"video":{"height":120},"link":{"url":"https://example.org/hidden"}},
            {"is_visible":true,"need_more_quota":true,"video":{"height":144},"link":{"url":"https://example.org/locked"}},
            {"is_visible":true,"video":{"height":240},"link":{"url":"http://example.org/insecure"}},
            {"is_visible":true,"video":{"height":"480"},"link":{"url":"https://example.org/sd"}},
            {"is_visible":true,"video":{"height":720},"link":{"url":"https://example.org/auto"}}
        ]});
        merge(&mut choices, renditions(&data));
        assert_eq!(choices[0].label(), "Original");
        assert_eq!(choices[0].playback_url().path(), "/original");
        assert!(has_default(&choices));
        let order = startup_order(&choices, false);
        assert_eq!(choices[order[0]].label(), "1080p");
        assert_eq!(choices[order[0]].playback_url().path(), "/hd");
        assert_eq!(choices[order[1]].label(), "Original");
        let urls = preview_urls(&choices);
        assert_eq!(
            urls.iter().map(Url::path).collect::<Vec<_>>(),
            ["/low", "/sd", "/auto", "/hd", "/original"]
        );
        assert_eq!(initial(&sources, false, 0)[0].url.path(), "/auto");
    }

    #[test]
    fn startup_prefers_named_1080p_then_auto_and_never_promotes_locked_or_4k_streams() {
        let mut sources = sources();
        sources.resolution = "1080P".into();
        let mut choices = initial(&sources, true, 0);
        let data = serde_json::json!({"medias":[
            {"is_visible":true,"video":{"height":2160},"link":{"url":"https://example.org/4k"}},
            {"is_visible":true,"video":{"height":1080},"need_more_quota":true,"link":{"url":"https://example.org/locked"}},
            {"is_visible":true,"video":{"height":800},"resolution_name":"1080p","link":{"url":"https://example.org/hd"}},
            {"is_visible":true,"video":{"height":720},"link":{"url":"https://example.org/sd"}}
        ]});
        merge(&mut choices, renditions(&data));
        let order = startup_order(&choices, false);
        assert_eq!(
            order
                .iter()
                .map(|&i| choices[i].url.path())
                .collect::<Vec<_>>(),
            ["/hd", "/auto", "/original", "/sd", "/4k"]
        );
    }

    #[test]
    fn adaptive_mode_starts_from_the_best_available_lower_resolution() {
        let mut choices = initial(&sources(), true, 0);
        let data = serde_json::json!({"medias":[
            {"is_visible":true,"video":{"height":1440},"link":{"url":"https://example.org/1440"}},
            {"is_visible":true,"video":{"height":480},"link":{"url":"https://example.org/480"}}
        ]});
        merge(&mut choices, renditions(&data));
        assert!(!has_default(&choices));
        assert_eq!(
            choices[startup_order(&choices, true)[0]].url.path(),
            "/auto"
        );
        let extra = serde_json::json!({"medias":[
            {"is_visible":true,"video":{"height":900},"link":{"url":"https://example.org/900"}}
        ]});
        merge(&mut choices, renditions(&extra));
        assert_eq!(choices[startup_order(&choices, true)[0]].url.path(), "/900");
    }

    #[test]
    fn full_source_precedes_720p_without_changing_preview_order() {
        let mut choices = initial(&sources(), true, 2160);
        assert_eq!(choices[0].label(), "Original · 2160p");
        assert_eq!(startup_order(&choices, false), [0, 1]);
        assert_eq!(startup_order(&choices, true), [1, 0]);
        assert_eq!(preview_urls(&choices)[0].path(), "/auto");
        let full = serde_json::json!({"medias":[
            {"is_visible":true,"resolution_name":"Full HD (1080P)","video":{"height":812},"link":{"url":"https://example.org/fhd"}}
        ]});
        merge(&mut choices, renditions(&full));
        assert_eq!(startup_order(&choices, false), [2, 0, 1]);
        assert_eq!(choices[2].label(), "1080p");
        assert_eq!(resolution("1920 × 1080"), Some(1080));
        assert_eq!(resolution("1280x720p"), Some(720));
        assert_eq!(resolution("HEVC H.265"), None);
        assert_eq!(resolution("HD"), None);
    }

    #[test]
    fn a_late_original_keeps_its_identity_when_urls_coincide() {
        let mut choices = renditions(&serde_json::json!({"medias":[
            {"is_visible":true,"video":{"height":720},"link":{"url":"https://example.org/original"}}
        ]}));
        merge(&mut choices, initial(&sources(), true, 1080));
        assert_eq!(choices[0].label(), "Original · 1080p");
        assert_eq!(startup_order(&choices, false), [0, 1]);
        assert_eq!(preview_urls(&choices)[0].path(), "/auto");
    }

    #[test]
    fn missing_or_identical_sources_still_offer_one_playable_choice() {
        let mut sources = sources();
        sources.original = None;
        assert_eq!(initial(&sources, true, 0)[0].label(), "Stream · 720p");
        sources.original = sources.stream.clone();
        let choices = initial(&sources, true, 0);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].label(), "Original");
        assert_eq!(preview_urls(&choices).len(), 1);
        sources.stream = None;
        assert_eq!(initial(&sources, true, 0)[0].label(), "Original");
    }

    #[test]
    fn a_quality_switch_rejects_unrelated_durations_and_recognizes_signed_ts_paths() {
        assert!(!compatible_duration(0., 90.));
        assert!(!compatible_duration(12., 90.));
        assert!(compatible_duration(89.9, 90.));
        assert!(transport_stream(
            &https_url("https://example.org/video.TS?name=file.mp4").unwrap()
        ));
        assert!(!transport_stream(
            &https_url("https://example.org/movie.m3u8?name=file.ts").unwrap()
        ));
    }
    #[test]
    fn available_quality_list_excludes_hidden_locked_and_duplicate_links() {
        let data = serde_json::json!({"medias":[
            {"is_visible":true,"video":{"height":480},"link":{"url":"https://example.org/480"}},
            {"is_visible":false,"video":{"height":360},"link":{"url":"https://example.org/360"}},
            {"is_visible":true,"video":{"height":1080},"link":{"url":"https://example.org/1080"}},
            {"is_visible":true,"video":{"height":"480"},"link":{"url":"https://example.org/duplicate"}},
            {"is_visible":true,"need_more_quota":true,"video":{"height":720},"link":{"url":"https://example.org/locked"}}
        ]});
        assert_eq!(
            renditions(&data)
                .into_iter()
                .map(|c| c.label())
                .collect::<Vec<_>>(),
            ["1080p", "480p"]
        );
    }
}
