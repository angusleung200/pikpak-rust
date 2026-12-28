pub(super) mod extras;
use super::{Controller, Event, Location, model};
use crate::cloud::{Entry, Kind, Page};
use crate::operations::{Action, PermissionRequired, Records, Section};
use crate::{Tool, ToolRow, Tools, Workspace};
use anyhow::{Result, bail, ensure};
use slint::{ComponentHandle, SharedString};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Manager {
    previous: Vec<Tool>,
    entries: Vec<Entry>,
    target: Option<Entry>,
    picking: Vec<Entry>,
    folders: Vec<Entry>,
    rows: Vec<ToolRow>,
    record: Option<ToolRow>,
    cursor: String,
    sequence: u64,
    next_poll: Option<Instant>,
    task_pages: usize,
    has_running_tasks: bool,
    transfer: Option<Tool>,
    extra: extras::Drive,
}

pub(super) enum Update {
    Extra(extras::Reply),
    Summary(u64, Result<String>),
    Records(u64, bool, Result<Records>),
    Folders(u64, bool, Result<Page>),
    Chosen(u64, Option<PathBuf>),
    Done(Tool, Result<String>),
    Authorized(Result<Option<String>>),
}

impl Tool {
    fn section(self) -> Option<Section> {
        match self {
            Self::Tasks => Some(Section::Tasks),
            Self::Trash => Some(Section::Trash),
            Self::Shares => Some(Section::Shares),
            _ => None,
        }
    }

    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::TaskDetail => ("Download details", ""),
            Self::Watched => ("Continue watching", ""),
            Self::SharedFiles => ("Choose shared files", "Save selected"),
            Self::Restored => ("Saved share history", ""),
            Self::Closed => ("", ""),
            Self::Files => ("File actions", ""),
            Self::Cloud => ("Cloud download", "Add download"),
            Self::NewFolder => ("New folder", "Create folder"),
            Self::Rename => ("Rename", "Rename"),
            Self::MoveItems => ("Move to folder", "Move here"),
            Self::CopyItems => ("Copy to folder", "Copy here"),
            Self::Star => ("Change star", "Confirm"),
            Self::Remove => ("Move to recycle bin?", "Move to recycle bin"),
            Self::Upload => ("Upload to PikPak", "Upload"),
            Self::Download => ("Download to computer", "Download"),
            Self::Share => ("Create share link", "Create link"),
            Self::SaveShare => ("Save a shared link", "Save all"),
            Self::CancelTask => ("Remove cloud download?", "Remove task"),
            Self::Revoke => ("Revoke share link?", "Revoke link"),
            Self::Restore => ("Restore from recycle bin?", "Restore"),
            Self::Account => ("Account", ""),
            Self::Tasks => ("Cloud downloads", ""),
            Self::Shares => ("My shares", ""),
            Self::Trash => ("Recycle bin", ""),
            Self::Result => ("Done", ""),
            Self::Destination => ("Choose a folder", "Use this folder"),
        }
    }
}

fn error_message(ui: &Tools, error: anyhow::Error) {
    ui.set_needs_access(error.is::<PermissionRequired>());
    ui.set_error(error.to_string().into());
}

fn subject(items: &[Entry]) -> String {
    match items {
        [] => String::new(),
        [item] => item.name.clone(),
        [first, second] => format!("{} and {}", first.name, second.name),
        [first, ..] => format!("{} items, including {}", items.len(), first.name),
    }
}

fn transfer_path(value: &str) -> Result<PathBuf> {
    let path = PathBuf::from(value);
    ensure!(
        path.is_absolute(),
        "Choose a local file or folder, or enter its full path."
    );
    Ok(path)
}

