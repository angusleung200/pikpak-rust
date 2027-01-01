// Each inactive tab owns its navigation state. The active tab uses the
// controller's normal page, so the gallery and player keep a single owner.
use super::*;

struct Parked {
    title: String,
    visit: Visit,
    history: VecDeque<Visit>,
    marked: HashSet<String>,
    cursors: HashSet<String>,
    draft: String,
}

pub(super) struct Tabs {
    slots: Vec<Option<Parked>>,
    current: usize,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            slots: vec![None],
            current: 0,
        }
    }
}

pub(super) struct Restore {
    selection: Option<Entry>,
    marked: HashSet<String>,
    anchor: Option<ScrollAnchor>,
}

#[derive(Default)]
pub(super) struct Change {
    pub(super) entries: HashSet<String>,
    folders: HashSet<String>,
    pub(super) departed: HashSet<String>,
    uncertain: HashSet<String>,
    scopes: HashSet<String>,
    unknown_source: bool,
    unknown_scope: bool,
}

fn ancestors<'a>(
    id: &'a str,
    folders: &'a HashMap<String, Folder>,
) -> impl Iterator<Item = &'a str> {
    std::iter::successors(Some(id), |id| folders.get(*id)?.parent.as_deref()).take(41)
}

impl Change {
    pub(super) fn new(
        page: Tool,
        entries: &[Entry],
        target: Option<&Entry>,
        location: &Location,
        gallery: &Page,
        folders: &HashMap<String, Folder>,
    ) -> Self {
        let mut change = Self::default();
        if matches!(
            page,
            Tool::Remove | Tool::MoveItems | Tool::Rename | Tool::Star
        ) {
            change.record_source(entries, location, gallery);
        } else if page == Tool::Restore {
            change.unknown_source = true;
        }
        if matches!(
            page,
            Tool::NewFolder | Tool::MoveItems | Tool::CopyItems | Tool::Upload | Tool::SaveShare
        ) {
            change
                .folders
                .insert(target.map(|e| e.id.clone()).unwrap_or_default());
        }
        change.record_search_scopes(folders);
        if matches!(page, Tool::Remove | Tool::MoveItems) {
            change.departed.clone_from(&change.entries);
            if entries.iter().any(|e| e.kind == Kind::Folder) {
                change.record_descendants(folders);
            }
        }
        change
    }

    fn record_source(&mut self, entries: &[Entry], location: &Location, gallery: &Page) {
        self.entries.extend(entries.iter().map(|e| e.id.clone()));
        let in_gallery = gallery
            .entries
            .iter()
            .filter(|e| self.entries.contains(&e.id))
            .count();
        if location.query.is_empty() && in_gallery == self.entries.len() {
            self.folders.insert(location.folder.clone());
        } else {
            self.unknown_source = true;
        }
    }

    fn record_search_scopes(&mut self, folders: &HashMap<String, Folder>) {
        for folder in &self.folders {
            let mut rooted = false;
            for parent in ancestors(folder, folders) {
                self.scopes.insert(parent.to_owned());
                rooted |= parent.is_empty();
            }
            self.unknown_scope |= !rooted;
        }
    }

    fn record_descendants(&mut self, folders: &HashMap<String, Folder>) {
        for id in folders.keys() {
            let mut rooted = false;
            for parent in ancestors(id, folders) {
                if self.entries.contains(parent) {
                    self.departed.insert(id.clone());
                    break;
                }
                rooted |= parent.is_empty();
            }
            if !rooted && !self.departed.contains(id) {
                self.uncertain.insert(id.clone());
            }
        }
    }

    fn affects(&self, location: &Location, page: Option<&Page>, selection: Option<&Entry>) -> bool {
        self.unknown_source
            || self.folders.contains(&location.folder)
            || self.departed.contains(&location.folder)
            || self.uncertain.contains(&location.folder)
            || selection.is_some_and(|entry| {
                self.entries.contains(&entry.id) || self.departed.contains(&entry.id)
            })
            || (!location.query.is_empty()
                && (!location.filters.local
                    || self.unknown_scope
                    || location.folder.is_empty()
                    || self.scopes.contains(&location.folder)))
            || page.is_some_and(|p| {
                p.entries
                    .iter()
                    .any(|item| self.entries.contains(&item.id) || self.folders.contains(&item.id))
            })
    }

    fn invalidate_history(&self, history: &mut VecDeque<Visit>, current: &Location) {
        history.retain_mut(|visit| {
            if self.departed.contains(&visit.location.folder) {
                return false;
            }
            visit.invalidate(self);
            true
        });
        while history.back().is_some_and(|v| v.location == *current) {
            history.pop_back();
        }
    }
}

