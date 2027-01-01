use super::{Controller, model};
use crate::cloud::{Cloud, Entry, Kind};
use crate::operations::Action;
use crate::{RenameRow, RenameTools, Workspace};
use anyhow::{Result, bail, ensure};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Weak;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;

#[derive(Default)]
pub(super) struct RenameState {
    entries: Vec<Entry>,
    folder: String,
    listing: Option<Vec<Entry>>,
    plan: Vec<(Entry, String)>,
    completed: HashSet<String>,
    incoming: Option<mpsc::Receiver<Reply>>,
    cancel: Arc<AtomicBool>,
}

enum Reply {
    Listed(Result<Vec<Entry>>),
    Done(Vec<(Entry, String)>, Result<()>),
}

#[derive(Default)]
struct Rules {
    find: String,
    replace: String,
    prefix: String,
    suffix: String,
    number: Option<(u64, usize)>,
    preserve: bool,
}

impl Rules {
    fn read(ui: &RenameTools) -> Result<Self> {
        let number = if ui.get_numbered() {
            let start = ui
                .get_start()
                .parse::<u64>()
                .map_err(|_| anyhow::anyhow!(tr!("Enter a nonnegative starting number.")))?;
            let padding = ui
                .get_padding()
                .parse::<usize>()
                .map_err(|_| anyhow::anyhow!(tr!("Padding must be between 1 and 12.")))?;
            ensure!(
                (1..=12).contains(&padding),
                tr!("Padding must be between 1 and 12.")
            );
            Some((start, padding))
        } else {
            None
        };
        Ok(Self {
            find: ui.get_find().into(),
            replace: ui.get_replacement().into(),
            prefix: ui.get_prefix().into(),
            suffix: ui.get_suffix().into(),
            number,
            preserve: ui.get_preserve(),
        })
    }

    fn name(&self, entry: &Entry, index: usize) -> Result<String> {
        let (stem, extension) = if self.preserve && entry.kind != Kind::Folder {
            entry
                .name
                .rsplit_once('.')
                .filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty())
                .map(|(stem, _)| (stem, &entry.name[stem.len()..]))
                .unwrap_or((&entry.name, ""))
        } else {
            (entry.name.as_str(), "")
        };
        let stem = if self.find.is_empty() {
            stem.to_string()
        } else {
            stem.replace(&self.find, &self.replace)
        };
        let number = match self.number {
            Some((start, width)) => format!(
                "{:0width$}",
                start
                    .checked_add(index as u64)
                    .ok_or_else(|| anyhow::anyhow!(tr!("Number sequence is too large.")))?
            ),
            None => String::new(),
        };
        let name = format!("{}{stem}{}{number}{extension}", self.prefix, self.suffix);
        ensure!(
            !name.trim().is_empty()
                && name.len() <= 255
                && name != "."
                && name != ".."
                && !name.contains(['/', '\\'])
                && !name.chars().any(char::is_control),
            tr!("Names must be 1–255 bytes without slashes or control characters.")
        );
        Ok(name)
    }
}

fn validate(plan: &[(Entry, String)], listing: &[Entry]) -> Result<()> {
    let mut targets = HashSet::new();
    let current: HashMap<_, _> = listing
        .iter()
        .map(|e| (e.id.as_str(), e.name.as_str()))
        .collect();
    let mut existing = HashMap::new();
    for entry in listing {
        existing
            .entry(entry.name.to_lowercase())
            .and_modify(|id| *id = None)
            .or_insert(Some(entry.id.as_str()));
    }
    for (entry, name) in plan {
        ensure!(
            current.get(entry.id.as_str()) == Some(&entry.name.as_str()),
            tr!("An item changed or left this folder. Close and reopen batch rename.")
        );
        ensure!(
            targets.insert(name.to_lowercase()),
            tr!("Two items would have the same name.")
        );
        ensure!(
            existing
                .get(&name.to_lowercase())
                .is_none_or(|id| *id == Some(entry.id.as_str())),
            tr!("A proposed name is already used in this folder. Rename in separate steps.")
        );
    }
    Ok(())
}

fn list_all(cloud: &Cloud, folder: &str, cancel: &AtomicBool) -> Result<Vec<Entry>> {
    let mut result = Vec::new();
    let mut cursor = String::new();
    let mut seen = HashSet::new();
    loop {
        ensure!(!cancel.load(Ordering::Relaxed), tr!("Rename canceled."));
        let page = cloud.list(folder, "", &cursor, false, 500)?;
        result.extend(page.entries);
        if page.next.is_empty() {
            return Ok(result);
        }
        ensure!(
            seen.insert(page.next.clone()),
            tr!("PikPak repeated a listing page.")
        );
        cursor = page.next;
    }
}