impl Manager {
    fn change_page(&mut self, ui: &Tools, page: Tool) {
        self.sequence += 1;
        self.next_poll = None;
        self.task_pages = 0;
        self.has_running_tasks = false;
        self.rows.clear();
        self.folders.clear();
        self.cursor.clear();
        let (title, submit) = page.labels();
        ui.set_error("".into());
        ui.set_needs_access(false);
        ui.set_copied(false);
        ui.set_note("".into());
        ui.set_has_more(false);
        ui.set_has_previous(!self.previous.is_empty());
        ui.set_loading(false);
        ui.set_rows(model(Vec::new()));
        ui.set_title(title.into());
        ui.set_action(submit.into());
        ui.set_page(page);
        let description = match page {
            Tool::Remove => "You can restore these items from the recycle bin before they expire.",
            Tool::CancelTask => {
                "This removes the task from PikPak and stops any remaining transfer. Files already saved stay in your drive."
            }
            Tool::Revoke => "Anyone with this link will lose access.",
            Tool::Restore => "PikPak will restore this item to its original folder.",
            Tool::Upload => {
                "Choose a file or a folder. All files inside the chosen folder will be uploaded."
            }
            Tool::Cloud => {
                "PikPak saves the files in your cloud drive. Track progress in Downloads."
            }
            Tool::Download => "Choose a destination folder. Existing files are kept.",
            Tool::Star if ui.get_starred() => "Remove this item from your starred files?",
            Tool::Star => "Star this item in PikPak?",
            Tool::SaveShare => "Choose files to preview the contents, or save the entire share.",
            Tool::Files if self.entries.len() > 1 => {
                "Move, copy, share or recycle the selected items together."
            }
            Tool::Files => {
                "Use Ctrl+click to select multiple items, or Shift+click to select a range."
            }
            Tool::Account => "Loading account details…",
            _ => "",
        };
        ui.set_note(description.into());
        let name = match page {
            Tool::Remove
            | Tool::Rename
            | Tool::MoveItems
            | Tool::CopyItems
            | Tool::Star
            | Tool::Share
            | Tool::Files
            | Tool::Download => subject(&self.entries),
            Tool::CancelTask | Tool::Revoke | Tool::Restore => self
                .record
                .as_ref()
                .map(|r| r.title.to_string())
                .unwrap_or_default(),
            _ => String::new(),
        };
        ui.set_subject(name.into());
        if page == Tool::Destination {
            self.show_path(ui);
        } else if let Some(target) = &self.target {
            ui.set_save_to(target.name.as_str().into());
        }
    }

    fn show_path(&self, ui: &Tools) {
        let path = self
            .picking
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>()
            .join("  /  ");
        ui.set_save_to(path.into());
        ui.set_can_up(self.picking.len() > 1);
    }

    fn action(&self, ui: &Tools) -> Result<Action> {
        let entries = &self.entries;
        let ids = || entries.iter().map(|item| item.id.clone()).collect();
        let single = || -> Result<&Entry> {
            ensure!(entries.len() == 1, "Select one item.");
            Ok(&entries[0])
        };
        let record = || {
            self.record
                .as_ref()
                .map(|row| row.id.to_string())
                .ok_or_else(|| anyhow::anyhow!("Select an item first."))
        };
        let parent = self
            .target
            .as_ref()
            .map(|entry| entry.id.clone())
            .unwrap_or_default();
        let value = ui.get_value().to_string();
        Ok(match ui.get_page() {
            Tool::NewFolder => Action::CreateFolder {
                parent,
                name: value,
            },
            Tool::Rename => {
                let item = single()?;
                ensure!(item.name != value, "Enter a different name.");
                Action::Rename {
                    id: item.id.clone(),
                    name: value,
                }
            }
            Tool::Cloud => Action::AddTask {
                url: value.trim().to_owned(),
                parent,
            },
            Tool::Upload => Action::Upload {
                path: transfer_path(&value)?,
                parent,
            },
            Tool::Download => Action::Download {
                item: single()?.clone(),
                directory: transfer_path(&value)?,
            },
            Tool::MoveItems => Action::Move { ids: ids(), parent },
            Tool::CopyItems => Action::Copy { ids: ids(), parent },
            Tool::Remove => Action::Trash(ids()),
            Tool::Star => {
                let item = single()?;
                Action::Star {
                    id: item.id.clone(),
                    enabled: !item.starred,
                }
            }
            Tool::Share => Action::CreateShare {
                ids: ids(),
                days: [1, 7, 30, -1]
                    .get(ui.get_expiry() as usize)
                    .copied()
                    .unwrap_or(7),
                protected: ui.get_protect(),
            },
            Tool::SaveShare => Action::SaveShare {
                link: value.trim().to_owned(),
                password: ui.get_password().to_string(),
                parent,
            },
            Tool::CancelTask => Action::CancelTask(record()?),
            Tool::Restore => Action::Restore(vec![record()?]),
            Tool::Revoke => Action::RevokeShare(record()?),
            _ => bail!("Choose a file action."),
        })
    }
}

