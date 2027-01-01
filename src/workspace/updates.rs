use super::*;
use anyhow::ensure;
use semver::Version;
use std::io::Read;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

mod install;
mod package;
#[cfg(any(windows, test))]
mod portable;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const METADATA: &str = "https://angusleung200.github.io/pikpak-rust/latest.json";

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub(super) disabled: bool,
    checked: u64,
    latest: String,
}

#[derive(Default)]
pub(super) struct Session {
    generation: u64,
    cancel: Option<Arc<AtomicBool>>,
    ready: Option<Arc<package::Verified>>,
    opening: bool,
    install_after_download: bool,
    pub(super) restart: Option<install::Restart>,
}

impl Session {
    pub(super) fn busy(&self) -> bool {
        self.cancel.is_some() || self.opening
    }

    fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
            self.generation += 1;
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(super) enum Message {
    Progress(u64, u64, u64),
    Downloaded(u64, Result<package::Verified>),
    Installed(Result<install::Restart, install::Failure>),
    FolderError,
}

impl Preferences {
    fn due(&self, now: u64) -> bool {
        !self.disabled && (self.checked == 0 || now < self.checked || now - self.checked >= 86400)
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn stable(text: &str) -> Result<Version> {
    let version = Version::parse(text)?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        "Expected a stable release"
    );
    Ok(version)
}

fn read_version(input: impl Read) -> Result<Version> {
    #[derive(serde::Deserialize)]
    struct Release {
        version: String,
    }

    let mut body = Vec::new();
    input.take(1025).read_to_end(&mut body)?;
    ensure!(body.len() <= 1024, "Version response too large");
    stable(&serde_json::from_slice::<Release>(&body)?.version)
}

fn newer(latest: &Version) -> bool {
    latest > &Version::parse(CURRENT).expect("Cargo package version")
}

pub(super) fn platform_hint() -> String {
    let system = if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Ubuntu 24.04"
    };
    let cpu = if cfg!(target_arch = "aarch64") {
        "ARM64"
    } else {
        "x64"
    };
    tr!("{} · {} · Saves to Downloads", system, cpu)
}

pub(super) fn install_hint() -> &'static str {
    if cfg!(target_os = "linux") {
        tr!("The app will restart after verification. Ubuntu may ask for administrator approval.")
    } else if cfg!(target_os = "macos") {
        tr!("The app will restart after verification. Run it from a writable Applications folder.")
    } else {
        tr!("The app will restart in the same folder after verification. Close other copies first.")
    }
}

fn show_version(app: &Workspace, version: &Version) {
    if newer(version) {
        app.set_available_version(version.to_string().into());
        app.set_update_status(platform_hint().into());
    } else {
        app.set_available_version("".into());
        app.set_update_status(tr!("You have the latest version.").into());
    }
}

impl Controller {
    pub(super) fn init_updates(&self, app: &Workspace) {
        app.set_app_version(CURRENT.into());
        app.set_install_hint(install_hint().into());
        let prefs = &self.settings.updates;
        app.set_auto_updates(!prefs.disabled);
        if !prefs.disabled
            && let Ok(version) = stable(&prefs.latest)
        {
            show_version(app, &version);
        }
        if prefs.due(now()) {
            self.check_updates(app);
        }
    }

    pub(super) fn check_updates(&self, app: &Workspace) {
        if app.get_checking_updates() || self.updater.busy() {
            return;
        }
        app.set_checking_updates(true);
        app.set_update_status(tr!("Checking for updates…").into());
        let http = self.http.clone();
        let output = self.output.clone();
        thread::spawn(move || {
            // Only fetch this public, static file. Never send a CLI profile or open a URL from JSON.
            let result = (|| {
                let response = http.get(METADATA).send()?.error_for_status()?;
                read_version(response)
            })();
            let _ = output.send(Event::Version(result));
        });
    }

    pub(super) fn finish_update_check(&mut self, app: &Workspace, result: Result<Version>) {
        app.set_checking_updates(false);
        self.settings.updates.checked = now();
        match result {
            Ok(version) => {
                if self.settings.updates.latest != version.to_string() {
                    self.updater.ready = None;
                    app.set_update_ready(false);
                }
                self.settings.updates.latest = version.to_string();
                show_version(app, &version);
            }
            Err(_) => {
                app.set_update_status(tr!("Could not check for updates. Try again later.").into())
            }
        }
        self.save_settings(app);
    }

    pub(super) fn open_update(&self, app: &Workspace) {
        if let Ok(version) = stable(&app.get_available_version())
            && newer(&version)
        {
            self.open_browser(format!(
                "https://github.com/angusleung200/pikpak-rust/releases/tag/v{version}"
            ));
        }
    }

    pub(super) fn download_update(&mut self, app: &Workspace, restart: bool) {
        let Ok(version) = stable(&app.get_available_version()) else {
            return;
        };
        if !newer(&version) || app.get_checking_updates() || self.updater.busy() {
            return;
        }
        self.updater.install_after_download = restart;
        app.set_restart_planned(restart);
        self.updater.generation += 1;
        let id = self.updater.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        self.updater.cancel = Some(cancel.clone());
        self.updater.ready = None;
        app.set_update_ready(false);
        app.set_downloading_update(true);
        app.set_update_progress(0.);
        app.set_update_status(tr!("Preparing download…").into());
        let tx = self.output.clone();
        thread::spawn(move || {
            let result = package::download(&version, &cancel, |done, total| {
                let _ = tx.send(Event::Update(Message::Progress(id, done, total)));
            });
            let _ = tx.send(Event::Update(Message::Downloaded(id, result)));
        });
    }