impl Visit {
    fn invalidate(&mut self, change: &Change) -> bool {
        if change.departed.contains(&self.location.folder) {
            self.location = Location::default();
            self.gallery = None;
            self.selection = None;
            self.anchor = None;
            return true;
        }
        let affected = change.affects(
            &self.location,
            self.gallery.as_ref(),
            self.selection.as_ref(),
        );
        if affected {
            self.gallery = None;
        }
        affected
    }
}

impl Tabs {
    pub(super) fn invalidate(&mut self, change: &Change) {
        for tab in self.slots.iter_mut().flatten() {
            let old = tab.visit.location.folder.clone();
            tab.visit.invalidate(change);
            if old != tab.visit.location.folder {
                tab.title = "My Drive".into();
                tab.marked.clear();
                tab.draft.clear();
            }
            change.invalidate_history(&mut tab.history, &tab.visit.location);
        }
    }
}

impl Controller {
    pub(super) fn snapshot(&self, app: &Workspace) -> Visit {
        Visit {
            location: self.location.clone(),
            gallery: self.pending_restore.is_none().then(|| self.gallery.clone()),
            selection: self
                .pending_restore
                .as_ref()
                .map_or_else(|| self.selected.clone(), |r| r.selection.clone()),
            anchor: self
                .pending_restore
                .as_ref()
                .map_or_else(|| self.anchor(app), |r| r.anchor.clone()),
        }
    }

    pub(super) fn restore_visit(&mut self, app: &Workspace, visit: Visit, marked: HashSet<String>) {
        let stale = visit.gallery.is_none();
        self.location = visit.location;
        self.show_entries(
            visit.gallery.unwrap_or(Page {
                entries: vec![],
                next: String::new(),
            }),
            false,
        );
        self.marked.clear();
        self.pending_restore = None;
        self.render_location(app);
        if stale {
            self.pending_restore = Some(Restore {
                selection: visit.selection,
                marked,
                anchor: visit.anchor,
            });
            self.load(app, self.location.clone(), false);
        } else {
            self.selected = visit.selection;
            self.marked = marked;
            self.render_gallery(app);
            self.restore_anchor(app, visit.anchor);
            if !self.gallery.next.is_empty() {
                self.load(app, self.location.clone(), true);
            }
        }
    }

    pub(super) fn restore_selection(&mut self, app: &Workspace, restore: Restore) {
        let current = &self.gallery.entries;
        self.marked = current
            .iter()
            .filter(|e| restore.marked.contains(&e.id))
            .map(|e| e.id.clone())
            .collect();
        self.selected = restore
            .selection
            .as_ref()
            .and_then(|saved| current.iter().find(|e| e.id == saved.id))
            .or_else(|| current.iter().find(|e| self.marked.contains(&e.id)))
            .cloned();
        let found_anchor = restore
            .anchor
            .as_ref()
            .is_none_or(|anchor| current.iter().any(|e| e.id == anchor.id));
        self.render_gallery(app);
        if found_anchor && restore.anchor.is_some() {
            self.restore_anchor(app, restore.anchor.clone());
        }
        let found_primary = restore
            .selection
            .as_ref()
            .is_none_or(|e| self.selected.as_ref().is_some_and(|item| item.id == e.id));
        if !self.gallery.next.is_empty()
            && (!found_primary || !found_anchor || self.marked.len() < restore.marked.len())
        {
            self.pending_restore = Some(restore);
        }
    }

    pub(super) fn invalidate_visits(&mut self, app: &Workspace, change: &Change) {
        self.tabs.invalidate(change);
        let departed = change.departed.contains(&self.location.folder);
        let location = if departed {
            Location::default()
        } else {
            self.location.clone()
        };
        change.invalidate_history(&mut self.history, &location);
        if !change.affects(&self.location, Some(&self.gallery), self.selected.as_ref()) {
            self.render_tree(app);
            self.render_tabs(app);
            self.update_nav(app);
            return;
        }
        let draft = app.get_search_text();
        let mut visit = Visit {
            location,
            gallery: None,
            selection: None,
            anchor: None,
        };
        let mut marked = HashSet::new();
        if !departed {
            if let Some(pending) = self.pending_restore.take() {
                visit.selection = pending.selection;
                visit.anchor = pending.anchor;
                marked = pending.marked;
            } else {
                visit.anchor = self.anchor(app);
                visit.selection = self.selected.take();
                marked = std::mem::take(&mut self.marked);
            }
        }
        self.fetching_more = false;
        self.cursors.clear();
        self.restore_visit(app, visit, marked);
        if !departed {
            app.set_search_text(draft);
        }
    }