impl Controller {
    fn management_selection(&self) -> Vec<Entry> {
        if self.marked.is_empty() {
            return self
                .selected
                .iter()
                .filter(|entry| !entry.id.is_empty())
                .cloned()
                .collect();
        }
        self.gallery
            .entries
            .iter()
            .filter(|entry| self.marked.contains(&entry.id))
            .cloned()
            .collect()
    }

    pub(super) fn select_card(&mut self, app: &Workspace, id: &str, ctrl: bool, shift: bool) {
        let Some(item) = self.lookup(id) else { return };
        if !ctrl && !shift {
            self.select(app, Some(item));
            return;
        }
        if self.marked.is_empty()
            && let Some(current) = self.selected.as_ref()
            && app.get_selected_index() >= 0
        {
            self.marked.insert(current.id.clone());
        }
        if shift
            && let Some(anchor) = self.selected.as_ref()
            && let Some(first) = self.gallery.entries.iter().position(|e| e.id == anchor.id)
            && let Some(last) = self.gallery.entries.iter().position(|e| e.id == id)
        {
            if !ctrl {
                self.marked.clear();
            }
            self.marked.extend(
                self.gallery.entries[first.min(last)..=first.max(last)]
                    .iter()
                    .map(|e| e.id.clone()),
            );
            self.selected = Some(item);
        } else if self.marked.remove(id) {
            self.selected = self
                .gallery
                .entries
                .iter()
                .find(|e| self.marked.contains(&e.id))
                .cloned();
        } else {
            self.marked.insert(id.into());
            self.selected = Some(item);
        }
        self.render_gallery(app);
    }

    pub(super) fn select_all(&mut self, app: &Workspace) {
        self.marked = self
            .gallery
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        self.selected = self.gallery.entries.first().cloned();
        self.render_gallery(app);
    }

    pub(super) fn show_tools(&mut self, app: &Workspace, page: Tool) {
        if self.account.is_none() || self.busy {
            return;
        }
        let ui = app.global::<Tools>();
        if ui.get_working() {
            if let Some(page) = self.manager.transfer {
                ui.set_page(page);
            }
            return;
        }
        let current = ui.get_page();
        if page == Tool::Closed {
            return;
        }
        if current == Tool::Closed {
            self.manager.entries = self.management_selection();
            let target = self
                .folders
                .get(&self.location.folder)
                .map(|f| f.item.clone())
                .unwrap_or_else(Entry::root);
            self.manager.target = Some(target);
            self.manager.previous.clear();
            self.manager.record = None;
            ui.set_single(self.manager.entries.len() == 1);
            ui.set_has_files(!self.manager.entries.is_empty());
            ui.set_is_file(
                self.manager
                    .entries
                    .first()
                    .is_some_and(|entry| entry.kind != Kind::Folder),
            );
            ui.set_starred(
                self.manager
                    .entries
                    .first()
                    .is_some_and(|entry| entry.starred),
            );
        } else if page != current {
            self.manager.previous.push(current);
        }
        if page == Tool::SharedFiles {
            self.manager.extra.path.clear();
            self.manager.extra.picked.clear();
        } else if page == Tool::Destination {
            self.manager.picking = vec![Entry::root()];
        } else {
            let value = match page {
                Tool::Rename => self
                    .manager
                    .entries
                    .first()
                    .map(|e| e.name.clone())
                    .unwrap_or_default(),
                Tool::Download => crate::cloud::home()
                    .join("Downloads")
                    .to_string_lossy()
                    .into_owned(),
                _ => String::new(),
            };
            ui.set_value(value.into());
            ui.set_password("".into());
            ui.set_expiry(1);
            ui.set_protect(true);
        }
        if matches!(page, Tool::MoveItems | Tool::CopyItems) {
            self.manager.previous.push(page);
            self.manager.picking = vec![Entry::root()];
            self.enter_tool(app, Tool::Destination);
            return;
        }
        self.enter_tool(app, page);
    }