    pub(super) fn cancel_update(&mut self, app: &Workspace) {
        if self.updater.cancel.is_some() {
            self.updater.cancel();
            app.set_downloading_update(false);
            app.set_update_status(tr!("Download cancelled. You can try again.").into());
        }
    }

    pub(super) fn show_update_folder(&self) {
        if let Some(update) = self.updater.ready.clone() {
            let tx = self.output.clone();
            thread::spawn(move || {
                if package::open_local(update.folder()).is_err() {
                    let _ = tx.send(Event::Update(Message::FolderError));
                }
            });
        }
    }

    pub(super) fn install_update(&mut self, app: &Workspace) {
        let Some(update) = self.updater.ready.clone() else {
            return;
        };
        if self.updater.busy() || app.get_checking_updates() {
            return;
        }
        if self.busy
            || self.transfers.has_unfinished()
            || app.global::<Tools>().get_working()
            || app.global::<crate::RenameTools>().get_working()
        {
            app.set_update_status(tr!("Finish or cancel pending work before updating.").into());
            return;
        }
        app.invoke_show_updates();
        self.updater.opening = true;
        app.set_opening_update(true);
        app.set_update_status(tr!("Verifying and installing the update…").into());
        let tx = self.output.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Update(Message::Installed(install::install(&update))));
        });
    }

    pub(super) fn handle_update(&mut self, app: &Workspace, event: Message) {
        match event {
            Message::Progress(id, done, total) if self.updater.generation == id => {
                app.set_update_progress(done as f32 / total as f32);
                app.set_update_status(
                    tr!(
                        "{:.1} of {:.1} MB  ·  {}%",
                        done as f64 / 1e6,
                        total as f64 / 1e6,
                        done * 100 / total
                    )
                    .into(),
                );
            }
            Message::Downloaded(id, result) if self.updater.generation == id => {
                self.updater.cancel = None;
                app.set_downloading_update(false);
                match result {
                    Ok(update) => {
                        self.updater.ready = Some(Arc::new(update));
                        app.set_update_ready(true);
                        app.set_update_status(tr!("Saved to Downloads. SHA-256 verified.").into());
                        if self.updater.install_after_download {
                            self.install_update(app);
                        }
                    }
                    Err(_) => app.set_update_status(tr!("Could not download or verify this update. Check for updates and try again.").into()),
                }
            }
            Message::Installed(result) => {
                self.updater.opening = false;
                app.set_opening_update(false);
                match result {
                    Ok(restart) => {
                        self.updater.restart = Some(restart);
                        app.set_update_status(tr!("Restarting PikPak Rust…").into());
                        self.request_quit(app);
                    }
                    Err(install::Failure::Changed) => {
                        self.updater.ready = None;
                        app.set_update_ready(false);
                        app.set_update_status(
                            tr!("The downloaded file is missing or changed. Download it again.")
                                .into(),
                        );
                    }
                    #[cfg(target_os = "linux")]
                    Err(install::Failure::Cancelled) => {
                        app.set_update_status(
                            tr!("Administrator approval was cancelled or unavailable. You can retry.")
                                .into(),
                        );
                    }
                    Err(install::Failure::Install) => {
                        app.set_update_status(
                            tr!("Update failed. Check the installation folder and permissions, or use Show in folder.")
                                .into(),
                        );
                    }
                }
            }
            Message::FolderError => app.set_update_status(tr!("Could not open Downloads.").into()),
            _ => {} // Ignore late results after cancellation.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_invalidates_pending_progress_and_results() {
        let flag = Arc::new(AtomicBool::new(false));
        let mut session = Session {
            generation: 7,
            cancel: Some(flag.clone()),
            ready: None,
            opening: false,
            install_after_download: false,
            restart: None,
        };
        assert!(session.busy());
        session.cancel();
        assert!(flag.load(Ordering::Relaxed));
        assert!(!session.busy());
        assert_ne!(session.generation, 7);
    }

    #[test]
    fn only_stable_numeric_versions_are_accepted() {
        assert_eq!(
            read_version(br#"{"version":"0.13.0"}"#.as_slice()).unwrap(),
            Version::new(0, 13, 0)
        );
        assert!(!newer(&stable(CURRENT).unwrap()));
        assert!(newer(&Version::new(1, 100, 0)));
        assert!(!newer(&Version::new(0, 9, 99)));
        for version in [
            "0.14.0-beta",
            "1.0.0+test",
            "1.0.0/other",
            "https://example.invalid",
            "latest",
        ] {
            assert!(stable(version).is_err());
        }
        assert!(read_version(&[b' '; 1025][..]).is_err());
        assert!(read_version(br#"{"version":42}"#.as_slice()).is_err());
    }

    #[test]
    fn startup_checks_respect_the_interval_and_opt_out() {
        let mut prefs = Preferences::default();
        assert!(prefs.due(100));
        prefs.checked = 100;
        assert!(!prefs.due(86499));
        assert!(prefs.due(86500));
        assert!(prefs.due(50));
        prefs.disabled = true;
        assert!(!prefs.due(99999));
    }
}
