use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};
use wait_timeout::ChildExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Folder,
    Video,
    Audio,
    Image,
    File,
}

impl Kind {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Folder => tr!("Folder"),
            Self::Video => tr!("Video"),
            Self::Audio => tr!("Audio"),
            Self::Image => tr!("Image"),
            Self::File => tr!("File"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Image => "Image",
            Self::File => "File",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortBy {
    #[default]
    Name,
    Modified,
    Size,
    Type,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortOrder {
    pub by: SortBy,
    pub descending: bool,
}

impl SortOrder {
    pub fn compare(&self, a: &Entry, b: &Entry) -> Ordering {
        let folders = (a.kind != Kind::Folder).cmp(&(b.kind != Kind::Folder));
        if folders != Ordering::Equal {
            return folders;
        }
        let order = match self.by {
            SortBy::Name => self.direction(natural_name_cmp(&a.name, &b.name)),
            SortBy::Modified => self.compare_optional(a.modified, b.modified),
            SortBy::Size => self.compare_optional(a.bytes, b.bytes),
            SortBy::Type => self.direction(a.kind.label().cmp(b.kind.label())),
        };
        order
            .then_with(|| natural_name_cmp(&a.name, &b.name))
            .then_with(|| a.id.cmp(&b.id))
    }

    fn direction(&self, order: Ordering) -> Ordering {
        if self.descending {
            order.reverse()
        } else {
            order
        }
    }

    fn compare_optional<T: Ord>(&self, a: Option<T>, b: Option<T>) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) => self.direction(a.cmp(&b)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
}

fn natural_name_cmp(a: &str, b: &str) -> Ordering {
    let a = a.to_lowercase();
    let b = b.to_lowercase();
    let (mut a, mut b) = (a.as_str(), b.as_str());
    loop {
        let (Some(left), Some(right)) = (a.chars().next(), b.chars().next()) else {
            return a.len().cmp(&b.len());
        };
        if left.is_ascii_digit() && right.is_ascii_digit() {
            let left_len = a.bytes().take_while(u8::is_ascii_digit).count();
            let right_len = b.bytes().take_while(u8::is_ascii_digit).count();
            let left_digits = a[..left_len].trim_start_matches('0');
            let right_digits = b[..right_len].trim_start_matches('0');
            let order = left_digits
                .len()
                .cmp(&right_digits.len())
                .then_with(|| left_digits.cmp(right_digits));
            if order != Ordering::Equal {
                return order;
            }
            a = &a[left_len..];
            b = &b[right_len..];
        } else {
            let order = left.cmp(&right);
            if order != Ordering::Equal {
                return order;
            }
            a = &a[left.len_utf8()..];
            b = &b[right.len_utf8()..];
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    pub size: String,
    pub bytes: Option<u64>,
    pub modified: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<i64>,
    pub starred: bool,
    #[serde(default)]
    pub seconds: u64,
    #[serde(default)]
    pub height: u64,
}

impl Entry {
    pub fn display_name(&self) -> &str {
        if self.id.is_empty() && self.kind == Kind::Folder {
            tr!("My Drive")
        } else {
            &self.name
        }
    }

    pub fn root() -> Self {
        Self {
            id: String::new(),
            name: "My Drive".into(),
            kind: Kind::Folder,
            revision: String::new(),
            content_hash: None,
            size: String::new(),
            bytes: None,
            modified: None,
            created: None,
            starred: false,
            seconds: 0,
            height: 0,
        }
    }

    pub fn modified_label(&self) -> String {
        self.modified
            .and_then(|seconds| gio::glib::DateTime::from_unix_local(seconds).ok())
            .and_then(|date| date.format("%Y-%m-%d").ok())
            .map(|date| date.to_string())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub next: String,
}

pub struct Sources {
    pub stream: Option<Url>,
    pub original: Option<Url>,
    pub resolution: String,
}

pub(crate) const CLIENT_LABEL: &str = if cfg!(target_os = "linux") {
    "PikPak Rust for Ubuntu"
} else if cfg!(windows) {
    "PikPak Rust for Windows"
} else {
    "PikPak Rust for macOS"
};

#[derive(Clone)]
pub struct Cloud {
    pub(crate) binary: OsString,
    pub(crate) profile: PathBuf,
}

#[derive(Debug)]
pub(crate) struct CliUnavailable(std::io::ErrorKind);

impl std::fmt::Display for CliUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            std::io::ErrorKind::NotFound => f.write_str(tr!("The official PikPak CLI was not found on this computer.")),
            std::io::ErrorKind::PermissionDenied => f.write_str(tr!("The selected PikPak CLI does not have permission to run.")),
            _ => f.write_str(tr!("Could not start the official PikPak CLI. Check that you installed the correct version.")),
        }
    }
}

impl std::error::Error for CliUnavailable {}

type TransferMonitor<'a> = (
    &'a crate::operations::TransferControl,
    &'a dyn Fn(u64, Option<u64>),
);

impl Cloud {
    pub fn new(profile: PathBuf, selected: Option<&Path>) -> Self {
        let binary = Self::resolve_binary(
            std::env::var_os("PIKPAK_MEDIA_CLI"),
            selected,
            crate::runtime::Bundle::cli_path().as_deref(),
            &home(),
        );
        Self { binary, profile }
    }

    fn resolve_binary(
        override_path: Option<OsString>,
        selected: Option<&Path>,
        bundled: Option<&Path>,
        home: &Path,
    ) -> OsString {
        if let Some(path) = override_path {
            return path;
        }
        let local = home.join(if cfg!(windows) {
            ".pikpak/pikpak.exe"
        } else {
            ".local/bin/pikpak"
        });
        [selected, bundled, Some(&local)]
            .into_iter()
            .flatten()
            .find(|path| path.is_absolute() && path.is_file())
            .map(OsString::from)
            .unwrap_or_else(|| "pikpak".into())
    }

    // A working system installation must not conceal a broken package.
    pub(crate) fn check_bundled_cli(path: &Path) -> Result<()> {
        anyhow::ensure!(
            path.is_absolute() && path.is_file() && !path.is_symlink(),
            "Missing bundled PikPak CLI. Reinstall the complete package."
        );
        let temp = tempfile::tempdir()?;
        let cli = Self {
            binary: path.into(),
            profile: temp.path().join("profile"),
        };
        let lock: Value = serde_json::from_str(include_str!("../packaging/pikpak-cli.json"))?;
        let expected = lock["version"]
            .as_str()
            .context("Missing pinned CLI version")?;
        let version = cli.execute(&["version".into()], Duration::from_secs(10), false)?;
        anyhow::ensure!(
            std::str::from_utf8(&version)?.trim() == format!("pikpak version v{expected}"),
            "Unexpected bundled PikPak CLI version"
        );
        let status: Value = cli.json(vec!["auth".into(), "status".into()])?;
        anyhow::ensure!(
            status["logged_in"] == false,
            "The bundled PikPak CLI did not return a signed-out status in an empty profile"
        );
        Ok(())
    }

    pub(crate) fn execute(
        &self,
        args: &[String],
        timeout: Duration,
        format: bool,
    ) -> Result<Vec<u8>> {
        self.execute_until(args, timeout, format, None)
    }

    fn execute_until(
        &self,
        args: &[String],
        timeout: Duration,
        format: bool,
        cancelled: Option<&dyn Fn() -> bool>,
    ) -> Result<Vec<u8>> {
        self.execute_monitored(args, timeout, format, cancelled, None)
    }

    pub(crate) fn execute_transfer(
        &self,
        args: &[String],
        control: &crate::operations::TransferControl,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<Vec<u8>> {
        self.execute_monitored(
            args,
            Duration::from_secs(24 * 3600),
            true,
            None,
            Some((control, progress)),
        )
    }

    fn execute_monitored(
        &self,
        args: &[String],
        timeout: Duration,
        format: bool,
        cancelled: Option<&dyn Fn() -> bool>,
        transfer: Option<TransferMonitor<'_>>,
    ) -> Result<Vec<u8>> {
        if let Some((control, _)) = transfer {
            control.checkpoint()?;
        }
        crate::platform::directory()
            .recursive(true)
            .create(&self.profile)?;
        let mut command = crate::platform::background_process(&self.binary);
        if format {
            command.args(["-F", "json"]);
        }
        let mut child = command
            .args(args)
            .env("PIKPAK_DIR", &self.profile)
            .env("PIKPAK_NO_LOG", "1")
            .env("PIKPAK_NO_UPDATE_NOTIFIER", "1")
            .env_remove("PIKPAK_TOKEN")
            .env_remove("PIKPAK_CREDENTIALS")
            .env_remove("PIKPAK_PAT_PATH")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| CliUnavailable(error.kind()))?;

        let (sender, receiver) = std::sync::mpsc::channel();
        let stdout = collect_progress(child.stdout.take().unwrap(), sender.clone());
        let stderr = collect_progress(child.stderr.take().unwrap(), sender);
        // Navigation cancels previews. Transfers have separate explicit controls.
        let mut deadline = Instant::now() + timeout;
        let mut paused = false;
        let mut reported = (0, None);
        let status = loop {
            if let Some((control, progress)) = transfer {
                if control.cancelled() {
                    let _ = child.kill();
                    let _ = child.wait();
                    bail!(tr!("Transfer cancelled."));
                }
                let should_pause = control.paused();
                if should_pause != paused {
                    if let Err(error) =
                        crate::operations::transfer::pause_process(&child, should_pause)
                    {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(error);
                    }
                    paused = should_pause;
                }
                if paused {
                    let interval = Duration::from_millis(80);
                    thread::sleep(interval);
                    deadline += interval;
                    continue;
                }
                for observation in receiver.try_iter() {
                    reported = observation;
                }
                progress(reported.0, reported.1);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let stop = cancelled.is_some_and(|check| check());
            if stop || remaining.is_zero() {
                let _ = child.kill();
                let _ = child.wait();
                if stop {
                    bail!(tr!("Preview cancelled"));
                }
                bail!(tr!("PikPak did not respond in time. Try again."));
            }
            let interval = if cancelled.is_some() || transfer.is_some() {
                remaining.min(Duration::from_millis(80))
            } else {
                remaining
            };
            match child.wait_timeout(interval) {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error.into());
                }
            }
        };
        let stdout = stdout.join().unwrap_or_default();
        let stderr = stderr.join().unwrap_or_default();
        if let Some((control, progress)) = transfer {
            control.checkpoint()?;
            for observation in receiver.try_iter() {
                reported = observation;
            }
            progress(reported.0, reported.1);
        }
        if !status.success() {
            let error = [&stdout, &stderr].into_iter().find_map(|bytes| {
                crate::operations::transfer::json_result(bytes)
                    .and_then(|v| v.get("error").cloned())
            });
            let structured_code = error
                .as_ref()
                .and_then(|v| v["code"].as_str())
                .unwrap_or("");
            let human_code = String::from_utf8_lossy(&stderr)
                .lines()
                .find_map(|line| line.trim().strip_prefix("Code: ").map(str::to_owned))
                .unwrap_or_default();
            let code = if structured_code.is_empty() {
                human_code.as_str()
            } else {
                structured_code
            };
            let status_code = error.as_ref().and_then(|v| v["status"].as_u64());
            match code {
                "CONNECTED_APPS_QUOTA_EXCEEDED" => bail!(tr!(
                    "Connected Apps quota reached. Transfers may be slowed or blocked. Check Account for quota limits."
                )),
                "TRANSFER_QUOTA_EXCEEDED" => bail!(tr!(
                    "PikPak transfer quota reached. Check your transfer limits before retrying."
                )),
                "TASK_DAILY_CREATE_LIMIT" | "DAILY_CREATE_LIMIT_FREE" => {
                    bail!(tr!(
                        "Daily cloud download limit reached. Try again after the daily reset."
                    ))
                }
                "FILE_SPACE_NOT_ENOUGH" => {
                    bail!(tr!("Your PikPak drive does not have enough free space."))
                }
                "TOO_MANY_REQUESTS" | "RATE_LIMITED" => {
                    bail!(tr!(
                        "PikPak is rate limiting requests. Wait before retrying."
                    ))
                }
                _ if status_code == Some(429) => {
                    bail!(tr!(
                        "PikPak is rate limiting requests. Wait before retrying."
                    ))
                }
                _ => {}
            }
            if matches!(
                code,
                "ACCESS_DENIED" | "PERMISSION_DENIED" | "INSUFFICIENT_SCOPE"
            ) || status_code == Some(403)
            {
                return Err(crate::operations::PermissionRequired.into());
            }
            match code {
                "UNAUTHENTICATED" | "UNAUTHORIZED" | "TOKEN_EXPIRED" | "TOKEN_REFRESH_FAILED" => {
                    bail!(tr!("Sign in to access your PikPak drive."))
                }
                "FILE_NOT_FOUND" | "INVALID_FILE_ID" | "INVALID_PARENT_ID" => {
                    bail!(tr!(
                        "This item or destination is no longer available. Refresh and try again."
                    ))
                }
                "FILE_INVALID_FILE_FILTERS" => {
                    bail!(tr!(
                        "PikPak search is unavailable. You can still browse folders."
                    ))
                }
                _ => bail!(tr!(
                    "PikPak could not complete this request. Check your connection and try again."
                )),
            }
        }
        Ok(stdout)
    }

    pub(crate) fn json<T: for<'de> Deserialize<'de>>(&self, args: Vec<String>) -> Result<T> {
        let bytes = self.execute(&args, Duration::from_secs(25), true)?;
        serde_json::from_slice(&bytes).context(tr!("PikPak returned an unexpected response"))
    }

    pub fn account(&self) -> Result<Option<String>> {
        let data: Value = self.json(vec!["auth".into(), "status".into()])?;
        if data["logged_in"].as_bool() != Some(true) {
            return Ok(None);
        }
        let id = data["user_id"].as_str().filter(|id| !id.is_empty());
        Ok(id.map(str::to_owned))
    }

    pub fn login(&self) -> Result<()> {
        let args = [
            "auth",
            "login",
            "--method",
            "browser",
            "--label",
            CLIENT_LABEL,
            "--scope",
            "files:read",
        ];
        self.execute(&args.map(String::from), Duration::from_secs(360), false)?;
        Ok(())
    }

    pub fn logout(&self) -> Result<()> {
        self.execute(
            &["auth".into(), "logout".into()],
            Duration::from_secs(15),
            false,
        )?;
        Ok(())
    }

    pub fn list(
        &self,
        folder: &str,
        query: &str,
        cursor: &str,
        folders_only: bool,
        limit: usize,
    ) -> Result<Page> {
        let mut args = vec![
            if query.is_empty() { "ls" } else { "search" }.into(),
            "--raw".into(),
            format!("--limit={limit}"),
        ];
        if query.is_empty() {
            args.push(format!("--parent={folder}"));
        }
        if folders_only {
            args.push("--type=folder".into());
        }
        if !cursor.is_empty() {
            args.push(format!("--token={cursor}"));
        }
        if !query.is_empty() {
            args.extend(["--".into(), query.into()]);
        }
        let data: RawPage = self.json(args)?;
        if !cursor.is_empty() && data.next_page_token.as_deref() == Some(cursor) {
            bail!(tr!(
                "PikPak repeated a listing page. Refresh and try again."
            ));
        }
        Ok(normalize(data, cursor, query.is_empty()))
    }

    pub fn search_scoped(
        &self,
        query: &str,
        parent: Option<&str>,
        kind: i32,
        cursor: &str,
    ) -> Result<Page> {
        let mut args = vec!["search".into(), "--raw".into(), "--limit=100".into()];
        if let Some(folder) = parent.filter(|id| !id.is_empty()) {
            args.push(format!("--parent={folder}"));
        }
        match kind {
            4 => args.push("--type=folder".into()),
            1..=3 | 5 => args.push("--type=file".into()),
            _ => {}
        }
        if !cursor.is_empty() {
            args.push(format!("--token={cursor}"));
        }
        args.extend(["--".into(), query.into()]);
        Ok(normalize(self.json(args)?, cursor, false))
    }

    pub fn parent_entry(&self, id: &str) -> Result<Entry> {
        let data: Value = self.json(vec!["get".into(), "--raw".into(), "--".into(), id.into()])?;
        match data["parent_id"].as_str() {
            Some("") => Ok(Entry::root()),
            Some(parent) => self.entry(parent),
            None => bail!(tr!("Folder information unavailable.")),
        }
    }
    pub fn entry(&self, id: &str) -> Result<Entry> {
        let item: RawEntry =
            self.json(vec!["get".into(), "--raw".into(), "--".into(), id.into()])?;
        Self::single_entry(item)
    }

    // The same metadata lookup also contains the named media renditions.
    // Never restore an old playhead against a replacement with the same ID.
    pub(crate) fn playback_metadata(
        &self,
        expected: &Entry,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value> {
        let args = [
            "get".into(),
            "--raw".into(),
            "--".into(),
            expected.id.clone(),
        ];
        let bytes = self.execute_until(&args, Duration::from_secs(25), true, Some(cancelled))?;
        let data: Value = serde_json::from_slice(&bytes)
            .context(tr!("PikPak returned an unexpected response"))?;
        let current = Self::single_entry(
            RawEntry::deserialize(&data).context(tr!("PikPak returned an unexpected response"))?,
        )?;
        anyhow::ensure!(
            current.id == expected.id && current.revision == expected.revision,
            tr!("The item changed. Refresh the folder and open it again.")
        );
        Ok(data)
    }

    fn single_entry(item: RawEntry) -> Result<Entry> {
        normalize(
            RawPage {
                files: Some(vec![item]),
                next_page_token: None,
            },
            "",
            false,
        )
        .entries
        .pop()
        .context(tr!("The file is no longer available."))
    }

    pub fn metadata_page(
        &self,
        folder: &str,
        cursor: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Page> {
        let mut args = vec![
            "ls".into(),
            "--raw".into(),
            "--limit=100".into(),
            format!("--parent={folder}"),
        ];
        if !cursor.is_empty() {
            args.push(format!("--token={cursor}"));
        }
        let bytes = self.execute_until(&args, Duration::from_secs(25), true, Some(cancelled))?;
        let batch: RawPage = serde_json::from_slice(&bytes)?;
        if !cursor.is_empty() && batch.next_page_token.as_deref() == Some(cursor) {
            bail!(tr!("PikPak repeated a listing page."));
        }
        Ok(normalize(batch, cursor, false))
    }

    pub(crate) fn transfer_page(
        &self,
        folder: &str,
        cursor: &str,
        control: &crate::operations::TransferControl,
    ) -> Result<Page> {
        let args = vec![
            "ls".into(),
            "--raw".into(),
            "--limit=100".into(),
            format!("--parent={folder}"),
            format!("--token={cursor}"),
        ];
        let bytes = self.execute_monitored(
            &args,
            Duration::from_secs(25),
            true,
            None,
            Some((control, &|_, _| {})),
        )?;
        let batch: RawPage = serde_json::from_slice(&bytes)?;
        if !cursor.is_empty() && batch.next_page_token.as_deref() == Some(cursor) {
            bail!(tr!(
                "PikPak repeated a listing page. Refresh and try again."
            ));
        }
        Ok(normalize(batch, cursor, true))
    }

    pub fn sources(&self, id: &str) -> Result<Sources> {
        self.read_sources(id, None)
    }

    pub fn preview_sources(&self, id: &str, cancelled: &dyn Fn() -> bool) -> Result<Sources> {
        self.read_sources(id, Some(cancelled))
    }

    pub(crate) fn read_sources(
        &self,
        id: &str,
        cancelled: Option<&dyn Fn() -> bool>,
    ) -> Result<Sources> {
        let args = [
            "get".into(),
            "--url-type=all".into(),
            "--".into(),
            id.into(),
        ];
        let bytes = self.execute_until(&args, Duration::from_secs(25), true, cancelled)?;
        let data: Value = serde_json::from_slice(&bytes)
            .context(tr!("PikPak returned an unexpected response"))?;
        let source = |name: &str| data[name].as_str().and_then(https_url);
        Ok(Sources {
            stream: source("play_url"),
            original: source("download_url"),
            resolution: data["play_resolution"].as_str().unwrap_or("").to_owned(),
        })
    }
}

fn collect_progress(
    mut stream: impl Read + Send + 'static,
    sender: std::sync::mpsc::Sender<(u64, Option<u64>)>,
) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut line = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let size = match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(size) => size,
            };
            // Keep draining after the capture limit so a verbose child cannot deadlock.
            let keep = size.min((16 * 1024 * 1024usize).saturating_sub(bytes.len()));
            bytes.extend_from_slice(&buffer[..keep]);
            for byte in &buffer[..size] {
                if matches!(byte, b'\n' | b'\r') {
                    if let Some(progress) = crate::operations::transfer::json_progress(&line) {
                        let _ = sender.send(progress);
                    }
                    line.clear();
                } else if line.len() < 64 * 1024 {
                    line.push(*byte);
                }
            }
        }
        if let Some(progress) = crate::operations::transfer::json_progress(&line) {
            let _ = sender.send(progress);
        }
        bytes
    })
}

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn xdg(variable: &str, default: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home().join(default))
}

