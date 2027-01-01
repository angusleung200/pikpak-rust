use crate::cloud::{self, Cloud, Entry, Kind, Page, SortBy, SortOrder, Sources, xdg};
use crate::i18n::Language;
use crate::media::Pixels;
use crate::thumbnails::{Job, Thumbnails, https_client, remote_image};
use crate::{
    CardData, Category, FileWindow, FolderLine, GalleryRow, PathPart, Tool, Tools, Transport,
    Workspace,
};
use anyhow::Result;
use slint::winit_030::{
    EventResult, WinitWindowAccessor,
    winit::event::{ElementState, MouseButton, WindowEvent},
};
use slint::{
    ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

mod catalog;
mod clipboard;
mod desktop;
mod library;
mod manage;
mod playback;
mod rename;
mod setup;
mod tabs;
mod timeline;
mod transfers;
mod updates;
use playback::Session;

const FIELDS: [SortBy; 4] = [SortBy::Name, SortBy::Modified, SortBy::Size, SortBy::Type];

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Volume {
    level: f32,
    unmuted: f32,
}

impl Default for Volume {
    fn default() -> Self {
        Self {
            level: 0.8,
            unmuted: 0.8,
        }
    }
}

impl Volume {
    fn set(&mut self, value: f32) {
        self.level = value.clamp(0.0, 1.0);
        if self.level > 0.0 {
            self.unmuted = self.level;
        }
    }

    fn apply(&self, deck: &Transport) {
        deck.set_audio_level(self.level.clamp(0.0, 1.0));
        deck.set_saved_volume(if self.unmuted > 0.0 {
            self.unmuted.min(1.0)
        } else {
            0.8
        });
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct BrowseSettings {
    language: Language,
    order: SortOrder,
    list: bool,
    left_width: u32,
    right_width: u32,
    volume: Volume,
    cli_path: Option<PathBuf>,
    updates: updates::Preferences,
}

impl BrowseSettings {
    fn read(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    fn save(&self, path: &Path) -> Result<()> {
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&temporary, serde_json::to_vec(self)?)?;
        std::fs::rename(temporary, path)?;
        Ok(())
    }

    fn apply(&self, app: &Workspace) {
        app.set_language_index(self.language as i32);
        self.volume.apply(&app.global());
        app.set_list_mode(self.list);
        app.set_preferred_left(self.left_width as f32);
        app.set_preferred_right(self.right_width as f32);
        app.set_sort_index(
            FIELDS
                .iter()
                .position(|field| *field == self.order.by)
                .unwrap() as i32,
        );
        app.set_descending(self.order.descending);
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Location {
    filters: library::Filters,
    folder: String,
    query: String,
}

struct Visit {
    location: Location,
    gallery: Option<Page>,
    selection: Option<Entry>,
    anchor: Option<ScrollAnchor>,
}

#[derive(Clone)]
struct ScrollAnchor {
    id: String,
    offset: f32,
}

struct Folder {
    item: Entry,
    parent: Option<String>,
    open: bool,
    loaded: bool,
    loading: bool,
    cursor: String,
    children: HashSet<String>,
}

impl Folder {
    fn new(item: Entry, parent: Option<String>) -> Self {
        Self {
            item,
            parent,
            open: false,
            loaded: false,
            loading: false,
            cursor: String::new(),
            children: HashSet::new(),
        }
    }

    fn is_leaf(&self) -> bool {
        self.loaded && self.children.is_empty() && self.cursor.is_empty()
    }
}

#[derive(Clone, Copy)]
enum TreeAction {
    Toggle,
    More,
    Click(u64),
}

// For a single-page directory one listing suffices for either the tree or
// the library. A partial file listing cannot rule out folders on later pages.
fn inspect_folder(mut list: impl FnMut(bool, &str) -> Result<Page>) -> Result<Page> {
    let first = list(false, "")?;
    if first.next.is_empty() {
        return Ok(first);
    }
    let mut cursor = String::new();
    let mut seen = HashSet::new();
    loop {
        let folders = list(true, &cursor)?;
        if folders
            .entries
            .iter()
            .any(|entry| entry.kind == Kind::Folder)
        {
            return Ok(folders);
        }
        if folders.next.is_empty() {
            return Ok(first);
        }
        cursor = folders.next;
        anyhow::ensure!(
            seen.insert(cursor.clone()),
            tr!("PikPak repeated a folder page.")
        );
    }
}

enum Event {
    Manage(manage::Update),
    Setup(Option<Result<setup::CheckedCli>>),
    Version(Result<semver::Version>),
    Update(updates::Message),
    BrowserError,
    Auth(Result<Option<String>>),
    Logout(Result<()>),
    Page(u64, Location, bool, Result<Page>),
    Branch(String, TreeAction, u64, Result<Page>),
}

struct Controller {
    updater: updates::Session,
    cloud: Cloud,
    http: reqwest::blocking::Client,
    output: mpsc::Sender<Event>,
    incoming: mpsc::Receiver<Event>,
    account: Option<String>,
    busy: bool,
    location: Location,
    gallery: Page,
    history: VecDeque<Visit>,
    tabs: tabs::Tabs,
    pending_restore: Option<tabs::Restore>,
    catalog: catalog::Catalog,
    clipboard: clipboard::Clipboard,
    reveal: Option<String>,
    settings_path: PathBuf,
    settings: BrowseSettings,
    volume_changed: Option<Instant>,
    pending_magnets: VecDeque<Result<String>>,
    dropped_torrents: Vec<PathBuf>,
    uploads: Option<PendingUploads>,
    rename: rename::RenameState,
    request: u64,
    fetching_more: bool,
    cursors: HashSet<String>,
    folders: HashMap<String, Folder>,
    selected: Option<Entry>,
    marked: HashSet<String>,
    manager: manage::Manager,
    transfers: transfers::Queue,
    library: library::Library,
    previews: HashMap<String, Image>,
    unavailable: HashMap<String, Instant>,
    thumbnails: Thumbnails,
    last_schedule: Instant,
    preview_viewport: Option<(usize, usize)>,
    columns: usize,
    row_height: f32,
    inline: Session,
    viewers: HashMap<u64, Session>,
    next_window: u64,
    desktop: desktop::Desktop,
}

struct PendingUploads {
    paths: Vec<PathBuf>,
    changed: Instant,
    destination: Entry,
}

impl Controller {
    fn new(profile: PathBuf, cache: PathBuf) -> Result<Self> {
        let settings_path = profile.join("view.json");
        let settings = BrowseSettings::read(&settings_path);
        let desktop = desktop::Desktop::start(profile.join("desktop.json"));
        let cloud = Cloud::new(profile, settings.cli_path.as_deref());
        let http = https_client()?;
        let (output, incoming) = mpsc::channel();
        Ok(Self {
            updater: updates::Session::default(),
            thumbnails: Thumbnails::start(cloud.clone(), cache, http.clone()),
            cloud,
            http,
            output,
            incoming,
            account: None,
            busy: false,
            location: Location::default(),
            gallery: Page {
                entries: Vec::new(),
                next: String::new(),
            },
            folders: HashMap::from([(String::new(), Folder::new(Entry::root(), None))]),
            history: VecDeque::new(),
            tabs: tabs::Tabs::default(),
            pending_restore: None,
            catalog: catalog::Catalog::default(),
            clipboard: clipboard::Clipboard::default(),
            reveal: None,
            settings_path,
            settings,
            volume_changed: None,
            pending_magnets: VecDeque::new(),
            dropped_torrents: Vec::new(),
            uploads: None,
            rename: rename::RenameState::default(),
            request: 0,
            fetching_more: false,
            cursors: HashSet::new(),
            selected: None,
            marked: HashSet::new(),
            manager: manage::Manager::default(),
            transfers: transfers::Queue::default(),
            library: library::Library::default(),
            previews: HashMap::new(),
            unavailable: HashMap::new(),
            last_schedule: Instant::now(),
            preview_viewport: None,
            columns: 0,
            row_height: 0.0,
            inline: Session::default(),
            viewers: HashMap::new(),
            next_window: 0,
            desktop,
        })
    }

    fn background(&self, work: impl FnOnce(Cloud) -> Event + Send + 'static) {
        let cloud = self.cloud.clone();
        let output = self.output.clone();
        thread::spawn(move || {
            let _ = output.send(work(cloud));
        });
    }

    fn update_nav(&self, app: &Workspace) {
        app.set_busy(self.busy);
        app.set_connected(self.account.is_some());
        app.set_can_back(!self.history.is_empty());
        app.set_fetching_more(self.fetching_more);
        app.set_can_more(!self.fetching_more && !self.gallery.next.is_empty());
    }

    fn notice(&self, app: &Workspace, message: String) {
        app.set_notice_action("".into());
        app.set_notice(message.into());
        app.invoke_show_notice();
    }

    fn authenticate(&mut self, app: &Workspace, login: bool) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.update_nav(app);
        if login {
            app.set_status(
                tr!("Approve read access in the official PikPak browser window.").into(),
            );
        }
        self.background(move |cloud| {
            Event::Auth(if login {
                cloud.login().and_then(|()| cloud.account())
            } else {
                cloud.account()
            })
        });
    }

    fn account_action(&mut self, app: &Workspace) {
        if self.busy {
            return;
        }
        if self.account.is_some() {
            self.busy = true;
            self.request += 1;
            self.fetching_more = false;
            self.update_nav(app);
            self.background(|cloud| Event::Logout(cloud.logout()));
        } else {
            self.authenticate(app, true);
        }
    }

    fn navigate(&mut self, app: &Workspace, id: String) {
        if let Some(branch) = id.strip_prefix("more-folders:") {
            self.branch(app, branch.to_owned(), TreeAction::More);
            return;
        }
        self.load(
            app,
            Location {
                folder: id,
                query: String::new(),
                filters: Default::default(),
            },
            false,
        );
    }

    fn load(&mut self, app: &Workspace, location: Location, append: bool) {
        if self.busy || self.account.is_none() {
            return;
        }
        let cursor = if append {
            if self.fetching_more || self.gallery.next.is_empty() {
                return;
            }
            self.fetching_more = true;
            self.cursors.insert(self.gallery.next.clone());
            app.set_status("".into());
            self.gallery.next.clone()
        } else {
            self.request += 1;
            self.reveal = None;
            self.cursors.clear();
            self.fetching_more = false;
            self.busy = true;
            app.set_status(
                if location.query.is_empty() {
                    tr!("Loading folder…")
                } else {
                    tr!("Searching My Drive…")
                }
                .into(),
            );
            String::new()
        };
        let request = self.request;
        self.update_nav(app);
        self.background(move |cloud| {
            let result = if location.query.is_empty() {
                cloud.list(&location.folder, "", &cursor, false, 100)
            } else {
                cloud.search_scoped(
                    &location.query,
                    location.filters.local.then_some(location.folder.as_str()),
                    location.filters.kind,
                    &cursor,
                )
            };
            Event::Page(request, location, append, result)
        });
    }

    fn anchor(&self, app: &Workspace) -> Option<ScrollAnchor> {
        if self.columns == 0 || self.row_height <= 0.0 || app.get_gallery_y() >= 0.0 {
            return None;
        }
        let y = -app.get_gallery_y();
        let index = (y / self.row_height) as usize * self.columns;
        self.gallery.entries.get(index).map(|entry| ScrollAnchor {
            id: entry.id.clone(),
            offset: y % self.row_height,
        })
    }

    fn restore_anchor(&self, app: &Workspace, anchor: Option<ScrollAnchor>) {
        let scroll = anchor
            .and_then(|anchor| {
                let index = self
                    .gallery
                    .entries
                    .iter()
                    .position(|entry| entry.id == anchor.id)?;
                Some(
                    (index / self.columns) as f32 * self.row_height
                        + anchor.offset.min(self.row_height - 1.0),
                )
            })
            .unwrap_or_default();
        app.invoke_scroll_to(scroll);
    }

    fn remember(&mut self, app: &Workspace) {
        let visit = self.snapshot(app);
        if self.history.len() >= 16 {
            self.history.pop_front();
        }
        self.history.push_back(visit);
    }

    fn back(&mut self, app: &Workspace) {
        if self.busy {
            return;
        }
        if let Some(visit) = self.history.pop_back() {
            self.reveal = None;
            self.request += 1;
            self.fetching_more = false;
            self.cursors.clear();
            self.restore_visit(app, visit, HashSet::new());
        }
    }

    fn show_entries(&mut self, page: Page, append: bool) {
        if append {
            let mut known: HashSet<_> = self
                .gallery
                .entries
                .iter()
                .map(|entry| entry.id.clone())
                .collect();
            self.gallery.entries.extend(
                page.entries
                    .into_iter()
                    .filter(|entry| known.insert(entry.id.clone())),
            );
            self.gallery.next = page.next;
        } else {
            self.gallery = page;
        }
        self.apply_order();
    }

    fn apply_order(&mut self) {
        self.gallery
            .entries
            .sort_by(|a, b| self.settings.order.compare(a, b));
        for session in self
            .viewers
            .values_mut()
            .chain(std::iter::once(&mut self.inline))
        {
            if Some(&self.location) == session.queue_location.as_ref() {
                session.update_queue(&self.gallery.entries);
            }
        }
    }

    fn set_view(&mut self, app: &Workspace, list: bool) {
        if self.settings.list == list {
            return;
        }
        let anchor = self.anchor(app);
        self.settings.list = list;
        self.settings.apply(app);
        self.render_gallery(app);
        self.restore_anchor(app, anchor);
        self.save_settings(app);
    }

    fn sort(&mut self, app: &Workspace, index: i32) {
        let Some(&by) = FIELDS.get(index as usize) else {
            return;
        };
        let order = &mut self.settings.order;
        order.descending = if order.by == by {
            !order.descending
        } else {
            matches!(by, SortBy::Modified | SortBy::Size)
        };
        order.by = by;
        self.settings.apply(app);
        self.apply_order();
        self.render_tree(app);
        self.render_gallery(app);
        app.invoke_scroll_to(0.0);
        self.save_settings(app);
    }

    fn choose_language(&mut self, app: &Workspace, language: Language) {
        let previous = self.settings.language;
        if language == previous {
            return;
        }
        let platform_hint = app.get_update_status() == updates::platform_hint();
        if language.select().is_err() {
            app.set_language_index(previous as i32);
            self.notice(app, tr!("Could not change the language.").into());
            return;
        }
        self.settings.language = language;
        app.set_language_index(language as i32);
        app.set_status(previous.refresh_status(&app.get_status()));
        app.set_install_hint(updates::install_hint().into());
        app.set_update_status(if platform_hint {
            updates::platform_hint().into()
        } else {
            previous.refresh_status(&app.get_update_status())
        });
        // Refresh labels without navigating, resetting the selection, or reloading the drive.
        self.render_path(app);
        self.render_tree(app);
        self.render_gallery(app);
        self.library.shortcuts(app);
        self.transfers.present(app);
        self.catalog.refresh_language(app, previous);
        for session in self.viewers.values().chain(std::iter::once(&self.inline)) {
            session.refresh_language(app, previous);
        }
        self.save_settings(app);
    }

    fn save_settings(&self, app: &Workspace) {
        if self.settings.save(&self.settings_path).is_err() {
            app.set_status(tr!("Could not save your view settings for next time.").into());
        }
    }

    fn seed_folders(
        &mut self,
        parent: &str,
        entries: &[Entry],
        append: bool,
        cursor: Option<String>,
    ) {
        for item in entries
            .iter()
            .filter(|item| item.kind == Kind::Folder && item.id != parent)
        {
            let node = self
                .folders
                .entry(item.id.clone())
                .or_insert_with(|| Folder::new(item.clone(), Some(parent.to_owned())));
            if node.item.revision != item.revision {
                node.loaded = false;
                node.cursor.clear();
                node.children.clear();
                node.open = false;
                node.loading = false;
            }
            node.item = item.clone();
            node.parent = Some(parent.to_owned());
        }
        if let Some(root) = self.folders.get_mut(parent) {
            if !append {
                root.children.clear();
            }
            root.children.extend(
                entries
                    .iter()
                    .filter(|item| item.kind == Kind::Folder && item.id != parent)
                    .map(|item| item.id.clone()),
            );
            root.loaded = cursor.is_some();
            root.cursor = cursor.unwrap_or_default();
            root.loading = false;
        }
    }

    fn branch(&mut self, app: &Workspace, id: String, action: TreeAction) {
        if self.account.is_none() {
            return;
        }
        let Some(folder) = self.folders.get_mut(&id) else {
            return;
        };
        if matches!(action, TreeAction::Click(_)) && folder.is_leaf() {
            if self.location.folder != id || !self.location.query.is_empty() {
                self.navigate(app, id);
            }
            return;
        }
        let more = matches!(action, TreeAction::More);
        if !more {
            folder.open = !folder.open;
        }
        let gallery_loading =
            self.location.query.is_empty() && id == self.location.folder && self.fetching_more;
        let request = folder.open
            && !gallery_loading
            && if more {
                !folder.cursor.is_empty() && !folder.loading
            } else {
                !folder.loaded && !folder.loading
            };
        let token = if more {
            folder.cursor.clone()
        } else {
            String::new()
        };
        if request {
            folder.loading = true;
        }
        self.render_tree(app);
        if request {
            let generation = self.thumbnails.generation();
            self.background(move |cloud| {
                let page = match action {
                    TreeAction::Click(_) => inspect_folder(|folders_only, cursor| {
                        cloud.list(&id, "", cursor, folders_only, 100)
                    }),
                    _ => cloud.list(&id, "", &token, true, 100),
                };
                Event::Branch(id, action, generation, page)
            });
        }
    }

    fn tree_rows(
        &self,
        id: &str,
        depth: i32,
        rows: &mut Vec<FolderLine>,
        ancestors: &mut Vec<String>,
    ) {
        if ancestors.iter().any(|seen| seen == id) || depth > 40 {
            return;
        }
        let Some(folder) = self.folders.get(id) else {
            return;
        };
        rows.push(FolderLine {
            id: folder.item.id.as_str().into(),
            title: if folder.loading {
                format!("{}…", folder.item.display_name()).into()
            } else {
                folder.item.display_name().into()
            },
            depth,
            open: folder.open,
            expandable: !folder.is_leaf(),
        });
        if !folder.open {
            return;
        }
        ancestors.push(id.to_owned());
        let mut children: Vec<_> = folder
            .children
            .iter()
            .filter_map(|child| self.folders.get(child))
            .collect();
        children.sort_by(|a, b| self.settings.order.compare(&a.item, &b.item));
        for child in children {
            self.tree_rows(&child.item.id, depth + 1, rows, ancestors);
        }
        ancestors.pop();
        if !folder.cursor.is_empty() {
            rows.push(FolderLine {
                id: format!("more-folders:{id}").into(),
                title: tr!("More folders").into(),
                depth: depth + 1,
                open: false,
                expandable: false,
            });
        }
    }

    fn render_tree(&self, app: &Workspace) {
        let previous = app.get_folders().row_data(app.get_tree_index() as usize);
        let mut rows = Vec::new();
        self.tree_rows("", 0, &mut rows, &mut Vec::new());
        let chosen = previous
            .and_then(|line| rows.iter().position(|row| row.id == line.id))
            .or_else(|| rows.iter().position(|row| row.id == self.location.folder))
            .unwrap_or_default();
        // Replacing the model would destroy the row between the two presses
        // of a double-click, particularly when its children first appear.
        let current = app.get_folders();
        if let Some(tree) = current.as_any().downcast_ref::<VecModel<FolderLine>>() {
            let count = tree.row_count();
            for index in (rows.len()..count).rev() {
                tree.remove(index);
            }
            let mut rows = rows.into_iter();
            for (index, row) in rows.by_ref().take(count).enumerate() {
                if tree.row_data(index).as_ref() != Some(&row) {
                    tree.set_row_data(index, row);
                }
            }
            if !rows.as_slice().is_empty() {
                tree.extend(rows);
            }
        } else {
            app.set_folders(model(rows));
        }
        app.set_tree_index(chosen as i32);
    }

    fn render_path(&self, app: &Workspace) {
        let mut names = Vec::new();
        let mut id = Some(self.location.folder.as_str());
        while let Some(key) = id {
            let Some(node) = self.folders.get(key) else {
                break;
            };
            if names.len() == 40 {
                break;
            }
            names.push(PathPart {
                id: key.into(),
                title: node.item.display_name().into(),
            });
            id = node.parent.as_deref();
        }
        let title = self
            .folders
            .get(&self.location.folder)
            .map(|folder| folder.item.display_name())
            .unwrap_or(tr!("My Drive"));
        let title = if self.location.query.is_empty() {
            title.to_owned()
        } else {
            tr!("Results for “{}”", self.location.query)
        };
        names.reverse();
        if names.len() > 3 {
            names.drain(1..names.len() - 2);
        }
        if !self.location.query.is_empty() {
            names = vec![PathPart {
                id: "".into(),
                title: tr!("My Drive").into(),
            }];
        }
        app.set_path(model(names));
        app.set_title_text(title.into());
        self.render_tabs(app);
    }

    fn render_location(&mut self, app: &Workspace) {
        self.render_path(app);
        app.set_status("".into());
        self.location.filters.apply(app);
        app.set_searching(!self.location.query.is_empty() || self.location.filters.active());
        app.set_nav_selected(self.location.folder.as_str().into());
        app.set_search_text(self.location.query.as_str().into());
        self.select(app, None);
        app.set_compact_detail(false);
        self.render_tree(app);
        self.render_gallery(app);
        self.update_nav(app);
    }

    fn preview(&self, entry: &Entry) -> Option<Image> {
        let key = self.job(entry).key();
        self.previews.get(&key).cloned()
    }

    fn render_gallery(&mut self, app: &Workspace) {
        self.preview_viewport = None;
        let columns = app.get_columns().max(1) as usize;
        self.columns = columns;
        self.row_height = app.get_row_height().max(1.0);
        let rows: Vec<_> = self
            .gallery
            .entries
            .chunks(columns)
            .map(|entries| GalleryRow {
                cards: model(
                    entries
                        .iter()
                        .map(|entry| {
                            let picture = self.preview(entry);
                            CardData {
                                id: entry.id.as_str().into(),
                                title: entry.name.as_str().into(),
                                kind: entry.kind.label().into(),
                                size: entry.size.as_str().into(),
                                modified: entry.modified_label().into(),
                                art: picture.is_some(),
                                image: picture.unwrap_or_default(),
                                marked: self.marked.contains(&entry.id),
                                starred: entry.starred,
                            }
                        })
                        .collect(),
                ),
            })
            .collect();
        let count = self.gallery.entries.len();
        let categories = [
            (Kind::Folder, tr!("Folders")),
            (Kind::Video, tr!("Videos")),
            (Kind::Audio, tr!("Audio")),
            (Kind::Image, tr!("Images")),
            (Kind::File, tr!("Other files")),
        ];
        let contents = categories
            .into_iter()
            .filter_map(|(kind, label)| {
                let count = self
                    .gallery
                    .entries
                    .iter()
                    .filter(|entry| entry.kind == kind)
                    .count() as i32;
                (count > 0).then(|| Category {
                    label: label.into(),
                    count,
                })
            })
            .collect();
        app.set_contents(model(contents));
        app.set_entry_count(count as i32);
        app.set_count_text(if self.account.is_some() {
            format!(
                "{count} {}",
                if count == 1 {
                    tr!("item")
                } else {
                    tr!("items")
                }
            )
            .into()
        } else {
            "".into()
        });
        app.set_rows(model(rows));
        for session in self.viewers.values().chain(std::iter::once(&self.inline)) {
            session.update_queue_controls(app);
        }
        self.render_selection(app);
    }

    fn update_gallery_art(&self, app: &Workspace, id: &str, key: &str, picture: Image) {
        let Some(index) = self.gallery.entries.iter().position(|entry| entry.id == id) else {
            return;
        };
        if self.columns == 0 || key != self.job(&self.gallery.entries[index]).key() {
            return;
        }
        let rows = app.get_rows();
        let Some(row) = rows.row_data(index / self.columns) else {
            return;
        };
        let column = index % self.columns;
        if let Some(mut card) = row.cards.row_data(column) {
            if card.id != id {
                return;
            }
            card.art = true;
            card.image = picture;
            row.cards.set_row_data(column, card);
        }
    }

    fn lookup(&self, id: &str) -> Option<Entry> {
        self.gallery
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
            .or_else(|| self.folders.get(id).map(|folder| folder.item.clone()))
    }

    fn select(&mut self, app: &Workspace, entry: Option<Entry>) {
        self.pending_restore = None;
        self.preview_viewport = None;
        self.selected = entry;
        if self.marked.is_empty() {
            self.render_selection(app);
        } else {
            self.marked.clear();
            self.render_gallery(app);
        }
    }

    fn select_index(&mut self, app: &Workspace, index: i32) {
        let Some(entry) = self.gallery.entries.get(index as usize).cloned() else {
            return;
        };
        self.select(app, Some(entry));
        let top = (index as usize / self.columns) as f32 * self.row_height;
        let scroll = -app.get_gallery_y();
        if top < scroll {
            app.invoke_scroll_to(top);
        } else if top + self.row_height > scroll + app.get_gallery_height() {
            app.invoke_scroll_to(top + self.row_height - app.get_gallery_height());
        }
    }

    fn render_selection(&self, app: &Workspace) {
        let count = if self.marked.is_empty() {
            usize::from(
                self.selected
                    .as_ref()
                    .is_some_and(|item| !item.id.is_empty()),
            )
        } else {
            self.marked.len()
        };
        app.global::<Tools>().set_count(count as i32);
        let index = self.selected.as_ref().and_then(|selected| {
            self.gallery
                .entries
                .iter()
                .position(|entry| entry.id == selected.id)
        });
        app.set_selected_index(index.map(|i| i as i32).unwrap_or(-1));
        app.set_has_selection(self.selected.is_some());
        let Some(entry) = &self.selected else {
            app.set_selected_id("".into());
            app.set_detail_title(tr!("Preview").into());
            app.set_detail_note(tr!("Select a file or folder to preview it.").into());
            app.set_preview_art(false);
            app.set_cover(Image::default());
            app.set_can_open(false);
            return;
        };
        let picture = self.preview(entry);
        app.set_detail_kind(entry.kind.label().into());
        app.set_selection_starred(entry.starred);
        app.set_is_pinned(self.library.pins.iter().any(|item| item.id == entry.id));
        app.set_detail_modified(entry.modified_label().into());
        let mut detail = entry.kind.display_label().to_owned();
        if !entry.size.is_empty() {
            detail = format!("{detail} · {}", entry.size);
        }
        if entry.seconds > 0 {
            detail.push_str(&format!(
                "  ·  {}:{:02}",
                entry.seconds / 60,
                entry.seconds % 60
            ));
        }
        if entry.height > 0 {
            detail.push_str(&format!("  ·  {}p", entry.height));
        }
        if entry.kind == Kind::Folder {
            detail.push_str(tr!("\nDouble-click or press Enter to open."));
        }
        if picture.is_none()
            && !entry.id.is_empty()
            && matches!(entry.kind, Kind::Video | Kind::Folder | Kind::Image)
        {
            if self.unavailable.contains_key(&self.job(entry).key()) {
                detail.push_str(tr!("\nNo thumbnail is available for this item."));
            } else {
                detail.push_str(tr!("\nFetching preview…"));
            }
        }
        app.set_selected_id(entry.id.as_str().into());
        app.set_detail_title(entry.display_name().into());
        app.set_detail_note(detail.into());
        app.set_preview_art(picture.is_some());
        app.set_cover(picture.unwrap_or_default());
        app.set_selection_action(
            if entry.kind == Kind::Image {
                tr!("View image")
            } else {
                tr!("Play")
            }
            .into(),
        );
        app.set_can_open(
            count == 1 && matches!(entry.kind, Kind::Video | Kind::Audio | Kind::Image),
        );
    }

    fn open_entry(&mut self, app: &Workspace, entry: Entry) {
        if self.account.is_none() {
            return;
        }
        if entry.kind == Kind::Folder {
            let id = entry.id.clone();
            let parent = self
                .location
                .query
                .is_empty()
                .then(|| self.location.folder.clone());
            self.folders
                .entry(id.clone())
                .or_insert_with(|| Folder::new(entry, parent));
            self.navigate(app, id);
            return;
        }
        self.select(app, Some(entry.clone()));
        if entry.kind != Kind::File {
            self.open_inline(app, entry);
        }
    }

    fn clear_account(&mut self, app: &Workspace) {
        self.request += 1;
        self.fetching_more = false;
        self.pending_magnets.clear();
        self.dropped_torrents.clear();
        self.uploads = None;
        self.reset_rename(app);
        self.save_library(app, true);
        self.library = library::Library::default();
        self.library.shortcuts(app);
        self.manager = manage::Manager::default();
        self.transfers = transfers::Queue::default();
        self.transfers.present(app);
        app.global::<crate::Transfers>().set_shown(false);
        self.clipboard = clipboard::Clipboard::default();
        app.set_drag_token(self.clipboard.token().into());
        self.thumbnails.reset(self.account.take().as_deref());
        self.gallery = Page {
            entries: Vec::new(),
            next: String::new(),
        };
        self.folders.clear();
        self.folders
            .insert(String::new(), Folder::new(Entry::root(), None));
        self.location = Location::default();
        self.reveal = None;
        self.history.clear();
        self.tabs = tabs::Tabs::default();
        self.pending_restore = None;
        self.catalog.clear(app);
        self.marked.clear();
        self.previews.clear();
        self.unavailable.clear();
        self.close_players(app);
        app.set_notice("".into());
        self.render_location(app);
    }

    fn finish_page(
        &mut self,
        app: &Workspace,
        location: Location,
        append: bool,
        result: Result<Page>,
    ) {
        self.busy = false;
        self.fetching_more = false;
        match result {
            Ok(mut batch) => {
                if self.cursors.contains(&batch.next) {
                    batch.next.clear();
                }
                if !append && location != self.location {
                    self.remember(app);
                }
                if location != self.location {
                    self.pending_restore = None;
                }
                let pending = self.pending_restore.take();
                let draft = (pending.is_some() && !append).then(|| app.get_search_text());
                let anchor = append.then(|| self.anchor(app)).flatten();
                let keep = if self.location == location {
                    self.selected.clone()
                } else {
                    None
                };
                if location.query.is_empty() {
                    let cursor = batch.next.is_empty().then(String::new);
                    self.seed_folders(&location.folder, &batch.entries, append, cursor);
                    if !append && let Some(node) = self.folders.get_mut(&location.folder) {
                        node.open = true;
                    }
                }
                batch
                    .entries
                    .retain(|entry| location.filters.matches(entry));
                self.location = location;
                self.show_entries(batch, append);
                if append {
                    self.render_tree(app);
                    self.render_gallery(app);
                } else {
                    self.render_location(app);
                    if let Some(entry) = keep {
                        self.select(app, self.lookup(&entry.id));
                    }
                }
                self.restore_anchor(app, anchor);
                if let Some(draft) = draft {
                    app.set_search_text(draft);
                }
                if let Some(restore) = pending {
                    self.restore_selection(app, restore);
                }
                if let Some(id) = self.reveal.as_deref() {
                    if let Some(index) = self.gallery.entries.iter().position(|item| item.id == id)
                    {
                        self.reveal = None;
                        self.select_index(app, index as i32);
                        app.invoke_focus_library();
                    } else if self.gallery.next.is_empty() {
                        self.reveal = None;
                        self.notice(
                            app,
                            tr!("The item moved or was removed. Refresh the local index.").into(),
                        );
                    }
                }
                if !self.gallery.next.is_empty() {
                    self.load(app, self.location.clone(), true);
                }
            }
            Err(error) => app.set_status(error.to_string().into()),
        }
        self.update_nav(app);
    }

    fn handle(&mut self, app: &Workspace, event: Event) {
        match event {
            Event::Manage(update) => self.management_event(app, update),
            Event::Setup(result) => self.finish_setup(app, result),
            Event::Version(result) => self.finish_update_check(app, result),
            Event::Update(message) => self.handle_update(app, message),
            Event::BrowserError => self.notice(
                app,
                tr!("Could not open the browser. Check your default browser settings.").into(),
            ),
            Event::Auth(result) => {
                self.busy = false;
                app.set_needs_cli(
                    result
                        .as_ref()
                        .is_err_and(|e| e.is::<cloud::CliUnavailable>()),
                );
                self.account = result.as_ref().ok().and_then(Clone::clone);
                self.load_library(app);
                self.update_nav(app);
                match result {
                    Ok(Some(_)) => self.load(app, Location::default(), false),
                    Ok(None) => app.set_status(tr!("Sign in to connect your PikPak drive.").into()),
                    Err(error) => app.set_status(error.to_string().into()),
                }
            }
            Event::Logout(result) => {
                self.busy = false;
                match result {
                    Ok(()) => self.clear_account(app),
                    Err(error) => app.set_status(error.to_string().into()),
                }
                self.update_nav(app);
            }
            Event::Page(request, location, append, result) => {
                if request == self.request {
                    self.finish_page(app, location, append, result);
                }
            }
            Event::Branch(parent, action, generation, result) => {
                if self.account.is_none()
                    || generation != self.thumbnails.generation()
                    || !self
                        .folders
                        .get(&parent)
                        .is_some_and(|folder| folder.loading)
                {
                    return;
                }
                match result {
                    Ok(batch) => {
                        let leaf = matches!(action, TreeAction::Click(_))
                            && !batch.entries.iter().any(|e| e.kind == Kind::Folder);
                        if leaf
                            && matches!(action, TreeAction::Click(request) if request == self.request)
                            && !self.busy
                            && self.folders[&parent].open
                            && self
                                .selected
                                .as_ref()
                                .is_some_and(|entry| entry.id == parent)
                            && !app.global::<Tools>().get_shown()
                        {
                            self.request += 1;
                            self.cursors.clear();
                            let location = Location {
                                folder: parent,
                                query: String::new(),
                                filters: Default::default(),
                            };
                            self.finish_page(app, location, false, Ok(batch));
                            return;
                        }
                        // A cancelled leaf click can still teach the tree that
                        // this folder has no children. Its file cursor isn't a tree cursor.
                        let cursor = if leaf { String::new() } else { batch.next };
                        self.seed_folders(
                            &parent,
                            &batch.entries,
                            matches!(action, TreeAction::More),
                            Some(cursor),
                        );
                    }
                    Err(error) => {
                        if let Some(node) = self.folders.get_mut(&parent) {
                            node.loading = false;
                        }
                        app.set_status(error.to_string().into());
                    }
                }
                self.render_tree(app);
            }
        }
    }

    fn job(&self, entry: &Entry) -> Job {
        Job {
            account: self.account.clone().unwrap_or_default(),
            entry: entry.clone(),
            generation: self.thumbnails.generation(),
        }
    }

    fn schedule_previews(&mut self, app: &Workspace) {
        if self.account.is_none() || self.last_schedule.elapsed() < Duration::from_millis(40) {
            return;
        }
        self.last_schedule = Instant::now();
        let viewport = self.visible_range(app);
        let bounds = (viewport.start, viewport.end);
        if self.preview_viewport == Some(bounds)
            && self
                .unavailable
                .values()
                .all(|until| *until > self.last_schedule)
        {
            return;
        }
        self.preview_viewport = Some(bounds);
        self.unavailable.retain(|_, until| *until > Instant::now());
        if app.global::<Transport>().get_fullscreen_player() {
            self.thumbnails.visible(Vec::new());
            return;
        }
        let entries = &self.gallery.entries[viewport];
        let selected = self.selected.as_ref().filter(|entry| !entry.id.is_empty());
        let jobs: Vec<_> = selected
            .into_iter()
            .chain(entries.iter().filter(|entry| Some(*entry) != selected))
            .filter(|entry| matches!(entry.kind, Kind::Video | Kind::Image | Kind::Folder))
            .map(|entry| self.job(entry))
            .filter(|job| {
                !self.previews.contains_key(&job.key())
                    && !self.unavailable.contains_key(&job.key())
            })
            .collect();
        self.thumbnails.visible(jobs);
    }

    fn visible_range(&self, app: &Workspace) -> std::ops::Range<usize> {
        if !app.get_browser_visible() || self.row_height <= 0.0 {
            return 0..0;
        }
        let length = self.gallery.entries.len();
        let start_row = (-app.get_gallery_y()).max(0.0) / self.row_height;
        let end_row = (start_row + app.get_gallery_height().max(self.row_height) / self.row_height)
            .ceil() as usize
            + 1;
        (start_row as usize * self.columns).min(length)..(end_row * self.columns).min(length)
    }

    fn incoming_link(&mut self, argument: &str) {
        let path = reqwest::Url::parse(argument)
            .ok()
            .and_then(|url| url.to_file_path().ok())
            .unwrap_or_else(|| PathBuf::from(argument));
        if path.is_absolute()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("torrent"))
        {
            self.dropped_torrents.push(path);
        } else {
            self.pending_magnets
                .push_back(crate::operations::incoming_magnet(argument));
        }
    }

    fn hide_to_tray(&mut self, app: &Workspace) {
        if !self.desktop.hide(app.window()) {
            self.notice(app, tr!("System tray unavailable. The window will stay open. Ubuntu needs an AppIndicator tray host.").into());
        }
    }

    fn request_quit(&mut self, app: &Workspace) -> bool {
        if self.updater.busy() {
            self.desktop.show(app.window());
            app.invoke_show_updates();
            return false;
        }
        if app.global::<crate::RenameTools>().get_started()
            && app.global::<crate::RenameTools>().get_working()
        {
            self.desktop.show(app.window());
            return false;
        }
        if self.block_transfer_close(app) {
            self.desktop.show(app.window());
            return false;
        }
        self.desktop.capture("workspace", app.window());
        if self.volume_changed.take().is_some() {
            self.save_settings(app);
        }
        self.close_players(app);
        self.save_library(app, true);
        let _ = slint::quit_event_loop();
        true
    }

    fn activation(&mut self, app: &Workspace, argument: &str) {
        self.desktop.show(app.window());
        if argument.is_empty() {
            return;
        }
        let tools = app.global::<Tools>();
        if tools.get_page() == Tool::Tasks && !tools.get_working() {
            self.close_tools(app, false);
        }
        if tools.get_page() == Tool::Cloud && tools.get_value() == argument {
            return;
        }
        if !self
            .pending_magnets
            .iter()
            .any(|item| item.as_deref().is_ok_and(|url| url == argument))
        {
            self.incoming_link(argument);
        }
    }

    fn tick(&mut self, app: &Workspace) {
        for action in self.desktop.poll(app.window()) {
            match action {
                desktop::Action::Show => self.desktop.show(app.window()),
                desktop::Action::Hide => self.hide_to_tray(app),
                desktop::Action::Quit => {
                    self.request_quit(app);
                }
                desktop::Action::Available(_) => {}
            }
        }
        app.set_tray_available(self.desktop.available);
        self.catalog.poll(app);
        self.poll_rename(app);
        self.tick_transfers(app);
        while let Ok(event) = self.incoming.try_recv() {
            self.handle(app, event);
        }
        if self.account.is_some()
            && !self.busy
            && !self.dropped_torrents.is_empty()
            && (!app.get_modal_open() || app.global::<Tools>().get_page() == Tool::Cloud)
            && !app.global::<Tools>().get_working()
        {
            let paths = std::mem::take(&mut self.dropped_torrents);
            self.import_torrents(app, Some(paths));
        }
        if self.account.is_some()
            && !self.busy
            && !app.get_modal_open()
            && !app.global::<Tools>().get_working()
            && let Some(link) = self.pending_magnets.pop_front()
        {
            match link {
                Ok(link) => {
                    self.show_tools(app, Tool::Cloud);
                    let tools = app.global::<Tools>();
                    tools.set_value(link.into());
                    tools.set_note(tr!("Opened from a magnet link. Confirm the destination to start the cloud download.").into());
                }
                Err(_) => self.notice(
                    app,
                    tr!("Invalid magnet link. No download was started.").into(),
                ),
            }
        }
        if self.account.is_some()
            && !self.busy
            && !app.get_modal_open()
            && !app.global::<Tools>().get_working()
            && self
                .uploads
                .as_ref()
                .is_some_and(|batch| batch.changed.elapsed() >= Duration::from_millis(150))
            && let Some(batch) = self.uploads.take()
        {
            self.review_upload(app, batch.paths, batch.destination);
        }
        if self
            .volume_changed
            .is_some_and(|changed| changed.elapsed() >= Duration::from_millis(200))
        {
            self.save_settings(app);
            self.volume_changed = None;
        }
        self.poll_tasks(app);
        self.watch_tasks(app);
        let changed = app.get_browser_visible()
            && (app.get_columns().max(1) as usize != self.columns
                || (app.get_row_height() - self.row_height).abs() > 0.5);
        while let Ok(result) = self.thumbnails.results.try_recv() {
            if result.generation != self.thumbnails.generation() {
                continue;
            }
            self.preview_viewport = None;
            if let Some(pixels) = result.pixels {
                if self.previews.len() >= 192 {
                    let visible: HashSet<_> = self.gallery.entries[self.visible_range(app)]
                        .iter()
                        .chain(self.selected.iter())
                        .map(|entry| self.job(entry).key())
                        .collect();
                    let old = self
                        .previews
                        .keys()
                        .find(|key| !visible.contains(*key))
                        .or_else(|| self.previews.keys().next())
                        .cloned();
                    if let Some(old) = old {
                        self.previews.remove(&old);
                    }
                }
                let picture = to_image(&pixels);
                self.previews.insert(result.key.clone(), picture.clone());
                self.show_loading_cover(app, &result.key, &picture);
                self.update_gallery_art(app, &result.item_id, &result.key, picture);
            } else {
                self.unavailable
                    .insert(result.key, Instant::now() + Duration::from_secs(300));
            }
            if self
                .selected
                .as_ref()
                .is_some_and(|entry| entry.id == result.item_id)
            {
                self.render_selection(app);
            }
        }
        if changed {
            let anchor = self.anchor(app);
            self.render_gallery(app);
            self.restore_anchor(app, anchor);
        }
        if self.row_height > 0.0 {
            self.schedule_previews(app);
        }
        self.tick_players(app);
        self.save_library(app, false);
    }
}

fn model<T: Clone + 'static>(values: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(values)).into()
}

fn to_image(pixels: &Pixels) -> Image {
    let mut image = SharedPixelBuffer::<Rgb8Pixel>::new(pixels.width, pixels.height);
    image.make_mut_bytes().copy_from_slice(&pixels.rgb);
    Image::from_rgb8(image)
}

pub fn run(
    profile: PathBuf,
    instance: crate::instance::Instance,
    launch: Option<&str>,
) -> Result<()> {
    let cache = xdg("XDG_CACHE_HOME", ".cache").join("pikpak-media-rust/previews");
    let app = Workspace::new()?;
    slint::set_xdg_app_id("io.github.PikPakMedia.Rust")?;
    let state = Rc::new(RefCell::new(Controller::new(profile, cache)?));
    state.borrow().settings.language.select()?;
    if let Some(argument) = launch.filter(|arg| *arg != "--update-failed") {
        state.borrow_mut().incoming_link(argument);
    }
    state.borrow().settings.apply(&app);
    let weak = app.as_weak();
    let drop_state = Rc::downgrade(&state);
    app.window().on_winit_window_event(move |_, event| {
        if let WindowEvent::DroppedFile(path) = event
            && let (Some(state), Some(app)) = (drop_state.upgrade(), weak.upgrade())
        {
            let mut state = state.borrow_mut();
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("torrent"))
            {
                state.dropped_torrents.push(path.clone());
            } else if state.inline.has_video()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("srt") || e.eq_ignore_ascii_case("vtt"))
            {
                state.subtitle(&app, 0, Some(path.clone()));
            } else if state.account.is_some() {
                let destination = state
                    .folders
                    .get(&state.location.folder)
                    .map(|f| f.item.clone())
                    .unwrap_or_else(Entry::root);
                let batch = state.uploads.get_or_insert_with(|| PendingUploads {
                    paths: Vec::new(),
                    changed: Instant::now(),
                    destination,
                });
                batch.changed = Instant::now();
                batch.paths.push(path.clone());
            }
            return EventResult::PreventDefault;
        }
        if matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Back,
                ..
            }
        ) && let Some(app) = weak.upgrade()
            && app.get_mouse_back_enabled()
        {
            app.invoke_back();
            return EventResult::PreventDefault;
        }
        EventResult::Propagate
    });

    macro_rules! bind {
        ($target:ident, $callback:ident, |$controller:ident, $window:ident $(, $parameter:ident)*| $code:block) => {{
            let state = Rc::downgrade(&state);
            let weak = app.as_weak();
            $target.$callback(move |$($parameter),*| {
                if let (Some($window), Some(state)) = (weak.upgrade(), state.upgrade()) {
                    let mut inner = state.borrow_mut();
                    let $controller = &mut *inner;
                    $code
                }
            });
        }};
    }

    clipboard::bind(&app, &state);
    bind!(app, on_choose_language, |state, app, index| {
        state.choose_language(&app, Language::from_index(index));
    });
    bind!(app, on_check_cli, |state, app, browse| {
        state.check_cli(&app, browse);
    });
    bind!(app, on_get_cli, |state, _app| {
        state.open_browser("https://mypikpak.com/en-US/cli".to_owned());
    });
    bind!(app, on_check_updates, |state, app| {
        state.check_updates(&app);
    });
    bind!(app, on_download_update, |state, app, restart| {
        state.download_update(&app, restart);
    });
    bind!(app, on_cancel_update, |state, app| {
        state.cancel_update(&app);
    });
    bind!(app, on_install_update, |state, app| {
        state.install_update(&app);
    });
    bind!(app, on_show_download, |state, _app| {
        state.show_update_folder();
    });
    bind!(app, on_auto_updates_changed, |state, app, enabled| {
        state.settings.updates.disabled = !enabled;
        state.save_settings(&app);
    });
    bind!(app, on_open_update, |state, app| {
        state.open_update(&app);
    });
    bind!(app, on_clipboard_copy, |state, app, cut| {
        state.copy_selection(&app, cut);
    });
    bind!(app, on_clipboard_paste, |state, app| {
        state.paste_selection(&app);
    });
    bind!(app, on_drop_files, |state, app, data, folder, copy| {
        state.drop_selection(&app, &data, &folder, copy);
    });
    bind!(app, on_drop_on_tab, |state, app, data, index, copy| {
        state.drop_on_tab(&app, &data, index, copy);
    });

    bind!(app, on_pin_tab, |state, app| {
        state.pin_tab(&app);
    });
    bind!(app, on_new_tab, |state, app, id| {
        state.new_tab(&app, id.as_str());
    });
    bind!(app, on_switch_tab, |state, app, index| {
        state.switch_tab(&app, index as usize);
    });
    bind!(app, on_close_tab, |state, app, index| {
        state.close_tab(&app, index as usize);
    });
    let index_tools = app.global::<crate::IndexTools>();
    bind!(index_tools, on_scan, |state, app| {
        if state.account.is_some() {
            state.catalog.start(&app, state.cloud.clone());
        }
    });
    bind!(index_tools, on_cancel, |state, app| {
        state.catalog.cancel(&app);
    });
    bind!(index_tools, on_search, |state, app| {
        state.catalog.search(&app);
    });
    bind!(index_tools, on_page, |state, app, step| {
        state.catalog.page(&app, step);
    });
    bind!(index_tools, on_reveal, |state, app, id| {
        state.reveal_local(&app, id.as_str());
    });
    bind!(app, on_account, |state, app| {
        state.account_action(&app);
    });
    bind!(app, on_search, |state, app, text| {
        state.load(
            &app,
            Location {
                folder: state.location.folder.clone(),
                query: text.trim().to_owned(),
                filters: library::Filters::read(&app),
            },
            false,
        );
    });
    bind!(app, on_pin, |state, app, id| {
        state.toggle_pin(&app, id.as_str());
    });
    bind!(app, on_pinned_folder, |state, app, id| {
        if let Some(entry) = state
            .library
            .pins
            .iter()
            .find(|entry| entry.id == id.as_str())
            .cloned()
        {
            state.visit_shortcut(&app, entry);
        }
    });
    bind!(app, on_back, |state, app| {
        state.back(&app);
    });
    bind!(app, on_refresh, |state, app| {
        state.unavailable.clear();
        state.load(&app, state.location.clone(), false);
    });
    bind!(app, on_sort_by, |state, app, index| {
        state.sort(&app, index);
    });
    bind!(app, on_choose_sort, |state, app, index| {
        if FIELDS.get(index as usize) != Some(&state.settings.order.by) {
            state.sort(&app, index);
        }
    });
    bind!(app, on_set_list, |state, app, list| {
        state.set_view(&app, list);
    });
    bind!(app, on_save_widths, |state, app| {
        state.settings.left_width = app.get_preferred_left().round() as u32;
        state.settings.right_width = app.get_preferred_right().round() as u32;
        state.save_settings(&app);
    });
    bind!(app, on_select_index, |state, app, index| {
        state.select_index(&app, index);
    });
    bind!(app, on_more, |state, app| {
        state.load(&app, state.location.clone(), true);
    });
    bind!(app, on_navigate, |state, app, id| {
        state.navigate(&app, id.to_string());
    });
    bind!(app, on_select_folder, |state, app, id| {
        if let Some(item) = state
            .folders
            .get(id.as_str())
            .map(|folder| folder.item.clone())
        {
            state.select(&app, Some(item));
        }
    });
    bind!(app, on_expand_folder, |state, app, id| {
        state.branch(&app, id.to_string(), TreeAction::Toggle);
    });
    bind!(app, on_click_folder, |state, app, id| {
        state.branch(&app, id.to_string(), TreeAction::Click(state.request));
    });
    bind!(app, on_select_card, |state, app, id, ctrl, shift| {
        state.select_card(&app, id.as_str(), ctrl, shift);
    });
    bind!(app, on_select_all, |state, app| {
        state.select_all(&app);
    });
    bind!(app, on_context_menu, |state, app, id| {
        if !state.marked.contains(id.as_str()) {
            state.select(&app, state.lookup(id.as_str()));
        }
    });
    bind!(app, on_activate_card, |state, app, id| {
        if let Some(entry) = state.lookup(id.as_str()) {
            state.open_entry(&app, entry);
        }
    });
    bind!(app, on_activate_selection, |state, app| {
        if let Some(entry) = state.selected.clone() {
            state.open_entry(&app, entry);
        }
    });
    let owner = Rc::downgrade(&state);
    bind!(app, on_open_window, |state, app, id| {
        if let Some(entry) = state.lookup(id.as_str())
            && state.account.is_some()
            && let Err(error) = state.open_window(&app, entry, owner.clone())
        {
            state.notice(&app, tr!("Could not open the file window. {}", error));
        }
    });
    bind!(app, on_hide_to_tray, |state, app| {
        state.hide_to_tray(&app);
    });
    bind!(app, on_request_quit, |state, app| {
        state.request_quit(&app);
    });
    let owner = Rc::downgrade(&state);
    let weak = app.as_weak();
    app.window().on_close_requested(move || {
        if let (Some(app), Some(state)) = (weak.upgrade(), owner.upgrade()) {
            state.borrow_mut().request_quit(&app);
        }
        slint::CloseRequestResponse::KeepWindowShown
    });
    bind!(app, on_player_tab, |_state, app, play| {
        app.set_show_detail(true);
        app.set_show_player(play);
        app.set_compact_detail(true);
        if play {
            app.invoke_focus_player();
        }
    });
    Controller::bind_transport(&app, app.global::<Transport>(), 0, Rc::downgrade(&state));
    Controller::bind_rename(&app, Rc::downgrade(&state));
    Controller::bind_transfers(&app, Rc::downgrade(&state));

    let tools = app.global::<Tools>();
    tools.on_batch_summary(|text| {
        let batch = crate::operations::extras::Batch::parse(&text);
        crate::BatchSummary {
            message: batch.summary().into(),
            valid: batch.can_submit(),
            single: batch.links.len() == 1,
        }
    });
    bind!(tools, on_torrents, |state, app| {
        state.import_torrents(&app, None);
    });
    bind!(tools, on_recent_target, |state, app, index| {
        state.recent(&app, index);
    });
    bind!(tools, on_inspect, |state, app, id| {
        state.extra_action(&app, &id);
    });
    bind!(tools, on_task_filter, |state, app, index| {
        state.task_filter(&app, index);
    });
    bind!(tools, on_toggle_record, |state, app, id| {
        state.toggle_record(&app, id.as_str());
    });
    bind!(tools, on_confirm_records, |state, app| {
        state.confirm_records(&app);
    });
    bind!(tools, on_toggle_shared, |state, app, id| {
        state.toggle_shared(&app, id.to_string());
    });
    bind!(app, on_open_notice, |state, app| {
        state.open_notice(&app);
    });
    bind!(tools, on_open, |state, app, page| {
        state.show_tools(&app, page);
    });
    bind!(tools, on_close, |state, app| {
        state.close_tools(&app, false);
    });
    bind!(tools, on_go_back, |state, app| {
        state.close_tools(&app, true);
    });
    bind!(tools, on_submit, |state, app| {
        state.submit_tool(&app);
    });
    bind!(tools, on_choose, |state, app, id| {
        state.choose_record(&app, id.as_str());
    });
    bind!(tools, on_refresh, |state, app, append| {
        state.refresh_tools(&app, append);
    });
    bind!(tools, on_folder_up, |state, app| {
        state.folder_up(&app);
    });
    bind!(tools, on_browse, |state, app, folder| {
        state.browse_local(&app, folder);
    });
    tools.on_quota_help(|| {
        thread::spawn(||{
            let _=gio::AppInfo::launch_default_for_uri("https://mypikpak.com/zh-TW/help-center/transfer_quota/connected_apps_quota/difference_from_monthly_quota",None::<&gio::AppLaunchContext>);
        });
    });
    bind!(tools, on_authorize, |state, app| {
        state.authorize(&app);
    });
    bind!(tools, on_sign_out, |state, app| {
        state.close_tools(&app, false);
        if !state.block_transfer_close(&app) {
            app.invoke_sign_out_dialog();
        }
    });

    state.borrow().render_tree(&app);
    state.borrow().init_updates(&app);
    if launch == Some("--update-failed") {
        state.borrow().notice(
            &app,
            tr!("The update failed. Your previous version has been restored.").into(),
        );
    }
    state.borrow_mut().authenticate(&app, false);
    let refresh = slint::Timer::default();
    let finishing = state.clone();
    let instance = Rc::new(RefCell::new(Some(instance)));
    let receiver = instance.clone();
    let weak = app.as_weak();
    refresh.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(16),
        move || {
            if let Some(app) = weak.upgrade() {
                let mut state = state.borrow_mut();
                if state.pending_magnets.len() < 16
                    && let Some(owner) = receiver.borrow_mut().as_mut()
                    && let Some(argument) = owner.receive()
                {
                    state.activation(&app, argument);
                }
                state.tick(&app);
            }
        },
    );
    app.show()?;
    slint::run_event_loop_until_quit()?;
    drop(refresh);
    let restart = finishing.borrow_mut().updater.restart.take();
    drop(finishing);
    drop(app);
    // The new process must claim this profile instead of forwarding to us.
    drop(instance.borrow_mut().take());
    if let Some(restart) = restart {
        restart.launch()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_paginated_folders_are_not_leaves() {
        let mut node = Folder::new(Entry::root(), None);
        assert!(!node.is_leaf());
        node.loaded = true;
        assert!(node.is_leaf());
        node.cursor = "more".into();
        assert!(!node.is_leaf());
        node.cursor.clear();
        node.children.insert("child".into());
        assert!(!node.is_leaf());
    }

    #[test]
    fn single_click_reuses_the_listing_for_empty_and_files_only_folders() {
        let film = Entry {
            id: "video".into(),
            kind: Kind::Video,
            ..Entry::root()
        };
        for entries in [vec![], vec![film]] {
            let mut calls = 0;
            let page = inspect_folder(|folders_only, cursor| {
                calls += 1;
                assert!(!folders_only && cursor.is_empty());
                Ok(Page {
                    entries: entries.clone(),
                    next: String::new(),
                })
            })
            .unwrap();
            assert_eq!(calls, 1);
            assert_eq!(page.entries, entries);
        }
    }

    #[test]
    fn a_child_on_a_later_page_expands_the_tree_and_keeps_its_own_cursor() {
        let page = inspect_folder(|folders_only, cursor| match (folders_only, cursor) {
            (false, "") => Ok(Page {
                entries: vec![],
                next: "more-files".into(),
            }),
            (true, "") => Ok(Page {
                entries: vec![],
                next: "folders-2".into(),
            }),
            (true, "folders-2") => Ok(Page {
                entries: vec![Entry {
                    id: "sub".into(),
                    ..Entry::root()
                }],
                next: "folders-3".into(),
            }),
            _ => panic!("unexpected page"),
        })
        .unwrap();
        assert_eq!(page.entries[0].id, "sub");
        assert_eq!(page.next, "folders-3");
    }

    #[test]
    fn paginated_leaf_keeps_its_files_cursor_for_the_gallery() {
        let page = inspect_folder(|folders_only, _| {
            Ok(Page {
                entries: vec![],
                next: if folders_only {
                    String::new()
                } else {
                    "files-2".into()
                },
            })
        })
        .unwrap();
        assert_eq!(page.next, "files-2");
        let cycle = inspect_folder(|_, _| {
            Ok(Page {
                entries: vec![],
                next: "repeat".into(),
            })
        });
        assert!(cycle.is_err());
    }

    #[test]
    fn old_preferences_keep_the_default_and_mute_preserves_the_last_level() {
        let mut settings: BrowseSettings = serde_json::from_str(r#"{"list":true}"#).unwrap();
        assert_eq!(settings.language, Language::English);
        assert_eq!(settings.volume.level, 0.8);
        settings.volume.set(0.42);
        settings.volume.set(0.0);
        let saved = serde_json::to_vec(&settings).unwrap();
        let restored: BrowseSettings = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.volume.level, 0.0);
        assert_eq!(restored.volume.unmuted, 0.42);
        assert!(restored.list);
    }

    #[test]
    fn language_choice_survives_a_restart_without_resetting_other_settings() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("view.json");
        for (index, code) in ["en", "zh-Hant", "zh-Hans"].into_iter().enumerate() {
            let language = Language::from_index(index as i32);
            let settings = BrowseSettings {
                language,
                list: true,
                left_width: 286,
                ..Default::default()
            };
            settings.save(&path).unwrap();
            let restored = BrowseSettings::read(&path);
            assert_eq!(restored.language, language);
            assert_eq!(serde_json::to_value(restored.language).unwrap(), code);
            assert!(restored.list);
            assert_eq!(restored.left_width, 286);
        }
        let unknown: BrowseSettings =
            serde_json::from_str(r#"{"language":"fr","list":true}"#).unwrap();
        assert_eq!(unknown.language, Language::English);
        assert!(unknown.list);
    }

    #[test]
    fn sidebar_widths_round_trip_without_changing_existing_view_settings() {
        let mut settings: BrowseSettings =
            serde_json::from_str(r#"{"list":true,"order":{"by":"Modified","descending":true}}"#)
                .unwrap();
        assert_eq!((settings.left_width, settings.right_width), (0, 0));
        settings.left_width = 302;
        settings.right_width = 510;
        let saved = serde_json::to_vec(&settings).unwrap();
        let restored: BrowseSettings = serde_json::from_slice(&saved).unwrap();
        assert_eq!((restored.left_width, restored.right_width), (302, 510));
        assert!(restored.list && restored.order.descending);
        assert_eq!(restored.order.by, SortBy::Modified);
    }

    #[test]
    fn page_two_merges_into_the_directory_and_play_queue_in_the_active_order() {
        let mut browser = Controller::new(PathBuf::new(), PathBuf::new()).unwrap();
        browser.inline.queue_location = Some(browser.location.clone());
        let entry = |name: &str, kind| Entry {
            id: name.into(),
            name: name.into(),
            kind,
            ..Entry::root()
        };
        let season = entry("Season 10", Kind::Folder);
        let movie = entry("Episode 10", Kind::Video);
        browser.show_entries(
            Page {
                entries: vec![season, movie.clone()],
                next: "2".into(),
            },
            false,
        );
        browser.show_entries(
            Page {
                entries: vec![
                    movie,
                    entry("Season 2", Kind::Folder),
                    entry("Episode 2", Kind::Video),
                ],
                next: String::new(),
            },
            true,
        );
        let names = |items: &[Entry]| {
            items
                .iter()
                .map(|entry| entry.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&browser.gallery.entries),
            ["Season 2", "Season 10", "Episode 2", "Episode 10"]
        );
        assert_eq!(names(&browser.inline.queue), ["Episode 2", "Episode 10"]);
        assert!(browser.gallery.next.is_empty());
        browser.settings.order.descending = true;
        browser.apply_order();
        assert_eq!(
            names(&browser.gallery.entries),
            ["Season 10", "Season 2", "Episode 10", "Episode 2"]
        );
        assert_eq!(names(&browser.inline.queue), ["Episode 10", "Episode 2"]);
    }
}
