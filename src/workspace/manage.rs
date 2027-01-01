pub(super) mod extras;
mod records;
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
    uploads: Vec<PathBuf>,
    source: Option<(Location, Page)>,
    target: Option<Entry>,
    picking: Vec<Entry>,
    folders: Vec<Entry>,
    rows: Vec<ToolRow>,
    record: Option<ToolRow>,
    records: records::Selection,
    cursor: String,
    sequence: u64,
    next_poll: Option<Instant>,
    task_pages: usize,
    has_running_tasks: bool,
    extra: extras::Drive,
}

pub(super) enum Update {
    Extra(extras::Reply),
    Summary(u64, Result<String>),
    Records(u64, bool, Result<Records>),
    Folders(u64, bool, Result<Page>),
    Chosen(u64, Option<Vec<PathBuf>>),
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
            Self::TaskDetail => (tr!("Download details"), ""),
            Self::Watched => (tr!("Continue watching"), ""),
            Self::SharedFiles => (tr!("Choose shared files"), tr!("Save selected")),
            Self::Restored => (tr!("Saved share history"), ""),
            Self::Closed => ("", ""),
            Self::Files => (tr!("File actions"), ""),
            Self::Cloud => (tr!("Cloud download"), tr!("Add download")),
            Self::NewFolder => (tr!("New folder"), tr!("Create folder")),
            Self::Rename => (tr!("Rename"), tr!("Rename")),
            Self::MoveItems => (tr!("Move to folder"), tr!("Move here")),
            Self::CopyItems => (tr!("Copy to folder"), tr!("Copy here")),
            Self::Star => (tr!("Change star"), tr!("Confirm")),
            Self::Remove => (tr!("Move to recycle bin?"), tr!("Move to recycle bin")),
            Self::Upload => (tr!("Upload to PikPak"), tr!("Queue upload")),
            Self::Download => (tr!("Download to computer"), tr!("Queue download")),
            Self::Share => (tr!("Create share link"), tr!("Create link")),
            Self::SaveShare => (tr!("Save a shared link"), tr!("Save all")),
            Self::CancelTask => (tr!("Remove cloud download?"), tr!("Remove task")),
            Self::Revoke => (tr!("Revoke share link?"), tr!("Revoke link")),
            Self::Restore => (tr!("Restore from recycle bin?"), tr!("Restore")),
            Self::Account => (tr!("Account"), ""),
            Self::Tasks => (tr!("Cloud downloads"), ""),
            Self::Shares => (tr!("My shares"), ""),
            Self::Trash => (tr!("Recycle bin"), ""),
            Self::Result => (tr!("Done"), ""),
            Self::Destination => (tr!("Choose a folder"), tr!("Use this folder")),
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
        [first, second] => tr!("{} and {}", first.name, second.name),
        [first, ..] => tr!("{} items, including {}", items.len(), first.name),
    }
}

fn transfer_path(value: &str) -> Result<PathBuf> {
    let path = PathBuf::from(value);
    ensure!(
        path.is_absolute(),
        tr!("Choose a local file or folder, or enter its full path.")
    );
    Ok(path)
}