pub fn https_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    (url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

#[derive(Deserialize)]
struct RawPage {
    files: Option<Vec<RawEntry>>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct RawEntry {
    id: String,
    name: String,
    kind: String,
    #[serde(default)]
    mime_type: Option<String>,
    #[serde(default)]
    hash: Option<String>,
    #[serde(default)]
    modified_time: Option<String>,
    #[serde(default)]
    created_time: Option<String>,
    #[serde(default)]
    size: Value,
    #[serde(default)]
    starred: bool,
    #[serde(default)]
    params: Value,
}

fn normalize(batch: RawPage, cursor: &str, sort: bool) -> Page {
    let mut entries: Vec<_> = batch
        .files
        .unwrap_or_default()
        .into_iter()
        .filter(|item| !item.id.is_empty() && !item.name.is_empty())
        .map(|item| {
            let kind = if matches!(item.kind.as_str(), "folder" | "drive#folder") {
                Kind::Folder
            } else {
                file_kind(item.mime_type.as_deref().unwrap_or(""), &item.name)
            };
            let bytes = item
                .size
                .as_u64()
                .or_else(|| item.size.as_str().and_then(|size| size.parse().ok()));
            let size = bytes
                .filter(|_| kind != Kind::Folder)
                .map(format_size)
                .unwrap_or_default();
            let modified = item
                .modified_time
                .as_deref()
                .and_then(|value| gio::glib::DateTime::from_iso8601(value, None).ok())
                .map(|date| date.to_unix());
            let created = item
                .created_time
                .as_deref()
                .and_then(|value| gio::glib::DateTime::from_iso8601(value, None).ok())
                .map(|date| date.to_unix());
            let revision = format!(
                "{}:{}:{}",
                item.hash.as_deref().unwrap_or_default(),
                item.modified_time.unwrap_or_default(),
                bytes.unwrap_or_default()
            );
            let metric = |key: &str| {
                item.params[key]
                    .as_u64()
                    .or_else(|| item.params[key].as_str()?.parse().ok())
                    .unwrap_or(0)
            };
            Entry {
                seconds: metric("duration"),
                height: metric("height"),
                id: item.id,
                name: item.name,
                kind,
                revision,
                content_hash: item.hash,
                size,
                bytes,
                modified,
                created,
                starred: item.starred,
            }
        })
        .collect();
    if sort {
        entries.sort_by(|a, b| SortOrder::default().compare(a, b));
    }
    let next = batch
        .next_page_token
        .filter(|value| value != cursor)
        .unwrap_or_default();
    Page { entries, next }
}

pub(crate) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    for unit in UNITS {
        if value < 1024.0 || unit == "TB" {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.0;
    }
    unreachable!()
}

pub(crate) fn file_kind(mime: &str, name: &str) -> Kind {
    let suffix = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if mime.starts_with("video/")
        || matches!(
            suffix.as_str(),
            "mkv"
                | "mp4"
                | "avi"
                | "mov"
                | "m4v"
                | "flv"
                | "mpeg"
                | "mpg"
                | "ts"
                | "m2ts"
                | "wmv"
                | "webm"
                | "rmvb"
                | "m3u8"
        )
    {
        Kind::Video
    } else if mime.starts_with("audio/")
        || matches!(
            suffix.as_str(),
            "mp3" | "wav" | "aac" | "flac" | "m4a" | "wma" | "opus" | "ogg"
        )
    {
        Kind::Audio
    } else if mime.starts_with("image/")
        || matches!(suffix.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif")
    {
        Kind::Image
    } else {
        Kind::File
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_lookup_prefers_explicit_choices_then_the_private_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let local = home.join(if cfg!(windows) {
            ".pikpak/pikpak.exe"
        } else {
            ".local/bin/pikpak"
        });
        let bundled = home.join("PikPak Rust/private CLI");
        let selected = home.join("custom CLI");
        let lookup =
            |override_path, path| Cloud::resolve_binary(override_path, path, Some(&bundled), home);
        assert_eq!(lookup(None, None), "pikpak");
        for file in [&local, &bundled, &selected] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"fixture").unwrap();
            let path = (file == &selected).then_some(selected.as_path());
            assert_eq!(lookup(None, path), file.as_os_str());
        }
        assert_eq!(lookup(None, Some(Path::new("relative"))), bundled);
        assert_eq!(lookup(Some("override".into()), Some(&selected)), "override");
        std::fs::remove_file(&selected).unwrap();
        assert_eq!(lookup(None, Some(&selected)), bundled);
    }

    #[test]
    fn bundle_check_cannot_fall_back_to_an_external_cli() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(Cloud::check_bundled_cli(&tmp.path().join("missing")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn obsolete_preview_can_interrupt_an_in_flight_cli_wait() {
        let cloud = Cloud {
            binary: "/bin/sh".into(),
            profile: std::env::temp_dir(),
        };
        let checked = std::cell::Cell::new(false);
        let error = cloud
            .execute_until(
                &["-c".into(), "exec sleep 5".into()],
                Duration::from_secs(3),
                false,
                Some(&|| checked.replace(true)),
            )
            .unwrap_err();
        assert_eq!(error.to_string(), "Preview cancelled");
    }

    fn entry(id: &str, name: &str, kind: Kind, bytes: Option<u64>, modified: Option<i64>) -> Entry {
        Entry {
            id: id.into(),
            name: name.into(),
            kind,
            revision: String::new(),
            content_hash: None,
            size: bytes.map(format_size).unwrap_or_default(),
            bytes,
            modified,
            created: None,
            starred: false,
            seconds: 0,
            height: 0,
        }
    }

    fn sorted_ids(entries: &[Entry], order: SortOrder) -> Vec<String> {
        let mut entries = entries.to_vec();
        entries.sort_by(|a, b| order.compare(a, b));
        entries.into_iter().map(|entry| entry.id).collect()
    }

    #[test]
    fn creation_dates_are_service_metadata_and_survive_old_snapshots() {
        let page = normalize(
            serde_json::from_value(serde_json::json!({"files": [
                {"id":"old","name":"Old","kind":"file","created_time":"1970-01-01T08:00:00+08:00","modified_time":"2026-12-01T00:00:00Z"},
                {"id":"unknown","name":"Unknown","kind":"file","modified_time":"2026-12-01T00:00:00Z"},
                {"id":"invalid","name":"Invalid","kind":"file","created_time":"not-a-date"}
            ]})).unwrap(),
            "",
            false,
        );
        assert_eq!(page.entries[0].created, Some(0));
        assert_ne!(page.entries[0].created, page.entries[0].modified);
        assert_eq!(page.entries[1].created, None);
        assert_eq!(page.entries[2].created, None);
        let mut old = serde_json::to_value(&page.entries[0]).unwrap();
        old.as_object_mut().unwrap().remove("created");
        assert_eq!(serde_json::from_value::<Entry>(old).unwrap().created, None);
    }

    #[test]
    fn folders_stay_first_for_every_sort_and_direction() {
        let entries = [
            entry("file", "A", Kind::Audio, Some(0), Some(0)),
            entry("folder", "Z", Kind::Folder, Some(u64::MAX), Some(i64::MAX)),
        ];
        for by in [SortBy::Name, SortBy::Modified, SortBy::Size, SortBy::Type] {
            for descending in [false, true] {
                assert_eq!(
                    sorted_ids(&entries, SortOrder { by, descending }),
                    ["folder", "file"],
                    "{by:?}, descending={descending}"
                );
            }
        }
    }

    #[test]
    fn names_sort_naturally_with_unicode_and_multiple_numeric_runs() {
        let entries = [
            entry("unicode10", "Älbum 10", Kind::File, None, None),
            entry("second10", "Episode 0002-Part 10", Kind::File, None, None),
            entry("unicode2", "älbum 2", Kind::File, None, None),
            entry("first10", "episode 10-Part 1", Kind::File, None, None),
            entry("second2", "episode 2-part 2", Kind::File, None, None),
            entry("cjk10", "文件10", Kind::File, None, None),
            entry("cjk2", "文件2", Kind::File, None, None),
            entry("expanded10", "i\u{0307} 10", Kind::File, None, None),
            entry("expanded2", "İ 2", Kind::File, None, None),
        ];
        assert_eq!(
            sorted_ids(&entries, SortOrder::default()),
            [
                "second2",
                "second10",
                "first10",
                "expanded2",
                "expanded10",
                "unicode2",
                "unicode10",
                "cjk2",
                "cjk10",
            ]
        );
    }

    #[test]
    fn natural_numbers_do_not_overflow() {
        let entries = [
            entry(
                "larger",
                &format!("Episode 1{}", "0".repeat(512)),
                Kind::Video,
                None,
                None,
            ),
            entry(
                "smaller",
                &format!("Episode {}", "9".repeat(512)),
                Kind::Video,
                None,
                None,
            ),
            entry(
                "zeros",
                &format!("Episode {}2", "0".repeat(512)),
                Kind::Video,
                None,
                None,
            ),
        ];
        assert_eq!(
            sorted_ids(&entries, SortOrder::default()),
            ["zeros", "smaller", "larger"]
        );
    }

    #[test]
    fn missing_metadata_stays_last_in_both_directions() {
        let entries = [
            entry("unknown", "A", Kind::File, None, None),
            entry("smaller", "Z", Kind::File, Some(2), Some(-1)),
            entry("larger", "B", Kind::File, Some(10), Some(1)),
        ];
        for by in [SortBy::Size, SortBy::Modified] {
            assert_eq!(
                sorted_ids(
                    &entries,
                    SortOrder {
                        by,
                        descending: false
                    }
                ),
                ["smaller", "larger", "unknown"]
            );
            assert_eq!(
                sorted_ids(
                    &entries,
                    SortOrder {
                        by,
                        descending: true
                    }
                ),
                ["larger", "smaller", "unknown"]
            );
        }
    }

    #[test]
    fn metadata_ties_use_natural_name_then_id() {
        let entries = [
            entry("b", "Episode 02", Kind::File, Some(1), Some(1)),
            entry("ten", "episode 10", Kind::File, Some(1), Some(1)),
            entry("a", "EPISODE 2", Kind::File, Some(1), Some(1)),
        ];
        for by in [SortBy::Size, SortBy::Modified, SortBy::Type] {
            for descending in [false, true] {
                assert_eq!(
                    sorted_ids(&entries, SortOrder { by, descending }),
                    ["a", "b", "ten"]
                );
            }
        }
        assert_eq!(
            sorted_ids(&entries, SortOrder::default()),
            ["a", "b", "ten"]
        );
        assert_eq!(
            sorted_ids(
                &entries,
                SortOrder {
                    by: SortBy::Name,
                    descending: true
                }
            ),
            ["ten", "a", "b"]
        );
    }

    #[test]
    fn types_sort_by_the_displayed_kind_label() {
        let entries = [
            entry("video", "A.mp4", Kind::Video, None, None),
            entry("image", "B.png", Kind::Image, None, None),
            entry("folder", "Z", Kind::Folder, None, None),
            entry("audio", "C.mp3", Kind::Audio, None, None),
            entry("file", "D.txt", Kind::File, None, None),
        ];
        assert_eq!(
            sorted_ids(
                &entries,
                SortOrder {
                    by: SortBy::Type,
                    descending: false
                }
            ),
            ["folder", "audio", "file", "image", "video"]
        );
        assert_eq!(
            sorted_ids(
                &entries,
                SortOrder {
                    by: SortBy::Type,
                    descending: true
                }
            ),
            ["folder", "video", "image", "file", "audio"]
        );
    }

    #[test]
    fn raw_metadata_parses_numeric_sizes_and_rfc3339_offsets() {
        let raw = serde_json::from_str(
            r#"{"files":[
                {"id":"east","name":"East","kind":"file","size":"2","modified_time":"1970-01-01T08:00:00+08:00"},
                {"id":"west","name":"West","kind":"file","size":10,"modified_time":"1969-12-31T19:00:00-05:00"},
                {"id":"fraction","name":"Fraction","kind":"file","modified_time":"1969-12-31T23:59:59.999Z"},
                {"id":"invalid","name":"Invalid","kind":"file","size":"bad","modified_time":"not-a-date"},
                {"id":"overflow","name":"Overflow","kind":"file","size":"18446744073709551616","modified_time":"1970-01-01T00:00:00"},
                {"id":"missing","name":"Missing","kind":"file"}
            ]}"#,
        ).unwrap();
        let page = normalize(raw, "", false);
        assert_eq!(page.entries[0].bytes, Some(2));
        assert_eq!(page.entries[0].modified, Some(0));
        assert_eq!(page.entries[0].size, "2 B");
        assert_eq!(page.entries[1].bytes, Some(10));
        assert_eq!(page.entries[1].modified, Some(0));
        assert_eq!(page.entries[2].modified, Some(-1));
        for entry in &page.entries[3..] {
            assert_eq!(entry.bytes, None);
            assert_eq!(entry.modified, None);
            assert_eq!(entry.modified_label(), "");
        }
        assert!(
            page.entries[0]
                .revision
                .contains("1970-01-01T08:00:00+08:00")
        );
    }

    #[test]
    fn raw_cloud_page_preserves_non_media_files_and_stable_folder_order() {
        let raw = serde_json::from_str(
            r#"{
            "files":[
                {"id":"x","name":"notes.txt","kind":"drive#file","size":"123"},
                {"id":"y","name":"01.MKV","kind":"drive#file","size":"4096","hash":"revision","starred":true},
                {"id":"z","name":"Trips","kind":"drive#folder"}],
            "next_page_token":"next"
        }"#,
        )
        .unwrap();
        let page = normalize(raw, "next", true);
        assert_eq!(
            page.entries
                .iter()
                .map(|entry| entry.kind)
                .collect::<Vec<_>>(),
            [Kind::Folder, Kind::Video, Kind::File]
        );
        assert_eq!(page.entries[1].size, "4.0 KB");
        assert!(page.entries[1].starred);
        assert!(!page.entries[0].starred);
        assert!(page.next.is_empty());
    }
}
