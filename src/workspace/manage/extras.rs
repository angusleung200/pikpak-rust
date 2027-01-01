use super::*;
use crate::operations::extras::{Added, Batch, Task};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(in crate::workspace) struct Watch {
    pub(super) id: String,
    destination: Entry,
    #[serde(default)]
    group: String,
    #[serde(default)]
    saved: usize,
    #[serde(default)]
    failed: usize,
    #[serde(skip)]
    missed: u8,
}

impl Watch {
    // Hold batch notifications until all submitted task IDs have settled.
    fn finish(&self, mut task: Task, pending: &mut VecDeque<Watch>) -> Option<Task> {
        if self.group.is_empty() {
            return Some(task);
        }
        let saved = self.saved + usize::from(task.success());
        let failed = self.failed + usize::from(!task.success());
        let mut more = false;
        for watch in pending.iter_mut().filter(|watch| watch.group == self.group) {
            watch.saved = saved;
            watch.failed = failed;
            more = true;
        }
        if more {
            return None;
        }
        task.name = tr!("{} saved · {} failed", saved, failed);
        task.file_id.clear();
        task.message.clear();
        task.status = if saved > 0 { "Complete" } else { "Failed" }.into();
        Some(task)
    }
}

#[derive(Default)]
pub(super) struct Drive {
    pub(super) picked: HashSet<String>,
    pub(super) path: Vec<(String, String)>,
    task: Option<Task>,
    ready: VecDeque<(Task, Option<Entry>)>,
    notice: Option<(Task, Option<Entry>)>,
    active: bool,
    next: Option<Instant>,
    destinations: HashMap<String, Entry>,
}

pub(in crate::workspace) enum Reply {
    Added(Added),
    Detail(u64, Result<Task>),
    Progress(u64, String, Result<Task>),
    Open(u64, Result<Entry>, bool),
    Torrents(u64, Result<Vec<String>>),
    Continue(u64, Result<Entry>),
}

fn row(id: String, title: String, detail: String, action: &str, progress: f32) -> ToolRow {
    ToolRow {
        id: id.into(),
        title: title.into(),
        detail: detail.into(),
        action: action.into(),
        progress,
        ..ToolRow::default()
    }
}