impl Manager {
    fn change_page(&mut self, ui: &Tools, page: Tool) {
        let old = ui.get_page();
        let task_page = |p| matches!(p, Tool::Tasks | Tool::CancelTask | Tool::TaskDetail);
        let trash_page = |p| matches!(p, Tool::Trash | Tool::Restore);
        if !(task_page(page) && task_page(old) || trash_page(page) && trash_page(old)) {
            self.records.clear();
            self.task_pages = 0;
        }
        ui.set_record_count(self.records.picked.len() as i32);
        self.sequence += 1;
        self.next_poll = None;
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
            Tool::Remove => {
                tr!("You can restore these items from the recycle bin before they expire.")
            }
            Tool::CancelTask => {
                tr!(
                    "This removes the task from PikPak and stops any remaining transfer. Files already saved stay in your drive."
                )
            }
            Tool::Revoke => tr!("Anyone with this link will lose access."),
            Tool::Restore => tr!("PikPak will restore this item to its original folder."),
            Tool::Upload => {
                tr!(
                    "Choose a file or a folder. All files inside the chosen folder will be uploaded."
                )
            }
            Tool::Cloud => {
                tr!("PikPak saves the files in your cloud drive. Track progress in Downloads.")
            }
            Tool::Download => tr!("Choose a destination folder. Existing files are kept."),
            Tool::Star if ui.get_starred() => tr!("Remove this item from your starred files?"),
            Tool::Star => tr!("Star this item in PikPak?"),
            Tool::SaveShare => {
                tr!("Choose files to preview the contents, or save the entire share.")
            }
            Tool::Files if self.entries.len() > 1 => {
                tr!("Rename, move, copy, download, share or recycle these items together.")
            }
            Tool::Files => {
                tr!("Use Ctrl+click to select multiple items, or Shift+click to select a range.")
            }
            Tool::Account => tr!("Loading account details…"),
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
            ui.set_save_to(target.display_name().into());
        }
    }

    fn show_path(&self, ui: &Tools) {
        let path = self
            .picking
            .iter()
            .map(Entry::display_name)
            .collect::<Vec<_>>()
            .join("  /  ");
        ui.set_save_to(path.into());
        ui.set_can_up(self.picking.len() > 1);
    }

    fn action(&self, ui: &Tools) -> Result<Action> {
        let entries = &self.entries;
        let ids = || entries.iter().map(|item| item.id.clone()).collect();
        let single = || -> Result<&Entry> {
            ensure!(entries.len() == 1, tr!("Select one item."));
            Ok(&entries[0])
        };
        let record = || {
            self.record
                .as_ref()
                .map(|row| row.id.to_string())
                .ok_or_else(|| anyhow::anyhow!(tr!("Select an item first.")))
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
                ensure!(item.name != value, tr!("Enter a different name."));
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
            Tool::CancelTask if !self.records.pending.is_empty() => {
                Action::CancelTasks(self.records.pending.clone())
            }
            Tool::CancelTask => Action::CancelTask(record()?),
            Tool::Restore if !self.records.pending.is_empty() => {
                Action::Restore(self.records.pending.clone())
            }
            Tool::Restore => Action::Restore(vec![record()?]),
            Tool::Revoke => Action::RevokeShare(record()?),
            _ => bail!(tr!("Choose a file action.")),
        })
    }
}

