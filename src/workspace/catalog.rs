// Read-only drive metadata. A scan is published only after every page has
// been read, so a cancelled or failed refresh leaves the last index intact.
use super::*;
use crate::{IndexRow, IndexTools};
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

const PAGE: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Search,
    Duplicates,
    Starred,
    Recent,
}

impl View {
    fn from_ui(value: i32) -> Self {
        match value {
            1 => Self::Duplicates,
            2 => Self::Starred,
            3 => Self::Recent,
            _ => Self::Search,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    item: Entry,
    parent: String,
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    created: i64,
    entries: Vec<Record>,
}

struct Index {
    snapshot: Snapshot,
    ids: HashMap<String, usize>,
    paths: HashMap<String, String>,
    search: Vec<String>,
    groups: Vec<Vec<usize>>,
    missing: usize,
}

fn key_for(entry: &Entry) -> Option<(&str, u64)> {
    if entry.kind == Kind::Folder {
        return None;
    }
    // Only the service's content identity is evidence of a match.
    // A revision may include separators and is never parsed as a digest.
    let hash = entry.content_hash.as_deref()?.trim();
    let size = entry.bytes?;
    if hash.is_empty()
        || hash.bytes().all(|b| b == b'0')
        || size == 0
        || ["null", "unknown", "-"]
            .iter()
            .any(|value| hash.eq_ignore_ascii_case(value))
    {
        return None;
    }
    Some((hash, size))
}

impl Index {
    fn build(snapshot: Snapshot) -> Result<Self> {
        let records = &snapshot.entries;
        let mut ids = HashMap::new();
        let mut paths = HashMap::from([(String::new(), "My Drive".to_owned())]);
        let mut search = Vec::with_capacity(records.len());
        let mut bins = HashMap::<(&str, u64), Vec<usize>>::new();
        let mut missing = 0;
        for (i, row) in records.iter().enumerate() {
            let entry = &row.item;
            ensure!(
                !entry.id.is_empty() && ids.insert(entry.id.clone(), i).is_none(),
                tr!("Invalid local index.")
            );
            let parent = paths
                .get(&row.parent)
                .context(tr!("Invalid folder in local index."))?;
            search.push(entry.name.to_lowercase());
            if entry.kind == Kind::Folder {
                let path = format!("{parent} / {}", entry.name);
                paths.insert(entry.id.clone(), path);
            } else if let Some(key) = key_for(entry) {
                bins.entry(key).or_default().push(i);
            } else {
                missing += 1;
            }
        }
        let mut groups: Vec<_> = bins.into_values().filter(|rows| rows.len() > 1).collect();
        groups.sort_unstable_by_key(|rows| (std::cmp::Reverse(redundant(records, rows)), rows[0]));
        Ok(Self {
            snapshot,
            ids,
            paths,
            search,
            groups,
            missing,
        })
    }

    fn find(&self, query: &str, view: View) -> Matches {
        let lower = query.to_lowercase();
        let words: Vec<_> = lower.split_whitespace().collect();
        let matching = |index: usize| words.iter().all(|word| self.search[index].contains(word));
        let mut hits = Matches::default();
        if view == View::Duplicates {
            for (i, group) in self.groups.iter().enumerate() {
                if !group.iter().copied().any(matching) {
                    continue;
                }
                hits.groups += 1;
                hits.extra = hits
                    .extra
                    .saturating_add(redundant(&self.snapshot.entries, group));
                hits.rows
                    .extend(group.iter().copied().map(|row| (row, Some(i))));
            }
        } else {
            for row in (0..self.search.len()).filter(|&i| matching(i)) {
                let item = &self.snapshot.entries[row].item;
                match view {
                    View::Starred if item.kind == Kind::Folder || !item.starred => continue,
                    View::Recent if item.kind == Kind::Folder => continue,
                    View::Recent if item.created.is_none() => {
                        hits.undated += 1;
                        continue;
                    }
                    _ => {}
                }
                hits.rows.push((row, None));
            }
            if view == View::Recent {
                hits.rows.sort_by(|&(a, _), &(b, _)| {
                    let a = &self.snapshot.entries[a].item;
                    let b = &self.snapshot.entries[b].item;
                    b.created.cmp(&a.created).then_with(|| a.id.cmp(&b.id))
                });
            }
        }
        hits
    }
}

fn redundant(entries: &[Record], group: &[usize]) -> u64 {
    entries[group[0]]
        .item
        .bytes
        .unwrap_or(0)
        .saturating_mul(group.len().saturating_sub(1) as u64)
}

#[derive(Default)]
struct Matches {
    rows: Vec<(usize, Option<usize>)>,
    groups: usize,
    extra: u64,
    undated: usize,
}

fn scan(
    mut list: impl FnMut(&str, &str) -> Result<Page>,
    stop: &AtomicBool,
    mut progress: impl FnMut(usize, usize),
) -> Result<Snapshot> {
    let mut entries = Vec::new();
    let mut queue = VecDeque::from([String::new()]);
    let mut seen = HashSet::new();
    let mut folders = 0;
    while let Some(parent) = queue.pop_front() {
        let mut token = String::new();
        let mut cursors = HashSet::new();
        loop {
            ensure!(!stop.load(Ordering::Acquire), tr!("Scan cancelled."));
            let page = list(&parent, &token)?;
            for item in page.entries {
                if item.id.is_empty() || !seen.insert(item.id.clone()) {
                    continue;
                }
                if item.kind == Kind::Folder {
                    queue.push_back(item.id.clone());
                }
                entries.push(Record {
                    item,
                    parent: parent.clone(),
                });
            }
            progress(entries.len(), folders);
            if page.next.is_empty() {
                break;
            }
            ensure!(
                cursors.insert(page.next.clone()),
                tr!("PikPak repeated a page. Try refreshing.")
            );
            token = page.next;
        }
        folders += 1;
    }
    let created = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    Ok(Snapshot { created, entries })
}

fn index_path(profile: &Path, account: &str) -> PathBuf {
    profile
        .join("indexes")
        .join(format!("{:x}.json", Sha256::digest(account.as_bytes())))
}

fn publish(path: &Path, index: &Index, token: &AtomicBool, lock: &Mutex<()>) -> Result<()> {
    let dir = path.parent().context(tr!("Index directory unavailable"))?;
    crate::platform::directory().recursive(true).create(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    {
        use std::io::Write;
        let mut output = std::io::BufWriter::new(&mut tmp);
        serde_json::to_writer(&mut output, &index.snapshot)?;
        output.flush()?;
    }
    let _guard = lock.lock().unwrap();
    ensure!(!token.load(Ordering::Acquire), tr!("Scan cancelled."));
    tmp.persist(path)?;
    Ok(())
}

enum Update {
    Progress(usize, usize),
    Complete(Result<Option<Arc<Index>>>),
}

#[derive(Default)]
pub(super) struct Catalog {
    path: PathBuf,
    guard: Arc<Mutex<()>>,
    cancel: Arc<AtomicBool>,
    loading: Option<mpsc::Receiver<Update>>,
    data: Option<Arc<Index>>,
    query: Option<mpsc::Receiver<Matches>>,
    scheduled: Option<Instant>,
    results: Matches,
    offset: usize,
    stale: bool,
    changed_during_scan: bool,
}

impl Drop for Catalog {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Catalog {
    fn show_summary(&self, ui: &IndexTools) {
        let note = if let Some(data) = &self.data {
            let date = gio::glib::DateTime::from_unix_local(data.snapshot.created)
                .ok()
                .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
                .map(|s| s.to_string())
                .unwrap_or_default();
            tr!(
                "{} items   ·   {}{}",
                data.snapshot.entries.len(),
                date,
                if self.stale {
                    tr!("  ·  Refresh needed")
                } else {
                    ""
                }
            )
        } else {
            tr!("Build a local index to search My Drive.").to_owned()
        };
        ui.set_note(note.into());
    }

    pub(super) fn refresh_language(&mut self, app: &Workspace, previous: Language) {
        let ui = app.global::<IndexTools>();
        if self.loading.is_none() && self.data.is_some() {
            self.show_summary(&ui);
            self.page(app, 0);
        } else {
            ui.set_note(previous.refresh_status(&ui.get_note()));
        }
    }

    pub(super) fn restore(&mut self, app: &Workspace, profile: &Path, account: &str) {
        self.cancel.store(true, Ordering::Release);
        let gate = self.guard.clone();
        *self = Self::default();
        self.path = index_path(profile, account);
        self.guard = gate.clone();
        let path = self.path.clone();
        let (send, incoming) = mpsc::channel();
        self.loading = Some(incoming);
        let ui = app.global::<IndexTools>();
        ui.set_ready(false);
        ui.set_view(0);
        ui.set_query("".into());
        ui.set_rows(model(Vec::new()));
        ui.set_summary("".into());
        ui.set_can_back(false);
        ui.set_can_next(false);
        ui.set_working(true);
        ui.set_note(tr!("Loading local index…").into());
        thread::spawn(move || {
            let read = || -> Result<Option<Arc<Index>>> {
                let file = {
                    let _lock = gate.lock().unwrap();
                    match std::fs::File::open(&path) {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                        file => file?,
                    }
                };
                let snapshot = serde_json::from_reader(std::io::BufReader::new(file))?;
                Ok(Some(Arc::new(Index::build(snapshot)?)))
            };
            let _ = send.send(Update::Complete(read().map_err(|_| {
                anyhow::anyhow!(tr!("Cannot read the local index. Rebuild it to continue."))
            })));
        });
    }

    pub(super) fn start(&mut self, app: &Workspace, cloud: Cloud) {
        if self.loading.is_some() || self.path.as_os_str().is_empty() {
            return;
        }
        let ui = app.global::<IndexTools>();
        ui.set_working(true);
        ui.set_note(tr!("Scanning My Drive…").into());
        self.cancel = Arc::new(AtomicBool::new(false));
        let stop = self.cancel.clone();
        let gate = self.guard.clone();
        let path = self.path.clone();
        let (sender, recv) = mpsc::channel();
        self.loading = Some(recv);
        self.changed_during_scan = false;
        thread::spawn(move || {
            let run = || -> Result<Option<Arc<Index>>> {
                let cancelled = || stop.load(Ordering::Acquire);
                let mut last = None;
                let snapshot = scan(
                    |parent, cursor| cloud.metadata_page(parent, cursor, &cancelled),
                    &stop,
                    |count, folders| {
                        if last.is_none_or(|at: Instant| at.elapsed() >= Duration::from_millis(120))
                        {
                            let _ = sender.send(Update::Progress(count, folders));
                            last = Some(Instant::now());
                        }
                    },
                )?;
                ensure!(!cancelled(), tr!("Scan cancelled."));
                let index = Index::build(snapshot)?;
                publish(&path, &index, &stop, &gate)
                    .context(tr!("Could not save the index. Check free space."))?;
                Ok(Some(Arc::new(index)))
            };
            let _ = sender.send(Update::Complete(run()));
        });
    }

    pub(super) fn cancel(&mut self, app: &Workspace) {
        self.cancel.store(true, Ordering::Release);
        self.loading = None;
        let ui = app.global::<IndexTools>();
        ui.set_working(false);
        ui.set_note(if self.stale {
            tr!("Scan cancelled · previous index kept · refresh needed.").into()
        } else {
            tr!("Scan cancelled. Results use the last completed scan.").into()
        });
    }

    pub(super) fn clear(&mut self, app: &Workspace) {
        self.cancel.store(true, Ordering::Release);
        let gate = self.guard.clone();
        let path = self.path.clone();
        if !path.as_os_str().is_empty() {
            let _lock = gate.lock().unwrap();
            if let Err(err) = std::fs::remove_file(&path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                app.set_status(tr!("Unable to remove the saved index.").into());
            }
        }
        *self = Self::default();
        let ui = app.global::<IndexTools>();
        ui.set_shown(false);
        ui.set_ready(false);
        ui.set_view(0);
        ui.set_can_back(false);
        ui.set_can_next(false);
        ui.set_working(false);
        ui.set_query("".into());
        ui.set_rows(model(Vec::new()));
        ui.set_summary("".into());
        ui.set_note("".into());
    }

    pub(super) fn invalidate(&mut self, app: &Workspace) {
        self.stale = true;
        self.changed_during_scan |= self.loading.is_some();
        if self.data.is_some() && self.loading.is_none() {
            app.global::<IndexTools>()
                .set_note(tr!("Drive changed · refresh the index for current results.").into());
        }
    }

    pub(super) fn search(&mut self, app: &Workspace) {
        self.query = None;
        self.results = Matches::default();
        self.offset = 0;
        self.scheduled = Some(Instant::now() + Duration::from_millis(110));
        let ui = app.global::<IndexTools>();
        ui.set_rows(model(Vec::new()));
        ui.set_can_back(false);
        ui.set_can_next(false);
        ui.set_summary(if self.data.is_some() {
            tr!("Searching…").into()
        } else {
            "".into()
        });
    }

    pub(super) fn page(&mut self, app: &Workspace, step: i32) {
        let Some(data) = &self.data else { return };
        let ui = app.global::<IndexTools>();
        let count = self.results.rows.len();
        self.offset = match step {
            -1 => self.offset.saturating_sub(PAGE),
            1 if self.offset + PAGE < count => self.offset + PAGE,
            _ => self.offset,
        };
        let rows = self
            .results
            .rows
            .iter()
            .skip(self.offset)
            .take(PAGE)
            .map(|&(row, group)| {
                let record = &data.snapshot.entries[row];
                let item = &record.item;
                let detail = match group {
                    Some(id) => tr!(
                        "Group {}  ·  {} copies  ·  {}",
                        id + 1,
                        data.groups[id].len(),
                        item.size
                    ),
                    None if View::from_ui(ui.get_view()) == View::Recent => item
                        .created
                        .and_then(|at| gio::glib::DateTime::from_unix_local(at).ok())
                        .and_then(|date| date.format("%Y-%m-%d %H:%M").ok())
                        .map(|date| tr!("Added {}", date))
                        .unwrap_or_else(|| tr!("Creation date unreported").to_owned()),
                    None if item.kind == Kind::Folder => tr!("Folder").to_string(),
                    None => format!("{}   {}", item.kind.display_label(), item.size),
                };
                IndexRow {
                    id: item.id.as_str().into(),
                    title: item.name.as_str().into(),
                    folder: item.kind == Kind::Folder,
                    detail: detail.into(),
                    group: group.map_or(0, |i| (i + 1) as i32),
                    path: data.paths[&record.parent]
                        .replacen("My Drive", tr!("My Drive"), 1)
                        .into(),
                }
            })
            .collect();
        ui.set_rows(model(rows));
        ui.set_can_back(self.offset > 0);
        ui.set_can_next(self.offset + PAGE < count);
        let scope = if View::from_ui(ui.get_view()) == View::Duplicates {
            tr!(
                "{} groups · {} extra · {} skipped",
                self.results.groups,
                crate::cloud::format_size(self.results.extra),
                data.missing
            )
        } else if View::from_ui(ui.get_view()) == View::Recent {
            tr!(
                "Newest first · {} creation dates unreported",
                self.results.undated
            )
        } else if View::from_ui(ui.get_view()) == View::Starred {
            tr!("Starred files in the last scan").to_owned()
        } else {
            tr!("{} matches", count)
        };
        ui.set_summary(if count == 0 {
            tr!("No matches  ·  {}", scope).into()
        } else {
            tr!(
                "{}–{} of {}   ·   {}",
                self.offset + 1,
                (self.offset + PAGE).min(count),
                count,
                scope
            )
            .into()
        });
        app.invoke_reset_results();
    }

    pub(super) fn poll(&mut self, app: &Workspace) {
        let ui = app.global::<IndexTools>();
        if let Some(rx) = &self.loading
            && let Some(update) = rx.try_iter().last()
        {
            match update {
                Update::Progress(count, folders) => ui.set_note(
                    tr!("Scanning…  {} items  ·  {} folders checked", count, folders).into(),
                ),
                Update::Complete(result) => {
                    self.loading = None;
                    ui.set_working(false);
                    match result {
                        Ok(data) => {
                            self.stale = self.changed_during_scan;
                            self.query = None;
                            self.scheduled = None;
                            self.results = Matches::default();
                            self.offset = 0;
                            self.data = data;
                            ui.set_rows(model(Vec::new()));
                            ui.set_ready(self.data.is_some());
                            self.show_summary(&ui);
                            if ui.get_shown() {
                                self.search(app);
                            }
                        }
                        Err(e) => ui.set_note(if self.data.is_some() {
                            tr!(
                                "{} · Previous index kept{}",
                                e,
                                if self.stale {
                                    tr!(" · refresh needed")
                                } else {
                                    ""
                                }
                            )
                            .into()
                        } else {
                            e.to_string().into()
                        }),
                    }
                }
            }
        }
        if ui.get_shown() && self.scheduled.is_some_and(|at| Instant::now() >= at) {
            self.scheduled = None;
            if let Some(data) = self.data.clone() {
                let (tx, rx) = mpsc::channel();
                self.query = Some(rx);
                let query = ui.get_query().to_string();
                let view = View::from_ui(ui.get_view());
                thread::spawn(move || {
                    let _ = tx.send(data.find(&query, view));
                });
            }
        }
        if let Some(rx) = &self.query
            && let Ok(matches) = rx.try_recv()
        {
            self.query = None;
            self.results = matches;
            self.page(app, 0);
        }
    }
}

impl Controller {
    pub(super) fn reveal_local(&mut self, app: &Workspace, id: &str) {
        if self.busy || self.account.is_none() {
            return;
        }
        let Some(data) = self.catalog.data.as_ref() else {
            return;
        };
        let Some(&row) = data.ids.get(id) else {
            return;
        };
        let entry = &data.snapshot.entries[row];
        let folder = if entry.item.kind == Kind::Folder {
            id.to_owned()
        } else {
            entry.parent.clone()
        };
        let mut cursor = folder.clone();
        while let Some(&idx) = data.ids.get(&cursor) {
            let node = &data.snapshot.entries[idx];
            self.folders
                .entry(cursor.clone())
                .or_insert_with(|| Folder::new(node.item.clone(), Some(node.parent.clone())));
            cursor = node.parent.clone();
        }
        let is_file = entry.item.kind != Kind::Folder;
        app.global::<IndexTools>().set_shown(false);
        app.invoke_focus_library();
        self.navigate(app, folder);
        if is_file {
            self.reveal = Some(id.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(id: &str, name: &str, hash: &str, bytes: u64) -> Entry {
        Entry {
            id: id.into(),
            name: name.into(),
            kind: Kind::Video,
            bytes: Some(bytes),
            revision: format!("{hash}:updated:{bytes}"),
            content_hash: Some(hash.to_string()),
            ..Entry::root()
        }
    }
    fn folder(id: &str) -> Entry {
        Entry {
            id: id.into(),
            name: id.into(),
            ..Entry::root()
        }
    }
    fn fixture() -> Snapshot {
        scan(
            |parent, cursor| {
                let (entries, next) = match (parent, cursor) {
                    ("", "") => (
                        vec![folder("Films"), entry("one", "Camera 旅程.MP4", "abc", 20)],
                        "p2",
                    ),
                    ("", "p2") => (
                        vec![folder("Book"), entry("one", "Camera 旅程.MP4", "abc", 20)],
                        "",
                    ),
                    ("Films", "") => (
                        vec![
                            folder("Day"),
                            entry("two", "Another.mp4", "abc", 20),
                            entry("three", "Camera 旅程.MP4", "def", 20),
                        ],
                        "",
                    ),
                    ("Day", "") => (
                        vec![folder("Films"), entry("four", "unmatched.mp4", "abc", 1)],
                        "",
                    ),
                    ("Book", "") => (
                        vec![
                            entry("five", "no hash", "", 20),
                            entry("six", "no hash", "", 20),
                        ],
                        "",
                    ),
                    _ => panic!("unexpected scan page"),
                };
                Ok(Page {
                    entries,
                    next: next.into(),
                })
            },
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap()
    }
    #[test]
    fn index_reads_all_pages_and_folders_once_and_searches_without_cloud_calls() {
        let data = Index::build(fixture()).unwrap();
        assert_eq!(data.snapshot.entries.len(), 9);
        assert_eq!(data.paths["Day"], "My Drive / Films / Day");
        assert_eq!(data.find("旅程 CAMERA", View::Search).rows.len(), 2);
        assert_eq!(data.find("day", View::Search).rows.len(), 1);
        assert!(data.find("not here", View::Search).rows.is_empty());
    }

    #[test]
    fn duplicates_require_matching_content_and_length_and_keep_the_other_copies_visible() {
        let index = Index::build(fixture()).unwrap();
        let hits = index.find("another", View::Duplicates);
        assert_eq!(hits.groups, 1);
        assert_eq!(hits.extra, 20);
        assert_eq!(hits.rows.len(), 2);
        assert_eq!(index.missing, 2);
        assert_eq!(index.find("", View::Duplicates).rows.len(), 2);
        assert!(index.find("no hash", View::Duplicates).rows.is_empty());
        assert!(key_for(&entry("a", "x", "00000", 12)).is_none());
        assert!(key_for(&entry("a", "x", "abc", 0)).is_none());
        let a = entry("a", "photo", "provider:a", 25);
        let b = entry("b", "photo", "provider:b", 25);
        assert_ne!(key_for(&a), key_for(&b));
    }

    #[test]
    fn starred_and_recent_files_filter_names_and_use_creation_order() {
        let mut snapshot = fixture();
        for record in &mut snapshot.entries {
            record.item.starred =
                ["Films", "one", "three", "five"].contains(&record.item.id.as_str());
            record.item.created = match record.item.id.as_str() {
                "Films" => Some(100),
                "one" => Some(10),
                "two" => Some(30),
                "three" => Some(30),
                _ => None,
            };
            record.item.modified = Some(999);
        }
        let index = Index::build(snapshot).unwrap();
        let ids = |hits: Matches| {
            hits.rows
                .into_iter()
                .map(|(row, _)| index.snapshot.entries[row].item.id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(index.find("", View::Starred)), ["one", "three", "five"]);
        assert_eq!(
            ids(index.find("旅程 CAMERA", View::Starred)),
            ["one", "three"]
        );
        assert_eq!(ids(index.find("", View::Recent)), ["three", "two", "one"]);
        assert_eq!(index.find("", View::Recent).undated, 3);
        assert_eq!(ids(index.find("旅程", View::Recent)), ["three", "one"]);
        assert_eq!(index.find("no hash", View::Recent).undated, 2);
        let encoded = serde_json::to_vec(&index.snapshot).unwrap();
        let restored = Index::build(serde_json::from_slice(&encoded).unwrap()).unwrap();
        assert_eq!(restored.find("", View::Starred).rows.len(), 3);
        assert_eq!(restored.find("", View::Recent).rows.len(), 3);
    }

    #[test]
    fn older_indexes_keep_stars_and_report_unavailable_creation_dates() {
        let mut snapshot = fixture();
        snapshot.entries[1].item.starred = true;
        let mut encoded = serde_json::to_value(snapshot).unwrap();
        for record in encoded["entries"].as_array_mut().unwrap() {
            record["item"].as_object_mut().unwrap().remove("created");
        }
        let index = Index::build(serde_json::from_value(encoded).unwrap()).unwrap();
        assert_eq!(index.find("", View::Starred).rows.len(), 1);
        let recent = index.find("", View::Recent);
        assert!(recent.rows.is_empty());
        assert_eq!(recent.undated, 6);
    }

    #[test]
    fn repeated_cursors_and_cancellation_abort_the_scan() {
        let stop = AtomicBool::new(false);
        let bad = scan(
            |_, _| {
                Ok(Page {
                    entries: vec![],
                    next: "bad".into(),
                })
            },
            &stop,
            |_, _| {},
        );
        assert!(bad.is_err());
        let mut calls = 0;
        let cancelled = scan(
            |_, _| {
                calls += 1;
                Ok(Page {
                    entries: vec![folder("child")],
                    next: String::new(),
                })
            },
            &stop,
            |_, _| stop.store(true, Ordering::Release),
        );
        assert!(cancelled.is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn accounts_are_separate_and_cancelled_scans_do_not_replace_the_last_index() {
        let dir = tempfile::tempdir().unwrap();
        let path = index_path(dir.path(), "a");
        let lock = Mutex::new(());
        let index = Index::build(fixture()).unwrap();
        publish(&path, &index, &AtomicBool::new(false), &lock).unwrap();
        let before = std::fs::read(&path).unwrap();
        let loaded = Index::build(serde_json::from_slice(&before).unwrap()).unwrap();
        assert_eq!(loaded.groups, index.groups);
        let other = index_path(dir.path(), "b");
        assert!(!other.exists());
        assert!(publish(&path, &index, &AtomicBool::new(true), &lock).is_err());
        assert_eq!(before, std::fs::read(&path).unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
        }
    }
}
