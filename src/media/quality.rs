use super::*;
use crate::cloud::{Cloud, https_url};
use anyhow::ensure;
use serde_json::Value;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Choice {
    pub label: String,
    pub url: Url,
    pub local: Option<tempfile::TempDir>,
}

impl Choice {
    pub fn new(label: String, url: Url) -> Self {
        Self {
            label,
            url,
            local: None,
        }
    }
}

pub fn list(cloud: &Cloud, id: &str) -> Result<Vec<Choice>> {
    let data: Value = cloud.json(vec!["get".into(), "--raw".into(), "--".into(), id.into()])?;
    Ok(renditions(&data))
}

fn renditions(data: &Value) -> Vec<Choice> {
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
        let Some(height) = media["video"]["height"]
            .as_u64()
            .or_else(|| media["video"]["height"].as_str()?.parse().ok())
            .filter(|v| *v > 0)
        else {
            continue;
        };
        result.push((height, Choice::new(format!("{height}p"), url)));
    }
    result.sort_by_key(|(height, _)| std::cmp::Reverse(*height));
    result.dedup_by_key(|(height, _)| *height);
    result.into_iter().map(|(_, choice)| choice).collect()
}

pub enum Checked {
    Ready(Option<(tempfile::TempDir, Url)>),
    Local(String),
    Progress(i32),
    Failed(String),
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
    pub fn start(index: usize, url: Url, expected: f32, local: bool) -> Self {
        let (sender, incoming) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        thread::spawn(move || {
            let result = if local {
                match prepare(url, &stop, &sender).and_then(|(dir, new)| {
                    probe(&new, expected, &stop)?;
                    Ok((dir, new))
                }) {
                    Ok(pair) => Checked::Ready(Some(pair)),
                    Err(_) => Checked::Failed(
                        "Could not prepare this quality. Check free space and FFmpeg.".into(),
                    ),
                }
            } else if probe(&url, expected, &stop).is_ok() {
                Checked::Ready(None)
            } else if url.scheme() == "https" && !stop.load(Ordering::Acquire) {
                let size = crate::thumbnails::https_client()
                    .ok()
                    .and_then(|http| http.head(url).send().ok())
                    .and_then(|response| response.content_length())
                    .filter(|n| *n > 0)
                    .map(crate::cloud::format_size)
                    .unwrap_or_else(|| "size unknown".into());
                Checked::Local(size)
            } else {
                Checked::Failed("This stream does not support seeking.".into())
            };
            let _ = sender.send(result);
        });
        Self {
            index,
            incoming,
            cancel,
        }
    }
}

pub(super) fn probe(url: &Url, expected: f32, stop: &AtomicBool) -> Result<()> {
    let (bin, sink) = video_sink()?;
    let pipeline = Pipeline(
        gst::ElementFactory::make("playbin3")
            .property("uri", url.as_str())
            .property("video-sink", bin)
            .build()?,
    );
    pipeline.0.set_property_from_str("flags", "video");
    let bus = pipeline.0.bus().context("Missing player bus")?;
    let pull = || -> Result<gst::Sample> {
        let deadline = Instant::now() + Duration::from_secs(7);
        while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
            if let Some(frame) = sink.try_pull_preroll(gst::ClockTime::from_mseconds(80)) {
                return Ok(frame);
            }
            if bus
                .pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos])
                .is_some()
            {
                break;
            }
        }
        anyhow::bail!("Quality unavailable")
    };
    pipeline.0.set_state(gst::State::Paused)?;
    pull()?;
    let duration = pipeline
        .0
        .query_duration::<gst::ClockTime>()
        .context("No duration")?;
    let seconds = duration.mseconds() as f32 / 1000.;
    ensure!(
        seconds > 0.
            && (expected <= 0. || (seconds - expected).abs() <= 1.0_f32.max(expected * 0.015)),
        "Duration mismatch"
    );
    let mut query = gst::query::Seeking::new(gst::Format::Time);
    ensure!(
        pipeline.0.query(&mut query) && query.result().0,
        "Not seekable"
    );
    let target = duration / 2;
    pipeline
        .0
        .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, target)?;
    let frame = pull()?;
    let after = pipeline
        .0
        .query_duration::<gst::ClockTime>()
        .context("Duration lost after seek")?;
    ensure!(
        (after.mseconds() as f32 / 1000. - seconds).abs() <= 1.0_f32.max(seconds * 0.015),
        "Unstable duration"
    );
    ensure!(
        sample_second(&frame).is_some_and(|t| t.abs_diff(target.seconds() as i32) <= 2),
        "Could not verify the target frame"
    );
    Ok(())
}

// Some PikPak renditions are sequential transport streams. Only after
// explicit confirmation, remux one into a private, temporary seekable file.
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
                .map(|c| c.label)
                .collect::<Vec<_>>(),
            ["1080p", "480p"]
        );
    }
}