    pub(super) fn restore_pinned_tabs(&mut self, app: &Workspace) {
        self.tabs = Tabs::default();
        let mut seen = HashSet::new();
        for folder in &self.library.tab_pins {
            if folder.kind != Kind::Folder
                || folder.id.is_empty()
                || !seen.insert(folder.id.clone())
            {
                continue;
            }
            self.folders
                .entry(folder.id.clone())
                .or_insert_with(|| Folder::new(folder.clone(), None));
            self.tabs.slots.push(Some(Parked {
                title: folder.name.clone(),
                visit: Visit {
                    location: Location {
                        folder: folder.id.clone(),
                        ..Default::default()
                    },
                    gallery: None,
                    selection: None,
                    anchor: None,
                },
                history: VecDeque::new(),
                marked: HashSet::new(),
                cursors: HashSet::new(),
                draft: String::new(),
            }));
        }
        self.render_tabs(app);
    }

    pub(super) fn pin_tab(&mut self, app: &Workspace) {
        if !self.tabs_enabled(app)
            || self.location.folder.is_empty()
            || !self.location.query.is_empty()
            || self.location.filters.active()
        {
            return;
        }
        let id = &self.location.folder;
        if let Some(pos) = self.library.tab_pins.iter().position(|e| &e.id == id) {
            self.library.tab_pins.remove(pos);
            self.notice(app, tr!("Removed from startup tabs.").into());
        } else if let Some(folder) = self.folders.get(id) {
            self.library.tab_pins.push(folder.item.clone());
            self.notice(
                app,
                tr!("This folder will open in a tab at startup.").into(),
            );
        } else {
            return;
        }
        self.library.changed();
        self.save_library(app, true);
        self.render_tabs(app);
    }

    pub(super) fn render_tabs(&self, app: &Workspace) {
        app.set_tab_pinned(
            self.library
                .tab_pins
                .iter()
                .any(|e| e.id == self.location.folder),
        );
        app.set_can_pin_tab(
            !self.location.folder.is_empty()
                && self.location.query.is_empty()
                && !self.location.filters.active(),
        );
        let title = app.get_title_text();
        app.set_tab_titles(model(
            self.tabs
                .slots
                .iter()
                .map(|slot| {
                    slot.as_ref().map_or_else(
                        || title.clone(),
                        |v| {
                            let location = &v.visit.location;
                            if !location.query.is_empty() {
                                tr!("Results for “{}”", location.query).into()
                            } else if location.folder.is_empty() {
                                tr!("My Drive").into()
                            } else {
                                v.title.as_str().into()
                            }
                        },
                    )
                })
                .collect(),
        ));
        app.set_tab_index(self.tabs.current as i32);
    }

    fn park_current(&mut self, app: &Workspace) {
        self.request += 1;
        self.fetching_more = false;
        self.reveal = None;
        let anchor = self.anchor(app);
        let pending = self.pending_restore.take();
        let gallery = std::mem::replace(
            &mut self.gallery,
            Page {
                entries: vec![],
                next: String::new(),
            },
        );
        let mut visit = Visit {
            location: std::mem::take(&mut self.location),
            gallery: Some(gallery),
            selection: self.selected.take(),
            anchor,
        };
        let marked = if let Some(restore) = pending {
            visit.gallery = None;
            visit.selection = restore.selection;
            visit.anchor = restore.anchor;
            self.marked.clear();
            restore.marked
        } else {
            std::mem::take(&mut self.marked)
        };
        self.tabs.slots[self.tabs.current] = Some(Parked {
            title: app.get_title_text().to_string(),
            visit,
            history: std::mem::take(&mut self.history),
            marked,
            cursors: std::mem::take(&mut self.cursors),
            draft: app.get_search_text().to_string(),
        });
    }

    fn tabs_enabled(&self, app: &Workspace) -> bool {
        self.account.is_some()
            && !self.busy
            && !app.get_modal_open()
            && !app.global::<Tools>().get_working()
    }

