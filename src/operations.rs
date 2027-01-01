pub mod extras;
pub(crate) mod transfer;
use crate::cloud::{Cloud, Entry, Kind, https_url};
use anyhow::{Context, Result, anyhow, bail, ensure};
use reqwest::Url;
use serde_json::Value;
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
pub use transfer::TransferControl;

#[derive(Clone)]
pub enum Action {
    CreateFolder {
        parent: String,
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Move {
        ids: Vec<String>,
        parent: String,
    },
    Copy {
        ids: Vec<String>,
        parent: String,
    },
    Star {
        id: String,
        enabled: bool,
    },
    Trash(Vec<String>),
    Restore(Vec<String>),
    AddTask {
        url: String,
        parent: String,
    },
    CancelTask(String),
    CancelTasks(Vec<String>),
    CreateShare {
        ids: Vec<String>,
        days: i32,
        protected: bool,
    },
    RevokeShare(String),
    SaveShare {
        link: String,
        password: String,
        parent: String,
    },
    Upload {
        path: PathBuf,
        parent: String,
    },
    Download {
        item: Entry,
        directory: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Tasks,
    Trash,
    Shares,
}

pub struct Record {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub progress: Option<f32>,
    pub running: bool,
}

pub struct Records {
    pub rows: Vec<Record>,
    pub next: String,
}

#[derive(Debug)]
pub struct PermissionRequired;

impl fmt::Display for PermissionRequired {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(tr!("PikPak needs permission to manage files, cloud downloads, and shares. Authorize management to continue."))
    }
}

impl std::error::Error for PermissionRequired {}

struct DownloadState<'a> {
    seen: HashSet<String>,
    count: usize,
    transferred: u64,
    control: &'a TransferControl,
    progress: &'a dyn Fn(u64),
}

impl Cloud {
    pub fn authorize_management(&self) -> Result<()> {
        self.execute(
            &[
                "auth".into(),
                "login".into(),
                "--method=browser".into(),
                "--force".into(),
                format!("--label={}", crate::cloud::CLIENT_LABEL),
                "--scope=files:read,files:write,files:manage,cloud_download,share".into(),
            ],
            Duration::from_secs(360),
            false,
        )?;
        Ok(())
    }

