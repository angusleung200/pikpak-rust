use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Filters {
    pub local: bool,
    pub kind: i32,
    pub minutes: i32,
    pub height: i32,
    pub extension: String,
}

impl Filters {
    pub fn read(app: &Workspace) -> Self {
        Self {
            local: app.get_scope_local(),
            kind: app.get_filter_kind(),
            minutes: app.get_filter_minutes(),
            height: app.get_filter_height(),
            extension: app
                .get_extension()
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase(),
        }
    }
    pub fn apply(&self, app: &Workspace) {
        app.set_scope_local(self.local);
        app.set_filter_kind(self.kind);
        app.set_filter_minutes(self.minutes);
        app.set_filter_height(self.height);
        app.set_extension(self.extension.as_str().into());
    }
    pub fn active(&self) -> bool {
        self.kind != 0 || self.minutes != 0 || self.height != 0 || !self.extension.is_empty()
    }
    pub fn matches(&self, entry: &Entry) -> bool {
        let kind = match self.kind {
            1 => entry.kind == Kind::Video,
            2 => entry.kind == Kind::Audio,
            3 => entry.kind == Kind::Image,
            4 => entry.kind == Kind::Folder,
            5 => entry.kind != Kind::Folder,
            _ => true,
        };
        let time = [0, 5, 20, 60, 120]
            .get(self.minutes as usize)
            .copied()
            .unwrap_or(0);
        let height = [0, 480, 720, 1080, 2160]
            .get(self.height as usize)
            .copied()
            .unwrap_or(0);
        kind && entry.seconds >= time * 60
            && entry.height >= height
            && (self.extension.is_empty()
                || (entry.kind != Kind::Folder
                    && Path::new(&entry.name)
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| {
                            self.extension
                                .split([',', ' '])
                                .any(|ext| s.eq_ignore_ascii_case(ext.trim_start_matches('.')))
                        })))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Saved {
    pub entry: Entry,
    pub position: f32,
    pub duration: f32,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Library {
    pub watching: Vec<Saved>,
    pub pins: Vec<Entry>,
    pub tab_pins: Vec<Entry>,
    pub recent: Vec<Entry>,
    pub watches: VecDeque<manage::extras::Watch>,
    pub speed: i32,
    pub mode: i32,
    pub fit: i32,
    pub preview_mode: i32,
    pub adaptive: bool,
    #[serde(skip)]
    path: PathBuf,
    #[serde(skip)]
    dirty: Option<Instant>,
}

impl Library {
    pub fn load(profile: &Path, account: &str) -> Self {
        let path = profile.join(format!(
            "library-{:x}.json",
            Sha256::digest(account.as_bytes())
        ));
        let mut data: Self = std::fs::read(&path)
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        data.path = path;
        data.speed = data.speed.clamp(0, 5);
        data.mode = data.mode.clamp(0, 3);
        data.fit = data.fit.clamp(0, 2);
        data.preview_mode = data.preview_mode.clamp(0, 2);
        data
    }
    pub fn changed(&mut self) {
        self.dirty.get_or_insert_with(Instant::now);
    }
    pub fn save(&mut self, force: bool) -> Result<()> {
        if self.path.as_os_str().is_empty()
            || !self
                .dirty
                .is_some_and(|t| force || t.elapsed() >= Duration::from_secs(3))
        {
            return Ok(());
        }
        self.dirty = None;
        let path = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let mut out = crate::platform::private_output().open(&path)?;
        out.write_all(&serde_json::to_vec(self)?)?;
        drop(out);
        std::fs::rename(path, &self.path)?;
        Ok(())
    }

    pub fn position(&self, item: &Entry) -> Option<f32> {
        self.watching
            .iter()
            .find(|s| s.entry.id == item.id && s.entry.revision == item.revision)
            .map(|s| s.position)
    }
    pub fn remember(&mut self, item: &Entry, position: f32, duration: f32, finished: bool) {
        if !matches!(item.kind, Kind::Video | Kind::Audio)
            || duration <= 0.
            || !position.is_finite()
        {
            return;
        }
        if !finished && position < 1.0 {
            return;
        }
        let keep = !finished && position < duration - (duration * 0.04).min(12.);
        let old = self.watching.len();
        self.watching.retain(|s| s.entry.id != item.id);
        if keep {
            self.watching.insert(
                0,
                Saved {
                    entry: item.clone(),
                    position,
                    duration,
                },
            );
            self.watching.truncate(100);
        }
        if keep || old != self.watching.len() {
            self.changed();
        }
    }

    pub fn shortcuts(&self, app: &Workspace) {
        app.set_pins(model(
            self.pins
                .iter()
                .map(|entry| PathPart {
                    id: entry.id.as_str().into(),
                    title: entry.name.as_str().into(),
                })
                .collect(),
        ));
        let mut choices = vec![SharedString::from(tr!("Recent destinations"))];
        choices.extend(
            self.recent
                .iter()
                .map(|e| SharedString::from(e.display_name())),
        );
        app.global::<Tools>().set_recent(model(choices));
        app.set_is_pinned(
            self.pins
                .iter()
                .any(|p| p.id == app.get_selected_id().as_str()),
        );
    }
    pub fn destination(&mut self, entry: Entry, app: &Workspace) {
        self.recent.retain(|r| r.id != entry.id);
        self.recent.insert(0, entry);
        self.recent.truncate(6);
        self.changed();
        self.shortcuts(app);
    }
}

impl Controller {
    pub(super) fn load_library(&mut self, app: &Workspace) {
        if let Some(id) = &self.account {
            self.library = Library::load(&self.cloud.profile, id);
            self.library.shortcuts(app);
            self.catalog.restore(app, &self.cloud.profile, id);
            self.restore_pinned_tabs(app);
        }
    }
    pub(super) fn save_library(&mut self, app: &Workspace, force: bool) {
        if self.library.save(force).is_err() {
            self.notice(
                app,
                tr!("Could not save playback history and shortcuts.").into(),
            );
        }
    }
    pub(super) fn toggle_pin(&mut self, app: &Workspace, id: &str) {
        if let Some(pos) = self.library.pins.iter().position(|item| item.id == id) {
            self.library.pins.remove(pos);
        } else if let Some(entry) = self
            .lookup(id)
            .filter(|e| e.kind == Kind::Folder && !e.id.is_empty())
        {
            self.library.pins.push(entry);
        } else {
            return;
        }
        self.library.changed();
        self.library.shortcuts(app);
        self.save_library(app, true);
    }
    pub(super) fn visit_shortcut(&mut self, app: &Workspace, item: Entry) {
        let id = item.id.clone();
        self.folders
            .entry(id.clone())
            .or_insert_with(|| Folder::new(item, None));
        self.navigate(app, id);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_combine_type_duration_resolution_and_extensions() {
        let filter = Filters {
            kind: 1,
            height: 2,
            minutes: 1,
            extension: "mov, mkv".into(),
            ..Default::default()
        };
        let mut item = Entry {
            kind: Kind::Video,
            seconds: 300,
            height: 720,
            name: "a.MKV".into(),
            ..Entry::root()
        };
        assert!(filter.matches(&item));
        item.height = 0;
        assert!(!filter.matches(&item));
        item.height = 1080;
        item.seconds = 12;
        assert!(!filter.matches(&item));
    }
    #[test]
    fn timeline_preferences_default_to_preloading_and_stay_with_the_account() {
        let profile = tempfile::tempdir().unwrap();
        let mut library = Library::load(profile.path(), "first");
        std::fs::write(&library.path, r#"{"speed":1}"#).unwrap();
        library = Library::load(profile.path(), "first");
        assert_eq!((library.speed, library.preview_mode), (1, 0));
        library.preview_mode = 2;
        library.changed();
        library.save(true).unwrap();
        assert_eq!(Library::load(profile.path(), "first").preview_mode, 2);
        assert_eq!(Library::load(profile.path(), "second").preview_mode, 0);
    }

    #[test]
    fn resume_data_is_isolated_and_revision_specific() {
        let path = std::env::temp_dir().join(format!("pikpak-library-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let mut library = Library::load(&path, "a");
        let mut item = Entry {
            kind: Kind::Video,
            id: "x".into(),
            revision: "1".into(),
            ..Entry::root()
        };
        library.remember(&item, 56., 120., false);
        library.save(true).unwrap();
        assert_eq!(Library::load(&path, "a").position(&item), Some(56.));
        assert!(Library::load(&path, "b").position(&item).is_none());
        item.revision = "2".into();
        assert!(library.position(&item).is_none());
        library.remember(&item, 120., 120., true);
        assert!(library.watching.is_empty());
        std::fs::remove_file(library.path).unwrap();
        std::fs::remove_dir(path).unwrap();
    }
}
