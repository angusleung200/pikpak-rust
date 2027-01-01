use super::*;

#[derive(Clone)]
struct Saved {
    account: String,
    entries: Vec<Entry>,
    source: (Location, Page),
    cut: bool,
}

pub(super) struct Clipboard {
    saved: Option<Saved>,
    token: String,
}

impl Default for Clipboard {
    fn default() -> Self {
        Self {
            saved: None,
            token: format!(
                "pikpak-internal-{}-{}:",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
        }
    }
}

impl Clipboard {
    pub(super) fn token(&self) -> &str {
        &self.token
    }

    pub(super) fn clear_cut(&mut self, moved: &[Entry]) {
        if self.saved.as_ref().is_some_and(|saved| {
            saved.cut
                && saved
                    .entries
                    .iter()
                    .any(|e| moved.iter().any(|m| m.id == e.id))
        }) {
            self.saved = None;
        }
    }
}

// Reject incomplete ancestry when a folder is being transferred. The ordinary
// destination picker can resolve paths that have not been browsed yet.
fn destination_path(
    entries: &[Entry],
    destination: &str,
    folders: &HashMap<String, Folder>,
) -> Option<Vec<Entry>> {
    let mut path = Vec::new();
    let mut seen = HashSet::new();
    let mut id = destination;
    loop {
        if !seen.insert(id) || entries.iter().any(|entry| entry.id == id) {
            return None;
        }
        let Some(folder) = folders.get(id) else {
            return (!entries.iter().any(|e| e.kind == Kind::Folder)).then_some(path);
        };
        path.push(folder.item.clone());
        if id.is_empty() {
            path.reverse();
            return Some(path);
        }
        match folder.parent.as_deref() {
            Some(parent) => id = parent,
            None if entries.iter().any(|e| e.kind == Kind::Folder) => return None,
            None => {
                path.reverse();
                return Some(path);
            }
        }
    }
}

impl Controller {
    fn transfer_enabled(&self, app: &Workspace) -> bool {
        self.account.is_some()
            && !self.busy
            && !app.get_modal_open()
            && !app.global::<Tools>().get_working()
    }

    fn saved_selection(&self, cut: bool) -> Option<Saved> {
        let entries = self.management_selection();
        (!entries.is_empty()).then(|| Saved {
            account: self.account.clone().unwrap_or_default(),
            entries,
            source: (self.location.clone(), self.gallery.clone()),
            cut,
        })
    }

    pub(super) fn copy_selection(&mut self, app: &Workspace, cut: bool) {
        if !self.transfer_enabled(app) {
            return;
        }
        if let Some(saved) = self.saved_selection(cut) {
            self.notice(
                app,
                tr!(
                    "{} item(s) ready to {}. Open a folder and press Ctrl+V to review.",
                    saved.entries.len(),
                    if cut { tr!("move") } else { tr!("copy") }
                ),
            );
            self.clipboard.saved = Some(saved);
        }
    }

    pub(super) fn paste_selection(&mut self, app: &Workspace) {
        if !self.transfer_enabled(app) {
            return;
        }
        let Some(saved) = self.clipboard.saved.clone() else {
            return;
        };
        if !self.location.query.is_empty() || self.location.filters.active() {
            self.notice(app, tr!("Open a destination folder before pasting.").into());
            return;
        }
        self.review_saved(app, saved, &self.location.folder.clone());
    }

    fn dragged_selection(&self, data: &slint::DataTransfer) -> Option<Saved> {
        let text = data.plain_text().ok()?;
        let id = text.strip_prefix(&self.clipboard.token)?;
        let entry = self.gallery.entries.iter().find(|entry| entry.id == id)?;
        let mut saved = self.saved_selection(true).unwrap_or_else(|| Saved {
            account: self.account.clone().unwrap_or_default(),
            entries: vec![entry.clone()],
            source: (self.location.clone(), self.gallery.clone()),
            cut: true,
        });
        if !saved.entries.iter().any(|entry| entry.id == id) {
            saved.entries = vec![entry.clone()];
        }
        Some(saved)
    }

    fn transfer_path(&self, entries: &[Entry], folder: &str) -> Option<Vec<Entry>> {
        if self.location.query.is_empty()
            && !self.location.filters.active()
            && let Some(target) = self
                .gallery
                .entries
                .iter()
                .find(|e| e.id == folder && e.kind == Kind::Folder)
        {
            if entries.iter().any(|entry| entry.id == folder) {
                return None;
            }
            let mut path = destination_path(entries, &self.location.folder, &self.folders)?;
            path.push(target.clone());
            return Some(path);
        }
        destination_path(entries, folder, &self.folders)
    }