    pub fn account_summary(&self) -> Result<String> {
        let data: Value = self.json(vec!["auth".into(), "status".into()])?;
        if data["logged_in"].as_bool() != Some(true) {
            return Ok(tr!("Signed out").into());
        }
        let name = text(&data["name"]);
        let name = if name.is_empty() {
            tr!("PikPak account").into()
        } else {
            name
        };
        let vip = &data["vip"];
        let vip_label = [text(&vip["type"]), text(&vip["status"])];
        let vip_label = vip_label
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| crate::i18n::service_label(s))
            .collect::<Vec<_>>()
            .join(" · ");
        let vip_label = if vip_label.is_empty() {
            tr!("VIP status unavailable").into()
        } else {
            vip_label
        };
        let storage = &data["storage"];
        let used = storage_label(&storage["used"]);
        let total = if storage["is_unlimited"].as_bool() == Some(true) {
            tr!("unlimited").into()
        } else {
            storage_label(&storage["total"])
        };
        let mut summary = tr!(
            "{}\n{}\nStorage: {} used of {}",
            name,
            vip_label,
            used,
            total
        );
        if !storage["in_trash"].is_null() {
            summary.push_str(&tr!(
                "\nIn recycle bin: {}",
                storage_label(&storage["in_trash"])
            ));
        }
        if let Some(expiry) = vip["expire_time"].as_str().and_then(|s| s.get(..10))
            && expiry.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        {
            summary.push_str(&tr!("\nMembership expires: {}", expiry));
        }
        Ok(summary)
    }

    #[cfg(test)]
    pub fn records(&self, section: Section, cursor: &str) -> Result<Records> {
        self.records_filtered(section, cursor, None)
    }

    pub fn records_filtered(
        &self,
        section: Section,
        cursor: &str,
        phase: Option<&str>,
    ) -> Result<Records> {
        let command = match section {
            Section::Tasks => "task",
            Section::Trash => "trash",
            Section::Shares => "share",
        };
        let mut args = vec![
            command.into(),
            "ls".into(),
            "--limit=100".into(),
            format!("--token={cursor}"),
        ];
        if let Some(phase) = phase {
            ensure!(
                section == Section::Tasks
                    && matches!(phase, "pending" | "running" | "error" | "complete"),
                tr!("Choose a valid task phase.")
            );
            args.push(format!("--phase={phase}"));
        }
        let data: Value = self.json(args)?;
        normalize_records(section, &data, cursor)
    }

    pub fn perform(&self, action: Action) -> Result<String> {
        let (args, status) = match action {
            Action::CreateFolder { parent, name } => {
                cloud_name(&name)?;
                (
                    vec![
                        "mkdir".into(),
                        format!("--parent={parent}"),
                        "--".into(),
                        name,
                    ],
                    tr!("Folder created."),
                )
            }
            Action::Rename { id, name } => {
                identifier(&id)?;
                cloud_name(&name)?;
                (
                    vec!["rename".into(), "--".into(), id, name],
                    tr!("Item renamed."),
                )
            }
            Action::Move { ids, parent } => return self.relocate(ids, parent, false),
            Action::Copy { ids, parent } => return self.relocate(ids, parent, true),
            Action::Star { id, enabled } => {
                identifier(&id)?;
                (
                    vec![
                        if enabled { "star" } else { "unstar" }.into(),
                        "--".into(),
                        id,
                    ],
                    if enabled {
                        tr!("Item starred.")
                    } else {
                        tr!("Star removed.")
                    },
                )
            }
            Action::Trash(ids) => (batch(&["rm"], ids)?, tr!("Items moved to the trash.")),
            Action::Restore(ids) => (
                batch(&["trash", "restore"], ids)?,
                tr!(
                    "Restoration requested. Refresh the original folder after PikPak finishes processing."
                ),
            ),
            Action::AddTask { url, parent } => {
                task_url(&url)?;
                (
                    vec![
                        "task".into(),
                        "add".into(),
                        format!("--parent={parent}"),
                        "--".into(),
                        url,
                    ],
                    tr!("Cloud download added."),
                )
            }
            Action::CancelTasks(ids) => (
                batch(&["task", "rm"], ids)?,
                tr!("Cloud download tasks removed. Existing files were kept."),
            ),
            Action::CancelTask(id) => (
                batch(&["task", "rm"], vec![id])?,
                tr!("Cloud download task removed. Existing files were kept."),
            ),
            Action::CreateShare {
                ids,
                days,
                protected,
            } => {
                ensure!(
                    days == -1 || days > 0,
                    tr!("Choose a positive expiration in days, or -1 for no expiration.")
                );
                let mut args = vec![
                    "share".into(),
                    "create".into(),
                    format!("--expiration={days}"),
                ];
                if protected {
                    args.push("--random-password".into());
                }
                args.extend(batch(&[], ids)?);
                let bytes = self.execute(&args, Duration::from_secs(120), true)?;
                let data: Value = serde_json::from_slice(&bytes).map_err(|_| anyhow!(tr!("PikPak created the share but returned an unreadable response. Check My Shares before creating another.")))?;
                let url = data["share_url"]
                    .as_str()
                    .and_then(https_url)
                    .ok_or_else(|| {
                        anyhow!(tr!(
                            "PikPak created the share but returned no valid link. Check My Shares."
                        ))
                    })?;
                let code = text(&data["pass_code"]);
                if protected && code.is_empty() {
                    bail!(tr!(
                        "PikPak created the share but returned no password. Check My Shares."
                    ));
                }
                return Ok(if code.is_empty() {
                    url.to_string()
                } else {
                    tr!("{}\nPassword: {}", url, code)
                });
            }
            Action::RevokeShare(id) => (batch(&["share", "rm"], vec![id])?, tr!("Share revoked.")),
            Action::SaveShare {
                link,
                password,
                parent,
            } => {
                let id = share_id(&link)?;
                ensure!(
                    !password.chars().any(char::is_control),
                    tr!("The share password contains invalid characters.")
                );
                (
                    vec![
                        "share".into(),
                        "restore".into(),
                        format!("--password={password}"),
                        format!("--parent={parent}"),
                        "--".into(),
                        id,
                    ],
                    tr!(
                        "Saving the share was requested. Refresh the destination folder after PikPak finishes processing."
                    ),
                )
            }
            action @ Action::Upload { .. } => {
                self.transfer(&action, &TransferControl::default(), |_, _| {})?;
                return Ok(tr!(
                    "Upload submitted. Large files can take time to finish processing in PikPak."
                )
                .into());
            }
            action @ Action::Download { .. } => {
                let path = self
                    .transfer(&action, &TransferControl::default(), |_, _| {})?
                    .ok_or_else(|| anyhow!(tr!("The download destination is unavailable.")))?;
                return Ok(tr!("Downloaded to {}", path.display()));
            }
        };
        self.execute(&args, Duration::from_secs(120), true)?;
        Ok(status.into())
    }

    fn relocate(&self, ids: Vec<String>, parent: String, copy: bool) -> Result<String> {
        let mut args = batch(&[if copy { "cp" } else { "mv" }], ids)?;
        args.push(parent);
        self.execute(&args, Duration::from_secs(120), true)?;
        Ok(if copy {
            tr!("Copy requested.")
        } else {
            tr!("Move requested.")
        }
        .into())
    }

    pub fn transfer(
        &self,
        action: &Action,
        control: &TransferControl,
        progress: impl Fn(u64, Option<u64>) + Send + Sync,
    ) -> Result<Option<PathBuf>> {
        control.checkpoint()?;
        match action {
            Action::Upload { path, parent } => {
                let total = transfer::upload_size(path, 0, control)?;
                progress(0, Some(total));
                let checkpoint = self.profile.join("upload-checkpoints");
                crate::platform::directory()
                    .recursive(true)
                    .create(&checkpoint)?;
                let args = vec![
                    "upload".into(),
                    format!("--parent={parent}"),
                    format!("--checkpoint={}", checkpoint.display()),
                    "--".into(),
                    path.to_str()
                        .ok_or_else(|| anyhow!(tr!("The upload path must be valid UTF-8.")))?
                        .into(),
                ];
                let bytes = self.execute_transfer(&args, control, &|done, reported_total| {
                    progress(
                        done.min(total.saturating_sub(1)),
                        reported_total.or(Some(total)),
                    );
                })?;
                if let Some(data) = transfer::json_result(&bytes) {
                    ensure!(
                        number(&data["failed"]).unwrap_or(0.0) == 0.0,
                        tr!(
                            "Some files did not upload. Retry the same upload to resume from its checkpoints."
                        )
                    );
                }
                control.checkpoint()?;
                progress(total, Some(total));
                Ok(None)
            }
            Action::Download { item, directory } => self
                .download_tree(item, directory, control, &progress)
                .map(Some),
            _ => bail!(tr!("Choose an upload or download to transfer.")),
        }
    }

    fn download_tree(
        &self,
        item: &Entry,
        directory: &Path,
        control: &TransferControl,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<PathBuf> {
        identifier(&item.id)?;
        local_name(&item.name)?;
        let destination = crate::platform::Destination::open(directory)?;
        let destination_path = destination.path();
        let stage = Staging::create(destination_path)?;
        let output = stage.path.join("content");
        let total = if item.kind == Kind::Folder {
            None
        } else {
            item.bytes
        };
        progress(0, total);
        let report = |done| {
            progress(
                total.map_or(done, |size| done.min(size.saturating_sub(1))),
                total,
            );
        };
        let mut state = DownloadState {
            seen: HashSet::new(),
            count: 0,
            transferred: 0,
            control,
            progress: &report,
        };
        self.download_entry(item, &output, 0, &mut state)?;
        control.checkpoint()?;
        let name = publish(
            &output,
            destination_path,
            &item.name,
            item.kind == Kind::Folder,
        )?;
        // Resolve the pinned Linux descriptor before Destination closes its handle.
        let saved = fs::canonicalize(destination_path.join(name))?;
        progress(state.transferred, Some(state.transferred));
        Ok(saved)
    }

    fn download_entry(
        &self,
        item: &Entry,
        output: &Path,
        depth: usize,
        state: &mut DownloadState<'_>,
    ) -> Result<()> {
        state.control.checkpoint()?;
        ensure!(
            depth <= 128 && state.count < 100_000,
            tr!("This folder is too large or deeply nested to download in one operation.")
        );
        identifier(&item.id)?;
        local_name(&item.name)?;
        ensure!(
            state.seen.insert(item.id.clone()),
            tr!(
                "PikPak returned a repeated item while downloading. Refresh the folder and try again."
            )
        );
        state.count += 1;
        if item.kind != Kind::Folder {
            let parent = output
                .parent()
                .ok_or_else(|| anyhow!(tr!("Invalid download path.")))?;
            let transfer = Staging::create(parent)?;
            let downloaded = transfer.path.join("payload");
            let args = vec![
                "download".into(),
                "--parallel=1".into(),
                format!("--output={}", downloaded.display()),
                "--".into(),
                item.id.clone(),
            ];
            let base = state.transferred;
            self.execute_transfer(&args, state.control, &|reported, _| {
                // A single sequential connection avoids sparse parallel output sizes.
                // Completion is reported only after size validation and publication.
                let observed = [downloaded.clone(), downloaded.with_extension("part")]
                    .iter()
                    .filter_map(|path| fs::symlink_metadata(path).ok())
                    .filter(|meta| meta.is_file())
                    .map(|meta| meta.len())
                    .max()
                    .unwrap_or(0);
                let done = reported.max(observed);
                let done = item
                    .bytes
                    .map_or(done, |total| done.min(total.saturating_sub(1)));
                (state.progress)(base.saturating_add(done));
            })?;
            state.control.checkpoint()?;
            let metadata = fs::symlink_metadata(&downloaded)
                .context(tr!("PikPak did not produce the downloaded file"))?;
            ensure!(
                metadata.is_file(),
                tr!("PikPak did not produce a regular downloaded file.")
            );
            if let Some(bytes) = item.bytes {
                ensure!(
                    metadata.len() == bytes,
                    tr!("The downloaded file is incomplete. Retry the download.")
                );
            }
            let name = output
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| anyhow!(tr!("Invalid download filename.")))?;
            publish(&downloaded, parent, name, false)?;
            state.transferred = state.transferred.saturating_add(metadata.len());
            (state.progress)(state.transferred);
            return Ok(());
        }
        crate::platform::directory().create(output)?;
        let mut cursor = String::new();
        let mut cursors = HashSet::new();
        loop {
            state.control.checkpoint()?;
            let page = self.transfer_page(&item.id, &cursor, state.control)?;
            state.control.checkpoint()?;
            for child in page.entries {
                local_name(&child.name)?;
                let child_path = unused_child(output, &child.name, child.kind == Kind::Folder)?;
                self.download_entry(&child, &child_path, depth + 1, state)?;
            }
            if page.next.is_empty() {
                break;
            }
            ensure!(
                cursors.insert(page.next.clone()),
                tr!("PikPak repeated a folder page while downloading. Try again.")
            );
            cursor = page.next;
        }
        Ok(())
    }
}