    fn enter_tool(&mut self, app: &Workspace, page: Tool) {
        let ui = app.global::<Tools>();
        self.manager.change_page(&ui, page);
        if ui.get_listing() {
            self.refresh_tools(app, false);
        } else if page == Tool::Account {
            let seq = self.manager.sequence;
            self.background(move |cloud| {
                Event::Manage(Update::Summary(seq, cloud.account_summary()))
            });
        }
    }

    pub(super) fn close_tools(&mut self, app: &Workspace, back: bool) {
        let ui = app.global::<Tools>();
        if ui.get_working() {
            if ui.get_is_transfer() {
                ui.set_page(Tool::Closed);
                app.invoke_focus_library();
            }
            return;
        }
        if back && let Some(previous) = self.manager.previous.pop() {
            if ui.get_page() == Tool::Destination
                && matches!(previous, Tool::MoveItems | Tool::CopyItems)
                && let Some(files) = self.manager.previous.pop()
            {
                self.manager.picking.clear();
                self.enter_tool(app, files);
                return;
            }
            self.enter_tool(app, previous);
            return;
        }
        self.manager.previous.clear();
        self.manager.entries.clear();
        self.manager.target = None;
        self.manager.record = None;
        self.manager.picking.clear();
        self.manager.change_page(&ui, Tool::Closed);
        ui.set_password("".into());
        ui.set_value("".into());
        ui.set_save_to("".into());
        app.invoke_focus_library();
    }

    pub(super) fn refresh_tools(&mut self, app: &Workspace, append: bool) {
        let ui = app.global::<Tools>();
        if ui.get_working() || ui.get_loading() {
            return;
        }
        let page = ui.get_page();
        let cursor = if append {
            self.manager.cursor.clone()
        } else {
            String::new()
        };
        if append && cursor.is_empty() {
            return;
        }
        let seq = self.manager.sequence;
        self.manager.next_poll = None;
        ui.set_error("".into());
        ui.set_loading(true);
        if let Some(section) = page.section() {
            let pages = if page == Tool::Tasks && !append {
                self.manager.task_pages.max(1)
            } else {
                1
            };
            self.background(move |cloud| {
                let fetch = || -> Result<Records> {
                    let mut result = cloud.records(section, &cursor)?;
                    let mut seen = HashSet::new();
                    for _ in 1..pages {
                        if result.next.is_empty() || !seen.insert(result.next.clone()) {
                            break;
                        }
                        let next = cloud.records(section, &result.next)?;
                        result.rows.extend(next.rows);
                        result.next = next.next;
                    }
                    Ok(result)
                };
                Event::Manage(Update::Records(seq, append, fetch()))
            });
        } else if let Some(folder) = self
            .manager
            .picking
            .last()
            .filter(|_| page == Tool::Destination)
        {
            let id = folder.id.clone();
            self.background(move |cloud| {
                Event::Manage(Update::Folders(
                    seq,
                    append,
                    cloud.list(&id, "", &cursor, true, 100),
                ))
            });
        } else {
            self.extra_page(app, page, append, cursor);
        }
    }

    pub(super) fn choose_record(&mut self, app: &Workspace, id: &str) {
        let ui = app.global::<Tools>();
        if ui.get_working() {
            return;
        }
        let Some(row) = self.manager.rows.iter().find(|row| row.id == id).cloned() else {
            return;
        };
        let page = match ui.get_page() {
            Tool::Watched | Tool::SharedFiles => {
                self.choose_extra(app, ui.get_page(), row);
                return;
            }
            Tool::Tasks => Tool::CancelTask,
            Tool::Trash => Tool::Restore,
            Tool::Shares => Tool::Revoke,
            Tool::Destination => {
                if let Some(folder) = self
                    .manager
                    .folders
                    .iter()
                    .find(|folder| folder.id == id)
                    .cloned()
                {
                    self.manager.picking.push(folder);
                    self.enter_tool(app, Tool::Destination);
                }
                return;
            }
            _ => return,
        };
        self.manager.record = Some(row);
        self.show_tools(app, page);
    }

    pub(super) fn folder_up(&mut self, app: &Workspace) {
        if app.global::<Tools>().get_page() == Tool::SharedFiles {
            self.manager.extra.path.pop();
            self.enter_tool(app, Tool::SharedFiles);
            return;
        }
        if self.manager.picking.len() > 1 {
            self.manager.picking.pop();
            self.enter_tool(app, Tool::Destination);
        }
    }