impl Controller {
    pub(super) fn show_rename(&mut self, app: &Workspace, entries: Vec<Entry>) {
        if app.global::<RenameTools>().get_working() && app.global::<RenameTools>().get_started() {
            return;
        }
        self.reset_rename(app);
        let ui = app.global::<RenameTools>();
        ui.set_shown(true);
        ui.set_find("".into());
        ui.set_replacement("".into());
        ui.set_prefix("".into());
        ui.set_suffix("".into());
        ui.set_numbered(false);
        ui.set_preserve(true);
        ui.set_start("1".into());
        ui.set_padding("2".into());
        ui.set_started(false);
        if !self.location.query.is_empty() || self.location.filters.active() {
            ui.set_error(
                tr!("Open the containing folder without search or filters before batch rename.")
                    .into(),
            );
            return;
        }
        if entries.len() < 2 {
            ui.set_error(tr!("Select at least two items to batch rename.").into());
            return;
        }
        self.rename.entries = entries;
        self.rename.folder = self.location.folder.clone();
        ui.set_working(true);
        ui.set_note(tr!("Checking all names in this folder…").into());
        let cloud = self.cloud.clone();
        let folder = self.rename.folder.clone();
        let cancel = self.rename.cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.rename.incoming = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(Reply::Listed(list_all(&cloud, &folder, &cancel)));
        });
    }

    pub(super) fn reset_rename(&mut self, app: &Workspace) {
        self.rename.cancel.store(true, Ordering::Relaxed);
        self.rename = RenameState::default();
        let ui = app.global::<RenameTools>();
        ui.set_shown(false);
        ui.set_working(false);
        ui.set_ready(false);
        ui.set_error("".into());
        ui.set_note("".into());
        ui.set_rows(model(Vec::new()));
    }

    fn preview_rename(&mut self, app: &Workspace) {
        let ui = app.global::<RenameTools>();
        ui.set_ready(false);
        ui.set_error("".into());
        if ui.get_started() {
            return;
        }
        let result = (|| -> Result<Vec<(Entry, String)>> {
            let rules = Rules::read(&ui)?;
            self.rename
                .entries
                .iter()
                .enumerate()
                .map(|(i, e)| Ok((e.clone(), rules.name(e, i)?)))
                .collect()
        })();
        match result {
            Ok(plan) => {
                ui.set_rows(model(
                    plan.iter()
                        .map(|(e, n)| RenameRow {
                            before: e.name.as_str().into(),
                            after: n.as_str().into(),
                            status: if e.name == *n {
                                tr!("Unchanged").into()
                            } else {
                                tr!("Ready").into()
                            },
                        })
                        .collect(),
                ));
                if let Some(listing) = &self.rename.listing {
                    match validate(&plan, listing) {
                        Ok(()) => {
                            let changes = plan.iter().filter(|(e, n)| e.name != *n).count();
                            ui.set_ready(changes > 0);
                            ui.set_note(
                                tr!("{} changes. Review the preview before renaming.", changes)
                                    .into(),
                            );
                        }
                        Err(error) => ui.set_error(error.to_string().into()),
                    }
                }
                self.rename.plan = plan;
            }
            Err(error) => {
                self.rename.plan.clear();
                ui.set_error(error.to_string().into());
            }
        }
    }

    fn submit_rename(&mut self, app: &Workspace) {
        let ui = app.global::<RenameTools>();
        if ui.get_working() || !ui.get_ready() {
            return;
        }
        let plan: Vec<_> = self
            .rename
            .plan
            .iter()
            .filter(|(e, n)| e.name != *n && !self.rename.completed.contains(&e.id))
            .cloned()
            .collect();
        if plan.is_empty() {
            return;
        }
        ui.set_started(true);
        ui.set_working(true);
        ui.set_ready(false);
        ui.set_error("".into());
        ui.set_note(tr!("Renaming…").into());
        let cloud = self.cloud.clone();
        let folder = self.rename.folder.clone();
        let cancel = self.rename.cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.rename.incoming = Some(rx);
        thread::spawn(move || {
            let mut done = Vec::new();
            let outcome = (|| -> Result<()> {
                let listing = list_all(&cloud, &folder, &cancel)?;
                validate(&plan, &listing)?;
                for (entry, name) in plan {
                    if cancel.load(Ordering::Relaxed) {
                        bail!(tr!("Rename canceled."));
                    }
                    cloud.perform(Action::Rename {
                        id: entry.id.clone(),
                        name: name.clone(),
                    })?;
                    done.push((entry, name));
                }
                Ok(())
            })();
            let _ = tx.send(Reply::Done(done, outcome));
        });
    }

    pub(super) fn poll_rename(&mut self, app: &Workspace) {
        let reply = self
            .rename
            .incoming
            .as_ref()
            .and_then(|rx| rx.try_recv().ok());
        let Some(reply) = reply else {
            return;
        };
        self.rename.incoming = None;
        let ui = app.global::<RenameTools>();
        ui.set_working(false);
        match reply {
            Reply::Listed(Ok(listing)) => {
                self.rename.listing = Some(listing);
                self.preview_rename(app);
            }
            Reply::Listed(Err(error)) => {
                ui.set_note(tr!("Close and reopen to retry the folder check.").into());
                ui.set_error(error.to_string().into());
            }
            Reply::Done(done, result) => {
                for (entry, _) in &done {
                    self.rename.completed.insert(entry.id.clone());
                }
                if !done.is_empty() {
                    self.renamed(app, &done);
                }
                ui.set_rows(model(
                    self.rename
                        .plan
                        .iter()
                        .map(|(e, n)| RenameRow {
                            before: e.name.as_str().into(),
                            after: n.as_str().into(),
                            status: if self.rename.completed.contains(&e.id) {
                                tr!("Renamed").into()
                            } else if e.name == *n {
                                tr!("Unchanged").into()
                            } else {
                                tr!("Pending").into()
                            },
                        })
                        .collect(),
                ));
                ui.set_note(
                    tr!(
                        "{} items renamed. Completed items are skipped on retry.",
                        self.rename.completed.len()
                    )
                    .into(),
                );
                if let Err(error) = result {
                    ui.set_error(tr!("{} Resolve the error, then retry. File management permission may need authorization from Account.", error).into());
                    ui.set_ready(true);
                }
            }
        }
    }

    pub(super) fn bind_rename(app: &Workspace, owner: Weak<RefCell<Controller>>) {
        let weak = app.as_weak();
        let controller = owner.clone();
        app.global::<RenameTools>().on_edited(move || {
            if let (Some(app), Some(owner)) = (weak.upgrade(), controller.upgrade()) {
                owner.borrow_mut().preview_rename(&app);
            }
        });
        let weak = app.as_weak();
        let controller = owner.clone();
        app.global::<RenameTools>().on_submit(move || {
            if let (Some(app), Some(owner)) = (weak.upgrade(), controller.upgrade()) {
                owner.borrow_mut().submit_rename(&app);
            }
        });
        let weak = app.as_weak();
        app.global::<RenameTools>().on_close(move || {
            if let (Some(app), Some(owner)) = (weak.upgrade(), owner.upgrade())
                && (!app.global::<RenameTools>().get_working()
                    || !app.global::<RenameTools>().get_started())
            {
                owner.borrow_mut().reset_rename(&app);
                app.invoke_focus_library();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(id: &str, name: &str) -> Entry {
        let mut e = Entry::root();
        e.id = id.into();
        e.name = name.into();
        e.kind = Kind::Video;
        e
    }
    #[test]
    fn transforms_stems_and_keeps_extensions() {
        let rules = Rules {
            find: "old".into(),
            replace: "new".into(),
            prefix: "P-".into(),
            suffix: "-".into(),
            preserve: true,
            number: Some((7, 3)),
        };
        assert_eq!(
            rules.name(&entry("a", "old.clip.mp4"), 1).unwrap(),
            "P-new.clip-008.mp4"
        );
        assert_eq!(
            rules.name(&entry("b", ".hidden"), 0).unwrap(),
            "P-.hidden-007"
        );
    }
    #[test]
    fn folders_keep_dots_and_invalid_names_fail() {
        let mut e = entry("a", "season.one");
        e.kind = Kind::Folder;
        assert_eq!(
            Rules {
                suffix: "!".into(),
                preserve: true,
                ..Rules::default()
            }
            .name(&e, 0)
            .unwrap(),
            "season.one!"
        );
        assert!(
            Rules {
                prefix: "/".into(),
                ..Rules::default()
            }
            .name(&e, 0)
            .is_err()
        );
        assert!(
            Rules {
                number: Some((u64::MAX, 2)),
                ..Rules::default()
            }
            .name(&e, 1)
            .is_err()
        );
    }
    #[test]
    fn rejects_existing_targets_duplicate_targets_and_stale_items() {
        let a = entry("a", "first.mp4");
        let b = entry("b", "second.mp4");
        let listing = vec![a.clone(), b.clone()];
        assert!(validate(&[(a.clone(), b.name.clone())], &listing).is_err());
        assert!(
            validate(
                &[(a.clone(), "new.mp4".into()), (b.clone(), "NEW.mp4".into())],
                &listing
            )
            .is_err()
        );
        assert!(validate(&[(a.clone(), "new.mp4".into())], &[b]).is_err());
        assert!(validate(&[(a, "new.mp4".into())], &listing).is_ok());
    }
}