    pub(super) fn new_tab(&mut self, app: &Workspace, id: &str) {
        if !self.tabs_enabled(app) {
            return;
        }
        let folder = if id.is_empty() {
            String::new()
        } else {
            let Some(item) = self.lookup(id).filter(|e| e.kind == Kind::Folder) else {
                return;
            };
            let parent = self
                .location
                .query
                .is_empty()
                .then(|| self.location.folder.clone());
            self.folders
                .entry(id.to_owned())
                .or_insert_with(|| Folder::new(item, parent));
            id.to_owned()
        };
        self.park_current(app);
        self.tabs.current = self.tabs.slots.len();
        self.tabs.slots.push(None);
        self.location.folder = folder;
        self.render_location(app);
        self.load(app, self.location.clone(), false);
        app.invoke_focus_library();
    }

    fn restore_tab(&mut self, app: &Workspace, index: usize) {
        let Some(tab) = self.tabs.slots[index].take() else {
            return;
        };
        self.tabs.current = index;
        self.history = tab.history;
        self.cursors = tab.cursors;
        self.restore_visit(app, tab.visit, tab.marked);
        app.set_search_text(tab.draft.into());
        app.invoke_focus_library();
    }

    pub(super) fn switch_tab(&mut self, app: &Workspace, index: usize) {
        if !self.tabs_enabled(app) || index >= self.tabs.slots.len() || self.tabs.current == index {
            return;
        }
        self.park_current(app);
        self.restore_tab(app, index);
    }