    pub(super) fn browse_local(&mut self, app: &Workspace, directory: bool) {
        let ui = app.global::<Tools>();
        if ui.get_working() {
            return;
        }
        ui.set_working(true);
        let seq = self.manager.sequence;
        self.background(move |_| {
            let chooser = rfd::FileDialog::new();
            let selected = if directory {
                chooser.pick_folder()
            } else {
                chooser.pick_file()
            };
            Event::Manage(Update::Chosen(seq, selected))
        });
    }

    pub(super) fn authorize(&mut self, app: &Workspace) {
        let ui = app.global::<Tools>();
        if ui.get_working() || self.account.is_none() {
            return;
        }
        ui.set_authorizing(true);
        ui.set_working(true);
        ui.set_error("".into());
        self.manager.sequence += 1;
        self.manager.next_poll = None;
        self.background(move |cloud| {
            let result = cloud.authorize_management().and_then(|_| cloud.account());
            Event::Manage(Update::Authorized(result))
        });
    }

    pub(super) fn submit_tool(&mut self, app: &Workspace) {
        let ui = app.global::<Tools>();
        if ui.get_working() || ui.get_needs_access() || self.account.is_none() {
            return;
        }
        let page = ui.get_page();
        ui.set_error("".into());
        if page == Tool::Destination {
            self.manager.target = self.manager.picking.last().cloned();
            if let Some(previous) = self.manager.previous.pop() {
                self.enter_tool(app, previous);
            }
            return;
        }
        if page == Tool::Cloud {
            self.cloud_batch(app);
            return;
        }
        if page == Tool::SharedFiles {
            self.save_selected(app);
            return;
        }
        let action = match self.manager.action(&ui) {
            Ok(action) => action,
            Err(error) => {
                error_message(&ui, error);
                return;
            }
        };
        if let Action::Move {
            ref ids,
            ref parent,
        }
        | Action::Copy {
            ref ids,
            ref parent,
        } = action
        {
            if self
                .manager
                .picking
                .iter()
                .any(|folder| ids.contains(&folder.id))
                || ids.contains(parent)
            {
                ui.set_error("Choose a destination outside the selected folders.".into());
                return;
            }
            if page == Tool::MoveItems
                && parent == &self.location.folder
                && self.location.query.is_empty()
                && self
                    .manager
                    .entries
                    .iter()
                    .all(|item| self.gallery.entries.contains(item))
            {
                ui.set_error(
                    "These items are already in this folder. Choose another destination.".into(),
                );
                return;
            }
        }
        if matches!(page, Tool::Upload | Tool::Download) {
            self.manager.transfer = Some(page);
            ui.set_is_transfer(true);
            ui.set_note("Transfer in progress. You can hide this window and keep browsing.".into());
        }
        ui.set_working(true);
        self.background(move |cloud| Event::Manage(Update::Done(page, cloud.perform(action))));
    }

    fn finish_action(&mut self, app: &Workspace, page: Tool, message: String) {
        let ui = app.global::<Tools>();
        if matches!(
            page,
            Tool::SaveShare | Tool::Upload | Tool::MoveItems | Tool::CopyItems
        ) && let Some(entry) = self.manager.target.clone()
        {
            self.library.destination(entry, app);
        }
        if page == Tool::CancelTask
            && let Some(record) = &self.manager.record
        {
            self.library.watches.retain(|w| w.id != record.id.as_str());
            self.library.changed();
        }
        if matches!(
            page,
            Tool::NewFolder
                | Tool::Rename
                | Tool::MoveItems
                | Tool::CopyItems
                | Tool::Remove
                | Tool::Restore
                | Tool::Star
                | Tool::SaveShare
                | Tool::Upload
        ) {
            self.invalidate_after_write(app, page);
        }
        match page {
            Tool::CancelTask | Tool::Restore | Tool::Revoke => {
                let list = match page {
                    Tool::Restore => Tool::Trash,
                    Tool::Revoke => Tool::Shares,
                    _ => Tool::Tasks,
                };
                self.manager.previous.clear();
                self.enter_tool(app, list);
                ui.set_note(message.into());
            }
            Tool::Share => {
                self.manager.previous.clear();
                self.enter_tool(app, Tool::Result);
                ui.set_title("Share link".into());
                ui.set_note(message.into());
            }
            _ => {
                self.close_tools(app, false);
                self.notice(app, message);
            }
        }
    }