fn identifier(id: &str) -> Result<()> {
    ensure!(
        !id.trim().is_empty() && !id.chars().any(char::is_control),
        tr!("Select a valid item first.")
    );
    Ok(())
}

fn cloud_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty() && name.len() <= 255 && !name.chars().any(char::is_control),
        tr!("Enter a name between 1 and 255 bytes without control characters.")
    );
    Ok(())
}

fn local_name(name: &str) -> Result<()> {
    cloud_name(name)?;
    #[cfg(windows)]
    crate::platform::validate_filename(name)?;
    ensure!(
        name != "." && name != ".." && !name.contains(['/', '\\']),
        tr!("A cloud item has a name that cannot be downloaded safely.")
    );
    Ok(())
}

fn batch(command: &[&str], ids: Vec<String>) -> Result<Vec<String>> {
    ensure!(!ids.is_empty(), tr!("Select at least one item first."));
    let mut args: Vec<String> = command.iter().map(|s| (*s).into()).collect();
    args.push("--".into());
    for id in ids {
        identifier(&id)?;
        args.push(id);
    }
    Ok(args)
}

pub(crate) fn incoming_magnet(value: &str) -> Result<String> {
    let link = value.trim();
    ensure!(
        link.len() <= 32 * 1024
            && link
                .get(..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("magnet:?")),
        tr!("Expected a magnet link.")
    );
    task_url(link)?;
    Ok(link.to_owned())
}

pub(crate) fn task_url(value: &str) -> Result<()> {
    ensure!(
        !value.chars().any(char::is_control),
        tr!("Enter a valid HTTP, HTTPS, or magnet link.")
    );
    let url = Url::parse(value)
        .map_err(|_| anyhow!(tr!("Enter a valid HTTP, HTTPS, or magnet link.")))?;
    let allowed = match url.scheme() {
        "http" | "https" => {
            url.host().is_some() && url.username().is_empty() && url.password().is_none()
        }
        "magnet" => url.host().is_none() && url.path().is_empty() && valid_topics(&url),
        _ => false,
    };
    ensure!(
        allowed,
        tr!("Enter a valid HTTP, HTTPS, or magnet link without embedded credentials.")
    );
    Ok(())
}

// A hybrid torrent can supply both v1 and v2 topics. Validate the decoded
// parameters but send the original link, including any tracker escaping.
fn valid_topics(url: &Url) -> bool {
    let mut supported = false;
    for (_, topic) in url.query_pairs().filter(|(key, _)| key == "xt") {
        let topic = topic.to_ascii_lowercase();
        let valid = if let Some(hash) = topic.strip_prefix("urn:btih:") {
            match hash.len() {
                40 => hash.bytes().all(|b| b.is_ascii_hexdigit()),
                32 => hash
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || matches!(b, b'2'..=b'7')),
                _ => false,
            }
        } else if let Some(hash) = topic.strip_prefix("urn:btmh:") {
            hash.len() == 68
                && hash.starts_with("1220")
                && hash.bytes().all(|b| b.is_ascii_hexdigit())
        } else {
            continue;
        };
        if !valid {
            return false;
        }
        supported = true;
    }
    supported
}

fn share_id(value: &str) -> Result<String> {
    let value = value.trim();
    let valid_id = |id: &str| {
        !id.is_empty()
            && id.len() <= 256
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    };
    if valid_id(value) {
        return Ok(value.into());
    }
    let url =
        https_url(value).ok_or_else(|| anyhow!(tr!("Enter a PikPak share link or share ID.")))?;
    let host = url.host_str().unwrap_or("");
    ensure!(
        host == "mypikpak.com" || host.ends_with(".mypikpak.com"),
        tr!("Enter a share link from mypikpak.com.")
    );
    let segments = url
        .path_segments()
        .map(|s| s.collect::<Vec<_>>())
        .unwrap_or_default();
    let id = match segments.as_slice() {
        ["s", id] | ["s", id, ""] => *id,
        _ => bail!(tr!(
            "Enter a PikPak link in the form https://mypikpak.com/s/shareID."
        )),
    };
    ensure!(
        valid_id(id),
        tr!("The share link contains an invalid share ID.")
    );
    Ok(id.into())
}