    fn can_transfer_to(&self, saved: &Saved, folder: &str) -> bool {
        self.account.as_deref() == Some(saved.account.as_str())
            && self.lookup(folder).is_some_and(|e| e.kind == Kind::Folder)
            && self.transfer_path(&saved.entries, folder).is_some()
    }

    fn review_saved(&mut self, app: &Workspace, saved: Saved, folder: &str) {
        if !self.can_transfer_to(&saved, folder) {
            self.notice(
                app,
                tr!("Choose a folder outside the selection. Browse its path first when moving folders.")
                    .into(),
            );
            return;
        }
        if saved.cut && saved.source.0.query.is_empty() && saved.source.0.folder == folder {
            self.notice(app, tr!("These items are already in this folder.").into());
            return;
        }
        let Some(target) = self.lookup(folder) else {
            return;
        };
        let Some(path) = self.transfer_path(&saved.entries, folder) else {
            return;
        };
        self.review_transfer(app, saved.entries, saved.source, target, path, !saved.cut);
    }

    pub(super) fn drop_selection(
        &mut self,
        app: &Workspace,
        data: &slint::DataTransfer,
        folder: &str,
        copy: bool,
    ) {
        if !self.transfer_enabled(app) {
            return;
        }
        if let Some(mut saved) = self.dragged_selection(data) {
            saved.cut = !copy;
            self.review_saved(app, saved, folder);
        }
    }

    pub(super) fn drop_on_tab(
        &mut self,
        app: &Workspace,
        data: &slint::DataTransfer,
        index: i32,
        copy: bool,
    ) {
        if index < 0 || !self.transfer_enabled(app) {
            return;
        }
        let Some(mut saved) = self.dragged_selection(data) else {
            return;
        };
        saved.cut = !copy;
        self.switch_tab(app, index as usize);
        if !self.location.query.is_empty() || self.location.filters.active() {
            self.notice(app, tr!("Choose a folder tab as the destination.").into());
            return;
        }
        self.review_saved(app, saved, &self.location.folder.clone());
    }
}

pub(super) fn bind(app: &Workspace, state: &Rc<RefCell<Controller>>) {
    app.set_drag_token(state.borrow().clipboard.token.as_str().into());
    app.on_file_transfer(Into::into);
    let weak = Rc::downgrade(state);
    let window = app.as_weak();
    app.on_can_drop_files(move |data, folder| {
        let (Some(state), Some(app)) = (weak.upgrade(), window.upgrade()) else {
            return false;
        };
        let Ok(state) = state.try_borrow() else {
            return false;
        };
        state.transfer_enabled(&app)
            && state
                .dragged_selection(&data)
                .is_some_and(|saved| folder == "@tab" || state.can_transfer_to(&saved, &folder))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, kind: Kind) -> Entry {
        Entry {
            id: id.into(),
            name: id.into(),
            kind,
            ..Entry::root()
        }
    }

    fn tree() -> HashMap<String, Folder> {
        [
            ("", None),
            ("source", Some("")),
            ("child", Some("source")),
            ("target", Some("")),
            ("unknown", None),
        ]
        .into_iter()
        .map(|(id, parent)| {
            (
                id.into(),
                Folder::new(entry(id, Kind::Folder), parent.map(str::to_owned)),
            )
        })
        .collect()
    }

    #[test]
    fn rejects_self_descendants_and_unknown_folder_ancestry() {
        let entries = [entry("source", Kind::Folder)];
        assert!(destination_path(&entries, "source", &tree()).is_none());
        assert!(destination_path(&entries, "child", &tree()).is_none());
        assert!(destination_path(&entries, "unknown", &tree()).is_none());
        let path = destination_path(&entries, "target", &tree()).unwrap();
        assert_eq!(
            path.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            ["", "target"]
        );
    }

    #[test]
    fn files_can_use_a_known_folder_without_its_ancestry() {
        assert!(destination_path(&[entry("file", Kind::File)], "unknown", &tree()).is_some());
    }

    #[test]
    fn successful_move_clears_only_a_matching_cut() {
        let mut clipboard = Clipboard {
            saved: Some(Saved {
                account: "synthetic".into(),
                entries: vec![entry("file", Kind::File)],
                source: (
                    Location::default(),
                    Page {
                        entries: vec![],
                        next: String::new(),
                    },
                ),
                cut: true,
            }),
            ..Default::default()
        };
        clipboard.clear_cut(&[entry("other", Kind::File)]);
        assert!(clipboard.saved.is_some());
        clipboard.clear_cut(&[entry("file", Kind::File)]);
        assert!(clipboard.saved.is_none());
    }
}