    fn invalidate_after_write(&mut self, app: &Workspace, page: Tool) {
        self.history.retain(|visit| {
            visit.location.query.is_empty()
                && visit.location.folder != self.location.folder
                && !self
                    .manager
                    .target
                    .as_ref()
                    .is_some_and(|target| visit.location.folder == target.id)
                && !self.manager.entries.iter().any(|item| {
                    visit.location.folder == item.id
                        || visit
                            .gallery
                            .entries
                            .iter()
                            .any(|entry| entry.id == item.id)
                })
        });
        let mut location = self.location.clone();
        let mut affected = HashSet::new();
        if matches!(page, Tool::Remove | Tool::MoveItems | Tool::Rename) {
            for entry in &self.manager.entries {
                affected.insert(entry.id.clone());
            }
        }
        if matches!(page, Tool::MoveItems | Tool::Remove) {
            let mut current = Some(self.location.folder.as_str());
            for _ in 0..40 {
                let Some(id) = current else { break };
                if affected.contains(id) {
                    location = Location::default();
                    break;
                }
                current = self.folders.get(id).and_then(|node| node.parent.as_deref());
            }
        }
        if page == Tool::Rename {
            if let Some(entry) = self.manager.entries.first()
                && let Some(node) = self.folders.get_mut(&entry.id)
            {
                node.item.name = app.global::<Tools>().get_value().to_string();
            }
        } else if !affected.is_empty() {
            for node in self.folders.values_mut() {
                node.children.retain(|id| !affected.contains(id));
            }
            for id in &affected {
                self.folders.remove(id);
            }
        }
        if let Some(target) = &self.manager.target
            && let Some(folder) = self.folders.get_mut(&target.id)
            && target.id != location.folder
            && matches!(
                page,
                Tool::NewFolder
                    | Tool::MoveItems
                    | Tool::CopyItems
                    | Tool::Upload
                    | Tool::SaveShare
            )
        {
            folder.loaded = false;
            folder.open = false;
            folder.cursor.clear();
        }
        for items in [&mut self.library.pins, &mut self.library.recent] {
            if page == Tool::Remove {
                items.retain(|e| !affected.contains(&e.id));
            }
            if page == Tool::Rename {
                for e in items.iter_mut().filter(|e| affected.contains(&e.id)) {
                    e.name = app.global::<Tools>().get_value().to_string();
                }
            }
        }
        if page == Tool::Remove {
            self.library
                .watching
                .retain(|s| !affected.contains(&s.entry.id));
        }
        self.library.changed();
        self.library.shortcuts(app);
        self.marked.clear();
        self.unavailable.clear();
        self.select(app, None);
        self.update_nav(app);
        if !self.busy {
            self.load(app, location, false);
        }
    }

    pub(super) fn poll_tasks(&mut self, app: &Workspace) {
        if self
            .manager
            .next_poll
            .is_some_and(|time| time <= Instant::now())
        {
            self.refresh_tools(app, false);
        }
    }