fn text_time(s: f32) -> String {
    let s = s as u32;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

impl Controller {
    pub(in crate::workspace) fn cloud_batch(&mut self, app: &Workspace) {
        let ui = app.global::<Tools>();
        let batch = Batch::parse(&ui.get_value());
        if !batch.can_submit() {
            ui.set_error(tr!("Fix invalid lines before adding downloads.").into());
            return;
        }
        let parent = self
            .manager
            .target
            .as_ref()
            .map(|t| t.id.clone())
            .unwrap_or_default();
        ui.set_working(true);
        ui.set_note(tr!("Adding {} downloads…", batch.links.len()).into());
        self.background(move |cloud| {
            Event::Manage(Update::Extra(Reply::Added(
                cloud.add_batch(batch.links, &parent),
            )))
        });
    }

    pub(in crate::workspace) fn import_torrents(
        &mut self,
        app: &Workspace,
        paths: Option<Vec<PathBuf>>,
    ) {
        let ui = app.global::<Tools>();
        if self.account.is_none() || self.busy || ui.get_working() {
            return;
        }
        if !ui.get_shown() {
            self.show_tools(app, Tool::Cloud);
        }
        if ui.get_page() != Tool::Cloud {
            return;
        }
        let seq = self.manager.sequence;
        ui.set_working(true);
        self.background(move |_| {
            let paths = paths.unwrap_or_else(|| {
                rfd::FileDialog::new()
                    .add_filter("BitTorrent", &["torrent"])
                    .pick_files()
                    .unwrap_or_default()
            });
            let result = paths.iter().map(|p| crate::torrent::read(p)).collect();
            Event::Manage(Update::Extra(Reply::Torrents(seq, result)))
        });
    }

    pub(in crate::workspace) fn recent(&mut self, app: &Workspace, index: i32) {
        if let Some(entry) = self.library.recent.get(index as usize).cloned() {
            app.global::<Tools>()
                .set_save_to(entry.display_name().into());
            self.manager.target = Some(entry);
        }
    }

    pub(super) fn extra_page(&mut self, app: &Workspace, page: Tool, append: bool, cursor: String) {
        let ui = app.global::<Tools>();
        let seq = self.manager.sequence;
        match page {
            Tool::Watched => {
                let rows = self
                    .library
                    .watching
                    .iter()
                    .map(|s| {
                        row(
                            s.entry.id.clone(),
                            s.entry.name.clone(),
                            tr!("{} of {}", text_time(s.position), text_time(s.duration)),
                            tr!("Continue"),
                            s.position / s.duration,
                        )
                    })
                    .collect::<Vec<_>>();
                self.manager.rows = rows.clone();
                ui.set_rows(model(rows));
                ui.set_loading(false);
            }
            Tool::TaskDetail => {
                let Some(record) = self.manager.record.as_ref() else {
                    ui.set_loading(false);
                    return;
                };
                let id = record.id.to_string();
                ui.set_task_complete(false);
                self.background(move |cloud| {
                    Event::Manage(Update::Extra(Reply::Detail(seq, cloud.task(&id))))
                });
            }
            Tool::SharedFiles => {
                self.share_summary(&ui);
                let path = &self.manager.extra.path;
                ui.set_can_up(!path.is_empty());
                ui.set_subject(
                    path.last()
                        .map(|p| p.1.as_str())
                        .unwrap_or(tr!("Shared files"))
                        .into(),
                );
                let parent = path.last().map(|p| p.0.clone()).unwrap_or_default();
                let link = ui.get_value().to_string();
                let password = ui.get_password().to_string();
                self.background(move |cloud| {
                    Event::Manage(Update::Records(
                        seq,
                        append,
                        cloud.share_entries(&link, &password, &parent, &cursor),
                    ))
                });
            }
            Tool::Restored => {
                self.background(move |cloud| {
                    Event::Manage(Update::Records(seq, append, cloud.restore_history(&cursor)))
                });
            }
            _ => ui.set_loading(false),
        }
    }

    pub(super) fn save_selected(&mut self, app: &Workspace) {
        let ui = app.global::<Tools>();
        let ids = self
            .manager
            .extra
            .picked
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        if ids.is_empty() {
            ui.set_error(tr!("Select files or folders to save.").into());
            return;
        }
        let link = ui.get_value().to_string();
        let password = ui.get_password().to_string();
        let parent = self
            .manager
            .target
            .as_ref()
            .map(|t| t.id.clone())
            .unwrap_or_default();
        ui.set_working(true);
        self.background(move |cloud| {
            Event::Manage(Update::Done(
                Tool::SaveShare,
                cloud.restore_selected(&link, &password, &parent, &ids),
            ))
        });
    }

    fn share_summary(&self, ui: &Tools) {
        ui.set_pick_count(self.manager.extra.picked.len() as i32);
        ui.set_action(tr!("Save selected ({})", self.manager.extra.picked.len()).into());
    }
    pub(in crate::workspace) fn toggle_shared(&mut self, app: &Workspace, id: String) {
        let ui = app.global::<Tools>();
        if ui.get_page() != Tool::SharedFiles || ui.get_working() {
            return;
        }
        if let Some(row) = self.manager.rows.iter_mut().find(|r| r.id == id) {
            if !self.manager.extra.picked.remove(&id) {
                self.manager.extra.picked.insert(id);
                row.checked = true;
            } else {
                row.checked = false;
            }
            self.share_summary(&ui);
            ui.set_rows(model(self.manager.rows.clone()));
        }
    }
    pub(in crate::workspace) fn extra_action(&mut self, app: &Workspace, id: &str) {
        let ui = app.global::<Tools>();
        if ui.get_working() {
            return;
        }
        match ui.get_page() {
            Tool::Tasks => {
                self.manager.record = self.manager.rows.iter().find(|r| r.id == id).cloned();
                if self.manager.record.is_some() {
                    self.show_tools(app, Tool::TaskDetail);
                }
            }
            Tool::Watched => {
                self.forget_current(id);
                if id.is_empty() {
                    self.library.watching.clear();
                } else {
                    self.library.watching.retain(|s| s.entry.id != id);
                }
                self.library.changed();
                self.save_library(app, true);
                self.refresh_tools(app, false);
            }
            Tool::TaskDetail => {
                if let Some(task) = self.manager.extra.task.clone() {
                    self.launch_result(app, task, id == "folder");
                }
            }
            _ => {}
        }
    }

    pub(super) fn choose_extra(&mut self, app: &Workspace, page: Tool, row: ToolRow) {
        match page {
            Tool::SharedFiles => {
                self.manager
                    .extra
                    .path
                    .push((row.id.to_string(), row.title.to_string()));
                self.enter_tool(app, Tool::SharedFiles);
            }
            Tool::Watched => {
                let id = row.id.to_string();
                if let Some(item) = self.gallery.entries.iter().find(|e| e.id == id).cloned() {
                    self.close_tools(app, false);
                    self.open_inline(app, item);
                } else {
                    let seq = self.manager.sequence;
                    app.global::<Tools>().set_working(true);
                    self.background(move |cloud| {
                        Event::Manage(Update::Extra(Reply::Continue(seq, cloud.entry(&id))))
                    });
                }
            }
            _ => {}
        }
    }

    pub(in crate::workspace) fn open_notice(&mut self, app: &Workspace) {
        if self.busy {
            return;
        }
        if let Some((task, folder)) = self.manager.extra.notice.take() {
            app.set_notice("".into());
            if let Some(folder) = folder {
                self.manager
                    .extra
                    .destinations
                    .insert(task.id.clone(), folder);
            }
            self.launch_result(app, task, false);
        }
    }

    fn launch_result(&mut self, app: &Workspace, task: Task, folder: bool) {
        if !task.success() {
            return;
        }
        let destination = self.manager.extra.destinations.get(&task.id).cloned();
        self.close_tools(app, false);
        if (folder || task.file_id.is_empty())
            && let Some(entry) = destination
        {
            self.visit_shortcut(app, entry);
            return;
        }
        if task.file_id.is_empty() {
            self.notice(
                app,
                tr!("PikPak did not return a file. Refresh the destination folder.").into(),
            );
            return;
        }
        let generation = self.thumbnails.generation();
        self.background(move |cloud| {
            let result = if folder {
                cloud.parent_entry(&task.file_id)
            } else {
                cloud.entry(&task.file_id)
            };
            Event::Manage(Update::Extra(Reply::Open(generation, result, folder)))
        });
    }

    pub(in crate::workspace) fn watch_tasks(&mut self, app: &Workspace) {
        let now = Instant::now();
        if !self.manager.extra.active
            && !self.library.watches.is_empty()
            && self.manager.extra.next.is_none_or(|due| now >= due)
            && self.account.is_some()
        {
            let id = self.library.watches.front().unwrap().id.clone();
            let generation = self.thumbnails.generation();
            self.manager.extra.active = true;
            self.background(move |cloud| {
                Event::Manage(Update::Extra(Reply::Progress(
                    generation,
                    id.clone(),
                    cloud.task(&id),
                )))
            });
        }
        if !app.get_modal_open()
            && app.get_notice().is_empty()
            && let Some((task, folder)) = self.manager.extra.ready.pop_front()
        {
            let message = if task.success() {
                tr!("Download complete · {}", task.name)
            } else {
                tr!("Download failed · {}  {}", task.name, task.message)
            };
            self.notice(app, message);
            if task.success() {
                app.set_notice_action(
                    if task.file_id.is_empty() {
                        tr!("Open folder")
                    } else {
                        tr!("Open")
                    }
                    .into(),
                );
                self.manager.extra.notice = Some((task, folder));
            }
        }
    }

    pub(super) fn receive_extra(&mut self, app: &Workspace, reply: Reply) {
        let ui = app.global::<Tools>();
        let seq = self.manager.sequence;
        match reply {
            Reply::Torrents(token, result) if token == seq => {
                ui.set_working(false);
                match result {
                    Ok(links) if !links.is_empty() => {
                        let value = ui.get_value().to_string();
                        ui.set_value(
                            value
                                .trim()
                                .lines()
                                .chain(links.iter().map(String::as_str))
                                .collect::<Vec<_>>()
                                .join("\n")
                                .into(),
                        );
                        ui.set_error("".into());
                        ui.set_note(tr!("Converted locally to Magnet. Review the links and trackers before sending to PikPak.").into());
                    }
                    Err(e) => error_message(&ui, e),
                    _ => {}
                }
            }
            Reply::Added(batch) => {
                ui.set_working(false);
                let folder = self.manager.target.clone().unwrap_or_else(Entry::root);
                let group = if batch.ids.len() > 1 {
                    batch.ids[0].clone()
                } else {
                    String::new()
                };
                for id in batch.ids {
                    if !self.library.watches.iter().any(|w| w.id == id) {
                        self.manager
                            .extra
                            .destinations
                            .insert(id.clone(), folder.clone());
                        self.library.watches.push_back(Watch {
                            id,
                            destination: folder.clone(),
                            group: group.clone(),
                            saved: 0,
                            failed: 0,
                            missed: 0,
                        });
                    }
                }
                if batch.accepted > 0 {
                    self.library.destination(folder, app);
                    self.save_library(app, true);
                    self.manager.extra.next = Some(Instant::now() + Duration::from_secs(3));
                }
                if let Some(error) = batch.error {
                    ui.set_value(batch.failed.join("\n").into());
                    ui.set_note(
                        tr!(
                            "{} added. {} left for review. Only these lines will be retried.",
                            batch.accepted,
                            batch.failed.len()
                        )
                        .into(),
                    );
                    error_message(&ui, error);
                } else {
                    self.close_tools(app, false);
                    self.notice(
                        app,
                        if batch.accepted == 1 {
                            tr!("Cloud download added.").into()
                        } else {
                            tr!("{} cloud downloads added.", batch.accepted)
                        },
                    );
                }
            }
            Reply::Continue(token, result) if token == seq => {
                ui.set_working(false);
                match result {
                    Ok(entry) => {
                        self.close_tools(app, false);
                        self.open_inline(app, entry);
                    }
                    Err(e) => error_message(&ui, e),
                }
            }
            Reply::Open(generation, result, folder)
                if generation == self.thumbnails.generation() =>
            {
                match result {
                    Ok(entry) if folder || entry.kind == Kind::Folder => {
                        self.visit_shortcut(app, entry)
                    }
                    Ok(entry) if entry.kind == Kind::File => {
                        self.select(app, Some(entry));
                        app.set_show_player(false);
                        app.set_show_detail(true);
                        app.set_compact_detail(true);
                    }
                    Ok(entry) => self.open_inline(app, entry),
                    Err(e) => self.notice(app, e.to_string()),
                }
            }
            Reply::Detail(token, result) if token == seq => {
                ui.set_loading(false);
                match result {
                    Ok(task) => {
                        let status = crate::i18n::service_label(&task.status);
                        ui.set_subject(format!("{} · {}", status, task.name).into());
                        ui.set_note(task.message.as_str().into());
                        ui.set_task_complete(task.success());
                        let rows = task
                            .subtasks
                            .iter()
                            .enumerate()
                            .map(|(i, (name, status, progress))| {
                                row(
                                    i.to_string(),
                                    name.clone(),
                                    crate::i18n::service_label(status).into(),
                                    "",
                                    *progress,
                                )
                            })
                            .collect::<Vec<_>>();
                        let rows = if rows.is_empty() {
                            vec![row(
                                task.id.clone(),
                                task.name.clone(),
                                status.to_owned(),
                                "",
                                task.progress,
                            )]
                        } else {
                            rows
                        };
                        ui.set_rows(model(rows));
                        self.manager.extra.task = Some(task);
                    }
                    Err(e) => error_message(&ui, e),
                }
            }
            Reply::Progress(generation, id, result)
                if generation == self.thumbnails.generation() =>
            {
                self.manager.extra.active = false;
                self.manager.extra.next = Some(
                    Instant::now()
                        + Duration::from_secs(if self.library.watches.len() > 1 { 2 } else { 7 }),
                );
                if let Some(index) = self.library.watches.iter().position(|w| w.id == id) {
                    let mut watch = self.library.watches.remove(index).unwrap();
                    if result.is_err() {
                        watch.missed = watch.missed.saturating_add(1);
                        if watch.missed >= 5 {
                            self.notice(
                                app,
                                tr!("Task status unavailable. Open Downloads to check it.").into(),
                            );
                            self.library.changed();
                            return;
                        }
                        self.manager.extra.next = Some(Instant::now() + Duration::from_secs(15));
                    } else {
                        watch.missed = 0;
                    }
                    if let Ok(task) = result
                        && (task.success() || task.failed())
                    {
                        self.library.changed();
                        let Some(task) = watch.finish(task, &mut self.library.watches) else {
                            return;
                        };
                        let success = task.success();
                        self.manager
                            .extra
                            .ready
                            .push_back((task, Some(watch.destination)));
                        self.library.changed();
                        if cfg!(target_os = "linux")
                            && std::env::var_os("PIKPAK_MEDIA_CLI").is_none()
                        {
                            std::thread::spawn(move || {
                                let _ = std::process::Command::new("notify-send")
                                    .args([
                                        "-a",
                                        "PikPak Rust",
                                        if success {
                                            tr!("PikPak download complete")
                                        } else {
                                            tr!("PikPak download failed")
                                        },
                                    ])
                                    .status();
                            });
                        }
                    } else {
                        self.library.watches.push_back(watch);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_completion_has_one_summary_and_opens_the_folder() {
        let watch = Watch {
            id: "a".into(),
            destination: Entry::root(),
            group: "batch".into(),
            saved: 0,
            failed: 0,
            missed: 0,
        };
        let mut pending = VecDeque::from([watch.clone()]);
        assert!(
            watch
                .finish(
                    Task {
                        status: "Complete".into(),
                        ..Default::default()
                    },
                    &mut pending
                )
                .is_none()
        );
        let summary = pending
            .pop_front()
            .unwrap()
            .finish(
                Task {
                    status: "Failed".into(),
                    ..Default::default()
                },
                &mut pending,
            )
            .unwrap();
        assert_eq!(summary.name, "1 saved · 1 failed");
        assert!(summary.file_id.is_empty() && summary.success());
    }
}
