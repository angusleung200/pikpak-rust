use anyhow::{Context, Result, ensure};
use std::{io::Read, path::Path};

#[derive(Default)]
pub struct Captions {
    cues: Vec<(u64, u64, String)>,
    pub name: String,
}

fn timestamp(value: &str) -> Option<u64> {
    let timestamp = value.split_whitespace().next()?;
    let (clock, ms) = timestamp.split_once([',', '.'])?;
    let mut parts = clock.rsplit(':');
    let s = parts.next()?.parse::<u64>().ok()?;
    let m = parts.next()?.parse::<u64>().ok()?;
    let h = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() || s >= 60 || m >= 60 || h > 9999 || ms.len() != 3 {
        return None;
    }
    Some((h * 3600 + m * 60 + s) * 1000 + ms.parse::<u64>().ok()?)
}

impl Captions {
    pub fn load(path: &Path) -> Result<Self> {
        ensure!(
            path.is_file()
                && path
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "srt" | "vtt")),
            tr!("Choose an SRT or VTT file.")
        );
        let mut contents = String::new();
        std::fs::File::open(path)?
            .take(8 * 1024 * 1024 + 1)
            .read_to_string(&mut contents)
            .context(tr!("Choose a UTF-8 subtitle file."))?;
        ensure!(
            contents.len() <= 8 * 1024 * 1024,
            tr!("Subtitle file exceeds 8 MiB.")
        );
        let mut result = Self::parse(&contents);
        ensure!(
            !result.cues.is_empty(),
            tr!("No timed text found in this file.")
        );
        result.name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Ok(result)
    }
    fn parse(contents: &str) -> Self {
        let mut cues = Vec::new();
        let normalized = contents
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let mut lines = normalized.lines();
        while let Some(line) = lines.next() {
            let Some((from, to)) = line.split_once("-->") else {
                continue;
            };
            let (Some(start), Some(end)) = (timestamp(from), timestamp(to)) else {
                continue;
            };
            let mut text = String::new();
            for line in lines.by_ref() {
                if line.trim().is_empty() {
                    break;
                }
                if !text.is_empty() {
                    text.push('\n');
                }
                let mut tag = false;
                for ch in line.chars() {
                    match ch {
                        '<' => tag = true,
                        '>' => tag = false,
                        _ if !tag => text.push(ch),
                        _ => {}
                    }
                }
            }
            if end > start && !text.is_empty() {
                cues.push((
                    start,
                    end,
                    text.replace("&amp;", "&")
                        .replace("&lt;", "<")
                        .replace("&gt;", ">"),
                ));
            }
        }
        cues.sort_by_key(|cue| cue.0);
        Self {
            cues,
            name: String::new(),
        }
    }
    pub fn at(&self, position: f32) -> &str {
        let ms = (position * 1000.).round() as u64;
        let index = self.cues.partition_point(|cue| cue.0 <= ms);
        self.cues[..index]
            .iter()
            .rev()
            .take(8)
            .find(|cue| ms < cue.1)
            .map(|cue| cue.2.as_str())
            .unwrap_or("")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captions_follow_seeks_in_both_directions() {
        let text = Captions::parse(
            "\u{feff}WEBVTT\r\n\r\n00:01.000 --> 00:02.530 align:start\r\n<i>字幕</i>\r\n\r\n2\n00:00:04,300 --> 00:00:06,010\nTest\nagain\n",
        );
        assert_eq!(text.at(4.6), "Test\nagain");
        assert_eq!(text.at(1.9), "字幕");
        assert_eq!(text.at(2.53), "");
        assert_eq!(text.at(0.), "");
    }
}