    pub(super) fn management_event(&mut self, app: &Workspace, update: Update) {
        let ui = app.global::<Tools>();
        match update {
            Update::Extra(reply) => self.receive_extra(app, reply),
            Update::Summary(seq, result) if seq == self.manager.sequence => match result {
                Ok(info) => ui.set_note(info.into()),
                Err(error) => {
                    ui.set_note("".into());
                    error_message(&ui, error);
                }
            },
            Update::Authorized(result) => {
                ui.set_authorizing(false);
                ui.set_working(false);
                ui.set_loading(false);
                match result {
                    Ok(Some(id)) if self.account.as_ref() == Some(&id) => {
                        ui.set_needs_access(false);
                        ui.set_error("".into());
                        if ui.get_listing() {
                            self.refresh_tools(app, false);
                        }
                        ui.set_note(
                            "Authorization completed. You can now submit your request.".into(),
                        );
                    }
                    Ok(account) => {
                        self.close_tools(app, false);
                        self.clear_account(app);
                        self.account = account;
                        self.load_library(app);
                        self.update_nav(app);
                        if self.account.is_some() {
                            self.load(app, Location::default(), false);
                        }
                    }
                    Err(error) => error_message(&ui, error),
                }
            }
            Update::Chosen(seq, path) if seq == self.manager.sequence => {
                ui.set_working(false);
                if let Some(path) = path {
                    match path.into_os_string().into_string() {
                        Ok(value) => ui.set_value(value.into()),
                        Err(_) => ui.set_error("Choose a path with a UTF-8 name.".into()),
                    }
                }
            }
            Update::Done(page, result) => {
                let hidden = ui.get_page() == Tool::Closed;
                ui.set_working(false);
                ui.set_is_transfer(false);
                self.manager.transfer = None;
                match result {
                    Ok(message) => self.finish_action(app, page, message),
                    Err(error) => {
                        if hidden {
                            ui.set_page(page);
                        }
                        if matches!(page, Tool::Download | Tool::Upload) {
                            ui.set_note("".into());
                        }
                        error_message(&ui, error);
                    }
                }
            }
            Update::Records(seq, append, result) if seq == self.manager.sequence => {
                ui.set_loading(false);
                let records = match result {
                    Err(error) => {
                        error_message(&ui, error);
                        return;
                    }
                    Ok(records) => records,
                };
                if !append {
                    self.manager.rows.clear();
                }
                let page = ui.get_page();
                let mut running = false;
                for record in records.rows {
                    running |= record.running;
                    let action = match page {
                        Tool::SharedFiles if record.detail == "Folder" => "Open",
                        Tool::Tasks if record.running => "Cancel",
                        Tool::Tasks => "Remove",
                        Tool::Shares => "Revoke",
                        Tool::Trash => "Restore",
                        _ => "",
                    };
                    let row = ToolRow {
                        checked: self.manager.extra.picked.contains(&record.id),
                        id: record.id.into(),
                        title: record.title.into(),
                        detail: record.detail.into(),
                        progress: record.progress.unwrap_or(-1.0),
                        action: action.into(),
                    };
                    if let Some(existing) =
                        self.manager.rows.iter_mut().find(|old| old.id == row.id)
                    {
                        *existing = row;
                    } else {
                        self.manager.rows.push(row);
                    }
                }
                self.manager.cursor = records.next;
                ui.set_has_more(!self.manager.cursor.is_empty());
                ui.set_rows(model(self.manager.rows.clone()));
                if page == Tool::Tasks {
                    self.manager.task_pages = if append {
                        self.manager.task_pages + 1
                    } else {
                        self.manager.task_pages.max(1)
                    };
                    self.manager.has_running_tasks =
                        running || (append && self.manager.has_running_tasks);
                    if self.manager.has_running_tasks {
                        self.manager.next_poll = Some(Instant::now() + Duration::from_secs(5));
                    }
                }
            }
            Update::Folders(seq, append, result) if seq == self.manager.sequence => {
                ui.set_loading(false);
                let batch = match result {
                    Err(error) => {
                        error_message(&ui, error);
                        return;
                    }
                    Ok(batch) => batch,
                };
                if !append {
                    self.manager.folders.clear();
                }
                let excluded = self
                    .manager
                    .previous
                    .last()
                    .is_some_and(|page| matches!(page, Tool::MoveItems | Tool::CopyItems));
                for entry in batch.entries {
                    if entry.kind != Kind::Folder
                        || self.manager.folders.iter().any(|item| item.id == entry.id)
                        || (excluded && self.manager.entries.iter().any(|item| item.id == entry.id))
                    {
                        continue;
                    }
                    self.manager.folders.push(entry);
                }
                self.manager
                    .folders
                    .sort_by(|a, b| self.settings.order.compare(a, b));
                self.manager.rows = self
                    .manager
                    .folders
                    .iter()
                    .map(|folder| ToolRow {
                        id: folder.id.as_str().into(),
                        title: folder.name.as_str().into(),
                        detail: SharedString::new(),
                        progress: -1.0,
                        action: "Open".into(),
                        checked: false,
                    })
                    .collect();
                self.manager.cursor = batch.next;
                ui.set_has_more(!self.manager.cursor.is_empty());
                ui.set_rows(model(self.manager.rows.clone()));
            }
            _ => {}
        }
    }
}