    pub(super) fn close_tab(&mut self, app: &Workspace, index: usize) {
        if !self.tabs_enabled(app) || self.tabs.slots.len() == 1 || index >= self.tabs.slots.len() {
            return;
        }
        if index == self.tabs.current {
            self.park_current(app);
            self.tabs.slots.remove(index);
            self.restore_tab(app, index.min(self.tabs.slots.len() - 1));
        } else {
            self.tabs.slots.remove(index);
            if index < self.tabs.current {
                self.tabs.current -= 1;
            }
            self.render_tabs(app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: Kind) -> Entry {
        Entry {
            id: id.into(),
            name: id.into(),
            kind,
            ..Entry::root()
        }
    }

    fn page(entries: Vec<Entry>) -> Page {
        Page {
            entries,
            next: String::new(),
        }
    }

    fn visit(folder: &str, entries: Vec<Entry>) -> Visit {
        Visit {
            location: Location {
                folder: folder.into(),
                ..Default::default()
            },
            selection: entries.first().cloned(),
            anchor: entries.first().map(|entry| ScrollAnchor {
                id: entry.id.clone(),
                offset: 12.0,
            }),
            gallery: Some(page(entries)),
        }
    }

    fn folders() -> HashMap<String, Folder> {
        [
            ("", None),
            ("films", Some("")),
            ("series", Some("films")),
            ("projects", Some("")),
        ]
        .into_iter()
        .map(|(id, parent)| {
            (
                id.into(),
                Folder::new(item(id, Kind::Folder), parent.map(str::to_owned)),
            )
        })
        .collect()
    }

    fn parked(visit: Visit, history: Vec<Visit>) -> Parked {
        let marked = visit.selection.iter().map(|e| e.id.clone()).collect();
        Parked {
            title: visit.location.folder.clone(),
            visit,
            history: history.into(),
            marked,
            cursors: HashSet::new(),
            draft: "unfinished search".into(),
        }
    }

    #[test]
    fn creating_elsewhere_preserves_tab_selection_scroll_and_back_route() {
        let film = item("day-3", Kind::Video);
        let mut tabs = Tabs {
            current: 0,
            slots: vec![
                None,
                Some(parked(
                    visit("films", vec![film.clone()]),
                    vec![visit(
                        "",
                        vec![item("films", Kind::Folder), item("projects", Kind::Folder)],
                    )],
                )),
            ],
        };
        let change = Change::new(
            Tool::NewFolder,
            &[],
            Some(&item("projects", Kind::Folder)),
            &Location {
                folder: "projects".into(),
                ..Default::default()
            },
            &page(vec![]),
            &folders(),
        );
        tabs.invalidate(&change);
        let tab = tabs.slots[1].as_ref().unwrap();
        assert_eq!(tab.visit.gallery.as_ref().unwrap().entries, vec![film]);
        assert_eq!(tab.visit.selection.as_ref().unwrap().id, "day-3");
        assert!(tab.marked.contains("day-3"));
        assert_eq!(tab.visit.anchor.as_ref().unwrap().offset, 12.0);
        assert_eq!(tab.draft, "unfinished search");
        assert_eq!(tab.history.len(), 1);
        assert_eq!(tab.history[0].location.folder, "");
        assert!(tab.history[0].gallery.is_none());
    }

    #[test]
    fn deleting_a_folder_replaces_its_tab_and_descendant_history_with_safe_routes() {
        let film = item("day-3", Kind::Video);
        let mut tabs = Tabs {
            current: 0,
            slots: vec![
                None,
                Some(parked(
                    visit("films", vec![film.clone()]),
                    vec![visit("series", vec![film]), visit("projects", vec![])],
                )),
            ],
        };
        let removed = item("films", Kind::Folder);
        let change = Change::new(
            Tool::Remove,
            std::slice::from_ref(&removed),
            Some(&Entry::root()),
            &Location::default(),
            &page(vec![removed.clone()]),
            &folders(),
        );
        tabs.invalidate(&change);
        let tab = tabs.slots[1].as_ref().unwrap();
        assert_eq!(tab.title, "My Drive");
        assert_eq!(tab.visit.location.folder, "");
        assert!(tab.visit.gallery.is_none());
        assert!(tab.visit.selection.is_none());
        assert!(tab.visit.anchor.is_none());
        assert!(tab.marked.is_empty());
        assert_eq!(tab.history.len(), 1);
        assert_eq!(tab.history[0].location.folder, "projects");
        assert!(tab.history[0].gallery.is_some());
        assert!(tab.draft.is_empty());
    }

    #[test]
    fn moving_a_folder_invalidates_both_parents_and_safely_replaces_descendants() {
        let moved = item("films", Kind::Folder);
        let change = Change::new(
            Tool::MoveItems,
            std::slice::from_ref(&moved),
            Some(&item("projects", Kind::Folder)),
            &Location::default(),
            &page(vec![moved.clone()]),
            &folders(),
        );
        let mut source = visit("", vec![moved]);
        let mut target = visit("projects", vec![]);
        let mut descendant = visit("series", vec![item("day-3", Kind::Video)]);
        assert!(source.invalidate(&change));
        assert!(target.invalidate(&change));
        assert!(descendant.invalidate(&change));
        assert!(source.gallery.is_none());
        assert!(target.gallery.is_none());
        assert_eq!(descendant.location.folder, "");
        assert!(descendant.selection.is_none());
    }

    #[test]
    fn new_matches_invalidate_global_and_related_scoped_queries_only() {
        let change = Change::new(
            Tool::NewFolder,
            &[],
            Some(&item("projects", Kind::Folder)),
            &Location::default(),
            &page(vec![]),
            &folders(),
        );
        let mut global = visit("films", vec![]);
        global.location.query = "new folder".into();
        let mut unrelated = visit("films", vec![]);
        unrelated.location.query = "new folder".into();
        unrelated.location.filters.local = true;
        let mut related = visit("projects", vec![]);
        related.location.query = "new folder".into();
        related.location.filters.local = true;
        assert!(global.invalidate(&change));
        assert!(global.gallery.is_none());
        assert!(!unrelated.invalidate(&change));
        assert!(unrelated.gallery.is_some());
        assert!(related.invalidate(&change));
        assert!(related.gallery.is_none());
    }

    #[test]
    fn removing_a_folder_invalidates_pinned_routes_with_unknown_ancestry() {
        let mut tree = folders();
        tree.insert(
            "pinned".into(),
            Folder::new(item("pinned", Kind::Folder), None),
        );
        let removed = item("films", Kind::Folder);
        let change = Change::new(
            Tool::Remove,
            std::slice::from_ref(&removed),
            Some(&Entry::root()),
            &Location::default(),
            &page(vec![removed.clone()]),
            &tree,
        );
        let mut pinned = visit("pinned", vec![item("old-film", Kind::Video)]);
        assert!(pinned.invalidate(&change));
        assert_eq!(pinned.location.folder, "pinned");
        assert!(pinned.gallery.is_none());
    }

    #[test]
    fn writes_with_an_unknown_source_keep_back_routes_but_invalidate_their_listings() {
        let search = Location {
            query: "film".into(),
            ..Default::default()
        };
        let entry = item("unknown-parent", Kind::Video);
        let change = Change::new(
            Tool::Rename,
            std::slice::from_ref(&entry),
            None,
            &search,
            &page(vec![entry.clone()]),
            &folders(),
        );
        let mut history = VecDeque::from([visit("films", vec![]), visit("projects", vec![])]);
        for visit in &mut history {
            visit.invalidate(&change);
        }
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].location.folder, "films");
        assert_eq!(history[1].location.folder, "projects");
        assert!(history.iter().all(|v| v.gallery.is_none()));
    }
}