fn text(value: &Value) -> String {
    let raw = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    raw.chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(256)
        .collect()
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim_end_matches('%').parse().ok())
        .filter(|n| n.is_finite())
}

fn storage_label(value: &Value) -> String {
    if let Some(bytes) = value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<u64>().ok()))
    {
        let gib = bytes as f64 / 1024f64.powi(3);
        return format!("{gib:.1} GB");
    }
    let label = text(value);
    if label.is_empty() {
        "unknown".into()
    } else {
        label
    }
}

fn normalize_records(section: Section, data: &Value, cursor: &str) -> Result<Records> {
    let key = match section {
        Section::Tasks => "tasks",
        Section::Trash => "files",
        Section::Shares => "shares",
    };
    let empty = Vec::new();
    let items = match data.get(key) {
        Some(Value::Null) => &empty,
        Some(value) => value
            .as_array()
            .ok_or_else(|| anyhow!(tr!("PikPak returned an unexpected listing response.")))?,
        None => bail!(tr!("PikPak returned an unexpected listing response.")),
    };
    let mut rows = Vec::new();
    for item in items {
        let id = item[if section == Section::Shares {
            "share_id"
        } else {
            "id"
        }]
        .as_str()
        .unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let title = text(
            &item[if section == Section::Shares {
                "title"
            } else {
                "name"
            }],
        );
        let title = if title.is_empty() {
            tr!("Untitled item").into()
        } else {
            title
        };
        let status = text(&item["status"]);
        let running = section == Section::Tasks
            && matches!(status.to_ascii_lowercase().as_str(), "running" | "pending");
        let status = crate::i18n::service_label(&status).to_owned();
        let progress = (section == Section::Tasks)
            .then(|| number(&item["progress"]).map(|n| (n / 100.0).clamp(0.0, 1.0) as f32))
            .flatten();
        let detail = match section {
            Section::Tasks => [
                status,
                progress
                    .map(|p| format!("{:.0}%", p * 100.0))
                    .unwrap_or_default(),
                text(&item["size"]),
                text(&item["updated"]),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
            Section::Trash => {
                let kind = text(&item["kind"]);
                let mut parts = vec![
                    crate::i18n::service_label(&kind).to_owned(),
                    text(&item["size"]),
                ];
                let expires = text(&item["delete_time"]);
                if !expires.is_empty() {
                    parts.push(tr!("Scheduled deletion: {}", expires));
                }
                parts
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ")
            }
            Section::Shares => {
                let mut parts = vec![status];
                for (field, label) in [("files", tr!("files")), ("views", tr!("views"))] {
                    let value = text(&item[field]);
                    if !value.is_empty() {
                        parts.push(format!("{value} {label}"));
                    }
                }
                let expires = text(&item["expiration"]);
                if !expires.is_empty() {
                    parts.push(tr!("Expires: {}", expires));
                }
                parts
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ")
            }
        };
        rows.push(Record {
            id: id.into(),
            title,
            detail,
            progress,
            running,
        });
    }
    let next = data["next_page_token"]
        .as_str()
        .filter(|s| *s != cursor)
        .unwrap_or("")
        .to_owned();
    Ok(Records { rows, next })
}

struct Staging {
    path: PathBuf,
}

impl Staging {
    fn create(parent: &Path) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        for _ in 0..100 {
            let path = parent.join(format!(
                ".pikpak-download-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match crate::platform::directory().create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        bail!(tr!("Could not create a private download folder."))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn numbered_name(name: &str, index: usize, folder: bool) -> String {
    if index == 0 {
        return name.into();
    }
    let path = Path::new(name);
    if !folder && let (Some(stem), Some(extension)) = (path.file_stem(), path.extension()) {
        return format!(
            "{} ({index}).{}",
            stem.to_string_lossy(),
            extension.to_string_lossy()
        );
    }
    format!("{name} ({index})")
}

fn unused_child(parent: &Path, name: &str, folder: bool) -> Result<PathBuf> {
    for index in 0..10_000 {
        let path = parent.join(numbered_name(name, index, folder));
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(path),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
    }
    bail!(tr!("Too many items have the same name."))
}

fn publish(source: &Path, parent: &Path, name: &str, folder: bool) -> Result<String> {
    for index in 0..10_000 {
        let name = numbered_name(name, index, folder);
        match crate::platform::rename_exclusive(source, &parent.join(&name)) {
            Ok(()) => return Ok(name),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(error).context(tr!(
                    "Could not finish the download without replacing existing data"
                ));
            }
        }
    }
    bail!(tr!("Too many existing downloads have the same name."))
}

// These tests drive the Linux Bash fixture, which uses flock and Unix paths.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::symlink;

    #[test]
    fn filtered_tasks_and_batch_removal_keep_files_and_argument_boundaries() {
        let fake = Fake::new(json!({"task ls":{"tasks":[]}}));
        for phase in ["pending", "running", "error", "complete"] {
            fake.cloud
                .records_filtered(Section::Tasks, "page", Some(phase))
                .unwrap();
            assert_eq!(
                fake.calls().last().unwrap().last().unwrap(),
                &format!("--phase={phase}")
            );
        }
        fake.cloud
            .perform(Action::CancelTasks(vec![
                "one".into(),
                "--delete-files".into(),
            ]))
            .unwrap();
        assert_eq!(
            fake.calls().last().unwrap(),
            &["task", "rm", "--", "one", "--delete-files"]
        );
        let before = fake.calls().len();
        assert!(
            fake.cloud
                .records_filtered(Section::Tasks, "", Some("invalid"))
                .is_err()
        );
        assert!(fake.cloud.perform(Action::CancelTasks(vec![])).is_err());
        assert_eq!(fake.calls().len(), before);
    }

    #[test]
    fn batch_restore_uses_one_command_and_preserves_argument_boundaries() {
        let fake = Fake::new(json!({}));
        fake.cloud
            .perform(Action::Restore(vec!["first".into(), "--second".into()]))
            .unwrap();
        assert_eq!(
            fake.calls(),
            [vec!["trash", "restore", "--", "first", "--second"]]
        );
        assert!(fake.cloud.perform(Action::Restore(vec![])).is_err());
        assert_eq!(fake.calls().len(), 1);
    }

    struct Fake {
        root: Staging,
        cloud: Cloud,
    }

    impl Fake {
        fn new(config: Value) -> Self {
            let root = Staging::create(&std::env::temp_dir()).unwrap();
            for (command, reply) in config.as_object().unwrap() {
                match command.as_str() {
                    "pages" => {
                        for (key, page) in reply.as_object().unwrap() {
                            fs::write(root.path.join(format!("page-{key}")), page.to_string())
                                .unwrap();
                        }
                    }
                    "error" => fs::write(root.path.join("error"), config.to_string()).unwrap(),
                    "human_error" => {
                        fs::write(root.path.join("error"), reply.as_str().unwrap()).unwrap()
                    }
                    _ => fs::write(
                        root.path.join(format!("reply-{command}")),
                        reply.to_string(),
                    )
                    .unwrap(),
                }
            }
            let cloud = Cloud {
                binary: Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/pikpak.sh")
                    .into_os_string(),
                profile: root.path.join("profile"),
            };
            Self { root, cloud }
        }

        fn calls(&self) -> Vec<Vec<String>> {
            fs::read(self.root.path.join("calls"))
                .unwrap_or_default()
                .split(|byte| *byte == 0xff)
                .filter(|record| !record.is_empty())
                .map(|record| {
                    std::str::from_utf8(record)
                        .unwrap()
                        .split_terminator(char::from(0))
                        .map(str::to_owned)
                        .collect()
                })
                .collect()
        }

        fn destination(&self) -> PathBuf {
            let path = self.root.path.join("downloads");
            fs::create_dir(&path).unwrap();
            path
        }
    }

    fn slow_transfer() -> Fake {
        Fake::new(json!({"slow-transfer": true}))
    }

    fn wait_started(fake: &Fake) {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !fake.root.path.join("observed").exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "transfer did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn active_transfer_pauses_resumes_and_returns_the_published_path() {
        let fake = slow_transfer();
        let directory = fake.destination();
        fs::write(directory.join("same.txt"), "existing").unwrap();
        let control = TransferControl::default();
        let observations = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                fake.cloud.transfer(
                    &Action::Download {
                        item: entry("file", "same.txt", Kind::File),
                        directory: directory.clone(),
                    },
                    &control,
                    |bytes, total| observations.lock().unwrap().push((bytes, total)),
                )
            });
            wait_started(&fake);
            control.set_paused(true);
            std::thread::sleep(Duration::from_millis(200));
            let observed = fs::read(fake.root.path.join("observed")).unwrap();
            std::thread::sleep(Duration::from_millis(160));
            assert_eq!(fs::read(fake.root.path.join("observed")).unwrap(), observed);
            control.set_paused(false);
            let saved = worker.join().unwrap().unwrap().unwrap();
            assert!(saved.is_absolute());
            assert_eq!(saved, directory.join("same (1).txt"));
            assert_eq!(fs::read(saved).unwrap().len(), 24);
        });
        let observations = observations.into_inner().unwrap();
        assert!(
            observations
                .iter()
                .any(|(bytes, _)| *bytes > 0 && *bytes < 24)
        );
        assert_eq!(observations.last(), Some(&(24, Some(24))));
        assert_eq!(
            fs::read_to_string(directory.join("same.txt")).unwrap(),
            "existing"
        );
    }

    #[test]
    fn cancelling_a_paused_transfer_removes_its_unpublished_files() {
        let fake = slow_transfer();
        let directory = fake.destination();
        let control = TransferControl::default();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let result = fake.cloud.transfer(
                    &Action::Download {
                        item: entry("file", "cancel.txt", Kind::File),
                        directory: directory.clone(),
                    },
                    &control,
                    |_, _| {},
                );
                sender.send(result).unwrap();
            });
            wait_started(&fake);
            control.set_paused(true);
            std::thread::sleep(Duration::from_millis(160));
            control.cancel();
            let result = receiver.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(result.unwrap_err().to_string().contains("cancelled"));
        });
        assert_eq!(fs::read_dir(directory).unwrap().count(), 0);
    }

    #[test]
    fn upload_reports_cli_byte_counters_and_cancel_before_start_does_nothing() {
        let fake = slow_transfer();
        let path = fake.root.path.join("upload.bin");
        fs::write(&path, [0u8; 24]).unwrap();
        let action = Action::Upload {
            path,
            parent: String::new(),
        };
        let observations = std::sync::Mutex::new(Vec::new());
        assert!(
            fake.cloud
                .transfer(&action, &TransferControl::default(), |bytes, total| {
                    observations.lock().unwrap().push((bytes, total));
                })
                .unwrap()
                .is_none()
        );
        let observations = observations.into_inner().unwrap();
        assert!(
            observations
                .iter()
                .any(|(bytes, _)| *bytes > 0 && *bytes < 24)
        );
        assert_eq!(observations.last(), Some(&(24, Some(24))));
        let cancelled = TransferControl::default();
        cancelled.cancel();
        assert!(
            fake.cloud
                .transfer(&action, &cancelled, |_, _| panic!(
                    "cancelled transfer reported progress"
                ))
                .is_err()
        );
    }

    #[test]
    fn transfer_errors_survive_json_progress_lines() {
        let fake = Fake::new(json!({}));
        let path = fake.root.path.join("upload.bin");
        fs::write(&path, [0u8; 24]).unwrap();
        fs::write(
            fake.root.path.join("reply-upload --parent="),
            b"{\"uploaded_bytes\":12}\n{\"failed\":1}\n",
        )
        .unwrap();
        let result = fake.cloud.transfer(
            &Action::Upload {
                path,
                parent: String::new(),
            },
            &TransferControl::default(),
            |_, _| {},
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("Some files did not upload")
        );
        fs::write(
            fake.root.path.join("error"),
            b"{\"downloaded_bytes\":0}\n{\"error\":{\"code\":\"PERMISSION_DENIED\"}}\n",
        )
        .unwrap();
        let result = fake.cloud.transfer(
            &Action::Download {
                item: entry("file", "file.txt", Kind::File),
                directory: fake.destination(),
            },
            &TransferControl::default(),
            |_, _| {},
        );
        assert!(
            result
                .unwrap_err()
                .downcast_ref::<PermissionRequired>()
                .is_some()
        );
    }

    #[test]
    fn share_selection_is_explicit_and_empty_never_means_all() {
        let fake = Fake::new(json!({
            "share get":{"file_list":[{"id":"sub","name":"Folder","kind":"drive#folder"},{"id":"video","name":"Movie","kind":"drive#file"}]},
            "share history":{"records":[{"id":"saved","title":"My upload","created":"2026-12-28"}]}
        }));
        let listings = fake
            .cloud
            .share_entries("abc", "pass", "parent", "")
            .unwrap();
        assert_eq!(listings.rows[0].detail, "Folder");
        assert!(
            fake.cloud
                .restore_selected("abc", "pass", "x", &[])
                .is_err()
        );
        fake.cloud
            .restore_selected("abc", "pass", "x", &["video".into(), "other".into()])
            .unwrap();
        assert_eq!(fake.cloud.restore_history("").unwrap().rows[0].id, "saved");
        let calls = fake.calls();
        assert_eq!(calls.len(), 3);
        assert!(calls[0].iter().any(|v| v == "--parent=parent"));
        assert!(calls[1].iter().any(|v| v == "--file-ids=video,other"));
    }

    #[test]
    fn batch_tracks_returned_ids_and_preserves_only_failed_links() {
        let fake = Fake::new(json!({"task add":{"task_id":"added"}}));
        let result = fake.cloud.add_batch(
            vec!["https://example.org/test".into(), "not-a-link".into()],
            "folder",
        );
        assert_eq!(result.ids, ["added"]);
        assert_eq!(result.failed, ["not-a-link"]);
        assert_eq!(fake.calls().len(), 1);
        assert!(fake.calls()[0].iter().any(|v| v == "--parent=folder"));
    }

    fn entry(id: &str, name: &str, kind: Kind) -> Entry {
        Entry {
            id: id.into(),
            name: name.into(),
            kind,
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

    #[test]
    fn management_actions_preserve_positional_names_and_ids() {
        let fake = Fake::new(json!({}));
        let cases = [
            (
                Action::CreateFolder {
                    parent: "--parent id".into(),
                    name: "--folder name".into(),
                },
                vec!["mkdir", "--parent=--parent id", "--", "--folder name"],
            ),
            (
                Action::Rename {
                    id: "--id".into(),
                    name: "new name".into(),
                },
                vec!["rename", "--", "--id", "new name"],
            ),
            (
                Action::Move {
                    ids: vec!["-one".into(), "two words".into()],
                    parent: "".into(),
                },
                vec!["mv", "--", "-one", "two words", ""],
            ),
            (
                Action::Copy {
                    ids: vec!["a".into()],
                    parent: "--folder".into(),
                },
                vec!["cp", "--", "a", "--folder"],
            ),
            (
                Action::Star {
                    id: "--star".into(),
                    enabled: true,
                },
                vec!["star", "--", "--star"],
            ),
            (
                Action::Star {
                    id: "--star".into(),
                    enabled: false,
                },
                vec!["unstar", "--", "--star"],
            ),
            (
                Action::Trash(vec!["--item".into()]),
                vec!["rm", "--", "--item"],
            ),
            (
                Action::Restore(vec!["--item".into()]),
                vec!["trash", "restore", "--", "--item"],
            ),
            (
                Action::CancelTask("--delete-files".into()),
                vec!["task", "rm", "--", "--delete-files"],
            ),
            (
                Action::RevokeShare("--share".into()),
                vec!["share", "rm", "--", "--share"],
            ),
            (
                Action::AddTask {
                    url: "https://example.com/a%20b".into(),
                    parent: "parent id".into(),
                },
                vec![
                    "task",
                    "add",
                    "--parent=parent id",
                    "--",
                    "https://example.com/a%20b",
                ],
            ),
            (
                Action::SaveShare {
                    link: "https://mypikpak.com/s/abc-123?x=1".into(),
                    password: "--a b".into(),
                    parent: "".into(),
                },
                vec![
                    "share",
                    "restore",
                    "--password=--a b",
                    "--parent=",
                    "--",
                    "abc-123",
                ],
            ),
        ];
        for (action, expected) in cases {
            assert!(!fake.cloud.perform(action).unwrap().is_empty());
            assert_eq!(fake.calls().last().unwrap(), &expected);
        }
    }

    #[test]
    fn desktop_launch_accepts_only_magnet_links_and_preserves_encoded_parameters() {
        let link = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Demo%20clip&tr=https%3A%2F%2Fexample.org";
        assert_eq!(incoming_magnet(link).unwrap(), link);
        for invalid in [
            "--help",
            "file:///tmp",
            "https://example.org",
            "magnet:?dn=missing",
            "magnet:?xt=urn:btih:x\n--bad",
        ] {
            assert!(incoming_magnet(invalid).is_err());
        }
    }

    #[test]
    fn magnet_topics_require_complete_supported_hashes() {
        let hex = "0123456789ABCDEF0123456789ABCDEF01234567";
        let base32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let v2 = format!("1220{}", "ABCDEF0123456789".repeat(4));
        for topic in [
            format!("urn:btih:{hex}"),
            format!("urn:btih:{base32}"),
            format!("URN:BTIH:{}", base32.to_ascii_lowercase()),
            format!("urn:btmh:{v2}"),
            format!("urn%3Abtih%3A{hex}"),
        ] {
            let link = format!("magnet:?xt={topic}&dn=Demo%20clip&tr=https%3A%2F%2Fexample.org");
            assert!(task_url(&link).is_ok(), "{link}");
            assert_eq!(incoming_magnet(&link).unwrap(), link);
        }
        let hybrid = format!("magnet:?xt=urn:btih:{hex}&xt=urn:btmh:{v2}");
        assert!(task_url(&hybrid).is_ok());
        for topic in [
            "urn:btih:x".to_owned(),
            "urn:btih:abcd".to_owned(),
            format!("urn:btih:{}", "0".repeat(39)),
            format!("urn:btih:{}", "0".repeat(41)),
            format!("urn:btih:{}g", "0".repeat(39)),
            format!("urn:btih:{}1", "A".repeat(31)),
            format!("urn:btih:{}", "A".repeat(31)),
            format!("urn:btmh:1220{}", "a".repeat(63)),
            format!("urn:btmh:1220{}", "a".repeat(65)),
            format!("urn:btmh:1120{}", "a".repeat(64)),
            format!("urn:btmh:1220{}z", "a".repeat(63)),
            "urn:btih:%20".to_owned(),
            "urn:btih:%ZZ".to_owned(),
        ] {
            let link = format!("magnet:?xt={topic}");
            assert!(task_url(&link).is_err(), "{link}");
            assert!(incoming_magnet(&link).is_err(), "{link}");
        }
        assert!(task_url(&format!("magnet:invalid?xt=urn:btih:{hex}")).is_err());
        assert!(task_url(&format!("magnet:?xt=urn:btih:{hex}&xt=urn:btih:x")).is_err());
    }

    #[test]
    fn invalid_magnets_never_reach_single_or_batch_cli_submission() {
        let fake = Fake::new(json!({}));
        let invalid = ["magnet:?xt=urn:btih:x", "magnet:?xt=urn:btmh:x"];
        for link in invalid {
            assert!(
                fake.cloud
                    .perform(Action::AddTask {
                        url: link.into(),
                        parent: String::new(),
                    })
                    .is_err()
            );
        }
        let added = fake
            .cloud
            .add_batch(invalid.iter().map(|s| (*s).to_owned()).collect(), "");
        assert_eq!(added.accepted, 0);
        assert_eq!(added.failed, invalid);
        assert!(fake.calls().is_empty());
        let valid = "magnet:?xt=urn%3Abtih%3A0123456789ABCDEF0123456789ABCDEF01234567&dn=Demo%20clip&tr=https%3A%2F%2Fexample.org";
        fake.cloud
            .perform(Action::AddTask {
                url: valid.into(),
                parent: String::new(),
            })
            .unwrap();
        let added = fake.cloud.add_batch(vec![valid.into()], "");
        assert_eq!(added.accepted, 1);
        let calls = fake.calls();
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|call| call.last().unwrap() == valid));
    }

    #[test]
    fn task_urls_and_share_links_are_validated_before_the_cli_runs() {
        let fake = Fake::new(json!({}));
        for url in [
            "file:///etc/passwd",
            "https://user:secret@example.com/",
            "--help",
            "magnet:?dn=no-topic",
            "https://example.com/\n",
        ] {
            assert!(
                fake.cloud
                    .perform(Action::AddTask {
                        url: url.into(),
                        parent: String::new()
                    })
                    .is_err()
            );
        }
        for link in [
            "https://example.com/s/id",
            "https://mypikpak.com.evil.test/s/id",
            "https://mypikpak.com/s/a%2Fb",
            "https://mypikpak.com/other/id",
        ] {
            assert!(
                fake.cloud
                    .perform(Action::SaveShare {
                        link: link.into(),
                        password: String::new(),
                        parent: String::new()
                    })
                    .is_err()
            );
        }
        assert!(fake.calls().is_empty());
        fake.cloud
            .perform(Action::AddTask {
                url: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into(),
                parent: String::new(),
            })
            .unwrap();
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn quota_errors_are_distinct_from_authorization_requests() {
        for (code, status, hint) in [
            ("CONNECTED_APPS_QUOTA_EXCEEDED", 403, "Connected Apps"),
            ("TRANSFER_QUOTA_EXCEEDED", 403, "transfer quota"),
            ("TASK_DAILY_CREATE_LIMIT", 403, "Daily cloud"),
            ("FILE_SPACE_NOT_ENOUGH", 403, "free space"),
            ("UNSPECIFIED", 429, "rate limiting"),
        ] {
            let fake = Fake::new(json!({"error":{"code":code,"status":status,"reason":"private"}}));
            let error = fake.cloud.records(Section::Tasks, "").err().unwrap();
            assert!(!error.is::<PermissionRequired>());
            assert!(error.to_string().contains(hint));
            assert!(!error.to_string().contains("private"));
        }
    }

    #[test]
    fn permissions_are_typed_and_do_not_expose_cli_secrets() {
        for config in [
            json!({"error":{"code":"ACCESS_DENIED", "reason":"sensitive-token"}}),
            json!({"error":{"code":"OTHER", "status":403, "reason":"sensitive-token"}}),
            json!({"human_error":"Error: denied\n  Code: ACCESS_DENIED\n  Reason: sensitive-token"}),
        ] {
            let fake = Fake::new(config);
            let error = fake
                .cloud
                .perform(Action::Star {
                    id: "x".into(),
                    enabled: true,
                })
                .unwrap_err();
            assert!(error.is::<PermissionRequired>());
            assert!(!format!("{error:#}").contains("sensitive-token"));
        }
        let fake = Fake::new(json!({}));
        fake.cloud.authorize_management().unwrap();
        assert_eq!(
            fake.calls()[0],
            [
                "auth",
                "login",
                "--method=browser",
                "--force",
                "--label=PikPak Rust for Ubuntu",
                "--scope=files:read,files:write,files:manage,cloud_download,share"
            ]
        );
    }

    #[test]
    fn protected_shares_return_the_link_and_server_password() {
        let fake = Fake::new(
            json!({"share create":{"share_url":"https://mypikpak.com/s/created", "pass_code":"p123"}}),
        );
        let status = fake
            .cloud
            .perform(Action::CreateShare {
                ids: vec!["--id".into()],
                days: 7,
                protected: true,
            })
            .unwrap();
        assert_eq!(status, "https://mypikpak.com/s/created\nPassword: p123");
        assert_eq!(
            fake.calls()[0],
            [
                "share",
                "create",
                "--expiration=7",
                "--random-password",
                "--",
                "--id"
            ]
        );
    }

    #[test]
    fn listings_preserve_ids_progress_and_pagination() {
        let fake = Fake::new(json!({
            "task ls":{"tasks":[{"id":"task","name":"name\nclean","status":"Running","progress":"42%","size":"1 GB"},{"id":"done","name":"Done","status":"Complete","progress":100}],"next_page_token":"second"},
            "trash ls":{"files":[{"id":"trash","name":"Deleted","kind":"folder","delete_time":"2030-01-01"}]},
            "share ls":{"shares":[{"share_id":"share","title":"Shared","status":"Valid","files":2,"views":3,"expiration":"Never"}]}
        }));
        let records = fake.cloud.records(Section::Tasks, "first").unwrap();
        assert_eq!(records.next, "second");
        assert_eq!(records.rows[0].id, "task");
        assert_eq!(records.rows[0].title, "nameclean");
        assert_eq!(records.rows[0].progress, Some(0.42));
        assert!(records.rows[0].running);
        assert_eq!(records.rows[1].progress, Some(1.0));
        assert!(!records.rows[1].running);
        assert_eq!(
            fake.calls()[0],
            ["task", "ls", "--limit=100", "--token=first"]
        );
        let trash = fake.cloud.records(Section::Trash, "").unwrap();
        assert!(
            trash.rows[0]
                .detail
                .contains("Scheduled deletion: 2030-01-01")
        );
        assert!(!trash.rows[0].detail.contains("Deleted on"));
        let shares = fake.cloud.records(Section::Shares, "").unwrap();
        assert_eq!(shares.rows[0].id, "share");
        assert!(shares.rows[0].detail.contains("2 files"));
    }

    #[test]
    fn account_summary_only_uses_sanitized_display_fields() {
        let fake = Fake::new(
            json!({"auth status":{"logged_in":true,"name":"Ada\n\u{202e}","email":"private@example.com","token":"secret","vip":{"type":"Premium","status":"Active"},"storage":{"used":"1073741824","total":2147483648u64}}}),
        );
        assert_eq!(
            fake.cloud.account_summary().unwrap(),
            "Ada\nPremium · Active\nStorage: 1.0 GB used of 2.0 GB"
        );
    }

    #[test]
    fn uploads_use_a_persistent_checkpoint_and_reject_symlinks() {
        let fake = Fake::new(json!({}));
        let source = fake.root.path.join("--file name");
        fs::write(&source, "local data").unwrap();
        fake.cloud
            .perform(Action::Upload {
                path: source.clone(),
                parent: "parent id".into(),
            })
            .unwrap();
        let args = &fake.calls()[0];
        assert_eq!(args[0], "upload");
        assert_eq!(args[1], "--parent=parent id");
        assert_eq!(
            args[2],
            format!(
                "--checkpoint={}",
                fake.cloud.profile.join("upload-checkpoints").display()
            )
        );
        assert_eq!(&args[3..], ["--", source.to_str().unwrap()]);
        let link = fake.root.path.join("linked file");
        symlink(source, &link).unwrap();
        assert!(
            fake.cloud
                .perform(Action::Upload {
                    path: link,
                    parent: String::new()
                })
                .is_err()
        );
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn recursive_downloads_page_folders_and_preserve_existing_data() {
        let fake = Fake::new(json!({"pages":{
            "root|":{"files":[{"id":"a","name":"clip.mp4.part","kind":"file"},{"id":"sub","name":"Sub","kind":"folder"}],"next_page_token":"page2"},
            "sub|":{"files":[{"id":"inside","name":"inside.txt","kind":"file"}]},
            "root|page2":{"files":[{"id":"b","name":"clip.mp4","kind":"file"}]}
        }}));
        let destination = fake.destination();
        fs::create_dir(destination.join("Album")).unwrap();
        fs::write(destination.join("Album/kept"), "existing").unwrap();
        fake.cloud
            .perform(Action::Download {
                item: entry("root", "Album", Kind::Folder),
                directory: destination.clone(),
            })
            .unwrap();
        assert_eq!(
            fs::read_to_string(destination.join("Album/kept")).unwrap(),
            "existing"
        );
        assert_eq!(
            fs::read_to_string(destination.join("Album (1)/clip.mp4.part")).unwrap(),
            "a"
        );
        assert_eq!(
            fs::read_to_string(destination.join("Album (1)/clip.mp4")).unwrap(),
            "b"
        );
        assert_eq!(
            fs::read_to_string(destination.join("Album (1)/Sub/inside.txt")).unwrap(),
            "inside"
        );
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 2);
        let calls = fake.calls();
        assert_eq!(calls.iter().filter(|c| c[0] == "download").count(), 3);
        assert!(calls.iter().any(|c| c.contains(&"--token=page2".into())));
    }

    #[test]
    fn downloads_preserve_symlinks_and_partial_files() {
        let fake = Fake::new(json!({}));
        let destination = fake.destination();
        let target = fake.root.path.join("keep");
        fs::write(&target, "existing").unwrap();
        symlink(&target, destination.join("clip.mp4")).unwrap();
        fs::write(destination.join("clip.mp4.part"), "partial").unwrap();
        fake.cloud
            .perform(Action::Download {
                item: entry("new", "clip.mp4", Kind::File),
                directory: destination.clone(),
            })
            .unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "existing");
        assert_eq!(fs::read_link(destination.join("clip.mp4")).unwrap(), target);
        assert_eq!(
            fs::read_to_string(destination.join("clip.mp4.part")).unwrap(),
            "partial"
        );
        assert_eq!(
            fs::read_to_string(destination.join("clip (1).mp4")).unwrap(),
            "new"
        );
        let linked_directory = fake.root.path.join("linked downloads");
        symlink(&destination, &linked_directory).unwrap();
        assert!(
            fake.cloud
                .perform(Action::Download {
                    item: entry("new", "safe.txt", Kind::File),
                    directory: linked_directory
                })
                .is_err()
        );
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn traversal_and_cloud_cycles_fail_without_publishing_partial_folders() {
        let fake = Fake::new(
            json!({"pages":{"root|":{"files":[{"id":"root","name":"again","kind":"folder"}]}}}),
        );
        let destination = fake.destination();
        for name in ["../escape", "/absolute", "..", "a\\b"] {
            assert!(
                fake.cloud
                    .perform(Action::Download {
                        item: entry("item", name, Kind::File),
                        directory: destination.clone()
                    })
                    .is_err()
            );
        }
        assert!(fake.calls().is_empty());
        assert!(
            fake.cloud
                .perform(Action::Download {
                    item: entry("root", "Folder", Kind::Folder),
                    directory: destination.clone()
                })
                .is_err()
        );
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    }

    #[test]
    fn concurrent_downloads_publish_both_files_without_replacing_either() {
        let fake = Fake::new(json!({}));
        let destination = fake.destination();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                fake.cloud.perform(Action::Download {
                    item: entry("first", "same.txt", Kind::File),
                    directory: destination.clone(),
                })
            });
            let second = scope.spawn(|| {
                fake.cloud.perform(Action::Download {
                    item: entry("second", "same.txt", Kind::File),
                    directory: destination.clone(),
                })
            });
            first.join().unwrap().unwrap();
            second.join().unwrap().unwrap();
        });
        let contents = [
            fs::read_to_string(destination.join("same.txt")).unwrap(),
            fs::read_to_string(destination.join("same (1).txt")).unwrap(),
        ];
        assert!(contents.contains(&"first".to_owned()));
        assert!(contents.contains(&"second".to_owned()));
        assert_eq!(fs::read_dir(destination).unwrap().count(), 2);
    }

    #[test]
    fn incomplete_files_and_repeated_pages_fail_without_publishing() {
        let fake = Fake::new(json!({"pages":{
            "root|":{"files":[],"next_page_token":"page2"},
            "root|page2":{"files":[],"next_page_token":"page2"}
        }}));
        let destination = fake.destination();
        let mut item = entry("short", "short.txt", Kind::File);
        item.bytes = Some(1024);
        assert!(
            fake.cloud
                .perform(Action::Download {
                    item,
                    directory: destination.clone()
                })
                .is_err()
        );
        assert!(
            fake.cloud
                .perform(Action::Download {
                    item: entry("root", "Root", Kind::Folder),
                    directory: destination.clone()
                })
                .is_err()
        );
        assert_eq!(fs::read_dir(destination).unwrap().count(), 0);
    }
}