impl Controller {
    pub(super) fn management_selection(&self) -> Vec<Entry> {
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
        self.pending_restore = None;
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
        self.pending_restore = None;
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
            return;
        }
        let current = ui.get_page();
        if page == Tool::Closed {
            return;
        }
        if current == Tool::Closed {
            self.manager.entries = self.management_selection();
            self.manager.source = None;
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
        if page == Tool::Rename && self.manager.entries.len() > 1 {
            let entries = std::mem::take(&mut self.manager.entries);
            self.close_tools(app, false);
            self.show_rename(app, entries);
            return;
        }
        if page == Tool::Upload {
            self.manager.uploads.clear();
            ui.set_upload_paths(model(Vec::new()));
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

    pub(super) fn review_transfer(
        &mut self,
        app: &Workspace,
        entries: Vec<Entry>,
        source: (Location, Page),
        target: Entry,
        path: Vec<Entry>,
        copy: bool,
    ) {
        let ui = app.global::<Tools>();
        self.manager.entries = entries;
        self.manager.source = Some(source);
        self.manager.target = Some(target);
        self.manager.picking = path;
        self.manager.previous.clear();
        self.manager.record = None;
        ui.set_single(self.manager.entries.len() == 1);
        ui.set_has_files(true);
        self.enter_tool(
            app,
            if copy {
                Tool::CopyItems
            } else {
                Tool::MoveItems
            },
        );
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
        self.manager.uploads.clear();
        ui.set_upload_paths(model(Vec::new()));
        self.manager.source = None;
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
            let pages = if matches!(page, Tool::Tasks | Tool::Trash) && !append {
                self.manager.task_pages.max(1)
            } else {
                1
            };
            let phase = self.manager.records.phase.argument();
            self.background(move |cloud| {
                let fetch = || -> Result<Records> {
                    let mut result = cloud.records_filtered(
                        section,
                        &cursor,
                        if section == Section::Tasks {
                            phase
                        } else {
                            None
                        },
                    )?;
                    let mut seen = HashSet::new();
                    for _ in 1..pages {
                        if result.next.is_empty() || !seen.insert(result.next.clone()) {
                            break;
                        }
                        let next = cloud.records_filtered(
                            section,
                            &result.next,
                            if section == Section::Tasks {
                                phase
                            } else {
                                None
                            },
                        )?;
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

    pub(super) fn task_filter(&mut self, app: &Workspace, index: i32) {
        let ui = app.global::<Tools>();
        if ui.get_page() != Tool::Tasks || ui.get_working() {
            return;
        }
        let Some(phase) = records::TaskPhase::from_index(index) else {
            return;
        };
        self.manager.records.filter(phase);
        self.manager.task_pages = 0;
        ui.set_task_phase(index);
        self.enter_tool(app, Tool::Tasks);
    }

    pub(super) fn toggle_record(&mut self, app: &Workspace, id: &str) {
        let ui = app.global::<Tools>();
        if !matches!(ui.get_page(), Tool::Tasks | Tool::Trash)
            || ui.get_working()
            || ui.get_loading()
        {
            return;
        }
        let Some(row) = self.manager.rows.iter().find(|r| r.id == id) else {
            return;
        };
        self.manager.records.toggle(id, &row.title);
        for row in &mut self.manager.rows {
            row.checked = self.manager.records.picked.contains_key(row.id.as_str());
        }
        ui.set_record_count(self.manager.records.picked.len() as i32);
        ui.set_rows(model(self.manager.rows.clone()));
    }

    pub(super) fn confirm_records(&mut self, app: &Workspace) {
        let ui = app.global::<Tools>();
        if !matches!(ui.get_page(), Tool::Tasks | Tool::Trash)
            || ui.get_working()
            || ui.get_loading()
            || self.manager.records.picked.is_empty()
        {
            return;
        }
        let title = self.manager.records.confirm();
        let count = self.manager.records.pending.len();
        let restoring = ui.get_page() == Tool::Trash;
        self.show_tools(
            app,
            if restoring {
                Tool::Restore
            } else {
                Tool::CancelTask
            },
        );
        ui.set_subject(title.into());
        if restoring {
            ui.set_title(tr!("Restore {} items?", count).into());
            ui.set_action(tr!("Restore {} items", count).into());
            ui.set_note(tr!("PikPak will restore these items to their original folders.").into());
        } else {
            ui.set_title(tr!("Remove {} cloud downloads?", count).into());
            ui.set_action(tr!("Remove {} tasks", count).into());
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
        self.manager.records.pending.clear();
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

    pub(super) fn review_upload(
        &mut self,
        app: &Workspace,
        paths: Vec<PathBuf>,
        destination: Entry,
    ) {
        self.show_tools(app, Tool::Upload);
        self.manager.target = Some(destination);
        self.manager
            .change_page(&app.global::<Tools>(), Tool::Upload);
        self.set_local_paths(app, paths);
    }

    fn set_local_paths(&mut self, app: &Workspace, mut paths: Vec<PathBuf>) {
        let ui = app.global::<Tools>();
        let mut seen = HashSet::new();
        paths.retain(|p| seen.insert(p.clone()));
        if paths.is_empty() {
            return;
        }
        if paths
            .iter()
            .any(|p| !p.is_absolute() || p.to_str().is_none())
        {
            ui.set_error(tr!("Choose absolute paths with UTF-8 names.").into());
            return;
        }
        ui.set_error("".into());
        self.manager.uploads.clear();
        ui.set_upload_paths(model(Vec::new()));
        if paths.len() == 1 {
            ui.set_value(paths[0].to_string_lossy().as_ref().into());
        } else {
            ui.set_value(tr!("{} local items", paths.len()).into());
            ui.set_upload_paths(model(
                paths
                    .iter()
                    .map(|p| SharedString::from(p.to_string_lossy().as_ref()))
                    .collect(),
            ));
            self.manager.uploads = paths;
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
                chooser.pick_folder().map(|path| vec![path])
            } else {
                chooser.pick_files()
            };
            Event::Manage(Update::Chosen(seq, selected))
        });
    }

    pub(super) fn authorize(&mut self, app: &Workspace) {
        let ui = app.global::<Tools>();
        if ui.get_working() || self.account.is_none() {
            return;
        }
        if self.transfers.running() {
            ui.set_error(
                tr!("Wait for the active transfer or cancel it before changing authorization.")
                    .into(),
            );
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
        if page == Tool::Upload && !self.manager.uploads.is_empty() {
            let parent = self
                .manager
                .target
                .as_ref()
                .map(|entry| entry.id.clone())
                .unwrap_or_default();
            let actions = self
                .manager
                .uploads
                .iter()
                .cloned()
                .map(|path| Action::Upload {
                    path,
                    parent: parent.clone(),
                })
                .collect();
            self.queue_transfers(app, actions, self.manager.target.clone());
            return;
        }
        if page == Tool::Download {
            if self.manager.entries.is_empty() {
                ui.set_error(tr!("Select files to download.").into());
                return;
            }
            let directory = match transfer_path(&ui.get_value()) {
                Ok(dir) => dir,
                Err(e) => {
                    error_message(&ui, e);
                    return;
                }
            };
            let actions = self
                .manager
                .entries
                .iter()
                .cloned()
                .map(|item| Action::Download {
                    item,
                    directory: directory.clone(),
                })
                .collect();
            self.queue_transfers(app, actions, None);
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
                ui.set_error(tr!("Choose a destination outside the selected folders.").into());
                return;
            }
            let (source_location, source_gallery) = self
                .manager
                .source
                .as_ref()
                .map(|(location, gallery)| (location, gallery))
                .unwrap_or((&self.location, &self.gallery));
            if page == Tool::MoveItems
                && parent == &source_location.folder
                && source_location.query.is_empty()
                && self
                    .manager
                    .entries
                    .iter()
                    .all(|item| source_gallery.entries.contains(item))
            {
                ui.set_error(
                    tr!("These items are already in this folder. Choose another destination.")
                        .into(),
                );
                return;
            }
        }
        if page == Tool::Upload {
            self.queue_transfers(app, vec![action], self.manager.target.clone());
            return;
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
        if page == Tool::CancelTask {
            let ids = if self.manager.records.pending.is_empty() {
                self.manager
                    .record
                    .iter()
                    .map(|r| r.id.to_string())
                    .collect::<Vec<_>>()
            } else {
                self.manager.records.pending.clone()
            };
            self.library.watches.retain(|w| !ids.contains(&w.id));
            self.library.changed();
            self.manager.records.clear();
        }
        if page == Tool::Restore {
            self.manager.records.clear();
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
        if page == Tool::MoveItems {
            self.clipboard.clear_cut(&self.manager.entries);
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
                ui.set_title(tr!("Share link").into());
                ui.set_note(message.into());
            }
            _ => {
                self.close_tools(app, false);
                self.notice(app, message);
            }
        }
    }

    pub(super) fn renamed(&mut self, app: &Workspace, done: &[(Entry, String)]) {
        let entries: Vec<_> = done.iter().map(|(entry, _)| entry.clone()).collect();
        let names: std::collections::HashMap<_, _> = done
            .iter()
            .map(|(entry, name)| (entry.id.as_str(), name))
            .collect();
        let change = super::tabs::Change::new(
            Tool::Rename,
            &entries,
            None,
            &self.location,
            &self.gallery,
            &self.folders,
        );
        self.catalog.invalidate(app);
        for (entry, name) in done {
            if let Some(node) = self.folders.get_mut(&entry.id) {
                node.item.name.clone_from(name);
            }
        }
        for entry in self
            .library
            .pins
            .iter_mut()
            .chain(&mut self.library.recent)
            .chain(&mut self.library.tab_pins)
            .chain(
                self.library
                    .watching
                    .iter_mut()
                    .map(|watch| &mut watch.entry),
            )
        {
            if let Some(name) = names.get(entry.id.as_str()) {
                entry.name.clone_from(name);
            }
        }
        self.library.changed();
        self.library.shortcuts(app);
        self.unavailable.clear();
        self.invalidate_visits(app, &change);
    }

    fn invalidate_after_write(&mut self, app: &Workspace, page: Tool) {
        if page == Tool::Rename {
            if let Some(item) = self.manager.entries.first() {
                self.renamed(
                    app,
                    &[(item.clone(), app.global::<Tools>().get_value().to_string())],
                );
            }
            return;
        }
        let (source_location, source_gallery) = self
            .manager
            .source
            .as_ref()
            .map(|(location, gallery)| (location, gallery))
            .unwrap_or((&self.location, &self.gallery));
        let change = super::tabs::Change::new(
            page,
            &self.manager.entries,
            self.manager.target.as_ref(),
            source_location,
            source_gallery,
            &self.folders,
        );
        self.catalog.invalidate(app);
        let affected = &change.departed;
        if !affected.is_empty() {
            for node in self.folders.values_mut() {
                node.children.retain(|id| !affected.contains(id));
            }
            for id in affected {
                self.folders.remove(id);
            }
        }
        if let Some(target) = &self.manager.target
            && let Some(folder) = self.folders.get_mut(&target.id)
            && target.id != self.location.folder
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
        for items in [
            &mut self.library.pins,
            &mut self.library.recent,
            &mut self.library.tab_pins,
        ] {
            if page == Tool::Remove {
                items.retain(|e| !affected.contains(&e.id));
            }
        }
        if page == Tool::Remove {
            self.library
                .watching
                .retain(|s| !affected.contains(&s.entry.id));
        }
        self.library.changed();
        self.library.shortcuts(app);
        self.unavailable.clear();
        self.invalidate_visits(app, &change);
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
                            tr!("Authorization completed. You can now submit your request.").into(),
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
            Update::Chosen(seq, paths) if seq == self.manager.sequence => {
                ui.set_working(false);
                if let Some(paths) = paths {
                    self.set_local_paths(app, paths);
                }
            }
            Update::Done(page, result) => {
                ui.set_working(false);
                match result {
                    Ok(message) => self.finish_action(app, page, message),
                    Err(error) => error_message(&ui, error),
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
                        Tool::SharedFiles if record.detail == "Folder" => tr!("Open"),
                        Tool::Tasks if record.running => tr!("Cancel"),
                        Tool::Tasks => tr!("Remove"),
                        Tool::Shares => tr!("Revoke"),
                        Tool::Trash => tr!("Restore"),
                        _ => "",
                    };
                    let row = ToolRow {
                        checked: if matches!(page, Tool::Tasks | Tool::Trash) {
                            self.manager.records.picked.contains_key(&record.id)
                        } else {
                            self.manager.extra.picked.contains(&record.id)
                        },
                        id: record.id.into(),
                        title: record.title.into(),
                        detail: if page == Tool::SharedFiles && record.detail == "Folder" {
                            tr!("Folder").into()
                        } else {
                            record.detail.into()
                        },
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
                if !append && matches!(page, Tool::Tasks | Tool::Trash) {
                    self.manager
                        .records
                        .picked
                        .retain(|id, _| self.manager.rows.iter().any(|r| r.id == id.as_str()));
                }
                ui.set_record_count(self.manager.records.picked.len() as i32);
                self.manager.cursor = records.next;
                ui.set_has_more(!self.manager.cursor.is_empty());
                ui.set_rows(model(self.manager.rows.clone()));
                if matches!(page, Tool::Tasks | Tool::Trash) {
                    self.manager.task_pages = if append {
                        self.manager.task_pages + 1
                    } else {
                        self.manager.task_pages.max(1)
                    };
                    self.manager.has_running_tasks = page == Tool::Tasks
                        && (running || (append && self.manager.has_running_tasks));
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
                        action: tr!("Open").into(),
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
