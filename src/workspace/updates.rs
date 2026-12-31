use super::*;
use anyhow::ensure;
use semver::Version;
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const METADATA: &str = "https://angusleung200.github.io/pikpak-rust/latest.json";

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub(super) disabled: bool,
    checked: u64,
    latest: String,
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

fn show_version(app: &Workspace, version: &Version) {
    if newer(version) {
        app.set_available_version(version.to_string().into());
        app.set_update_status(format!("PikPak Rust {version} is available.").into());
    } else {
        app.set_available_version("".into());
        app.set_update_status("You have the latest version.".into());
    }
}

impl Controller {
    pub(super) fn init_updates(&self, app: &Workspace) {
        app.set_app_version(CURRENT.into());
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
        if app.get_checking_updates() {
            return;
        }
        app.set_checking_updates(true);
        app.set_update_status("Checking for updates…".into());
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
                self.settings.updates.latest = version.to_string();
                show_version(app, &version);
            }
            Err(_) => app.set_update_status("Could not check for updates. Try again later.".into()),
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
