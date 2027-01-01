use super::*;
use anyhow::ensure;

pub(super) struct CheckedCli {
    cloud: Cloud,
    selected: Option<PathBuf>,
    account: Option<String>,
}

impl CheckedCli {
    fn probe(mut cloud: Cloud, selected: Option<PathBuf>) -> Result<Self> {
        if let Some(path) = &selected {
            ensure!(
                path.is_absolute()
                    && path.is_file()
                    && path
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case(if cfg!(windows) {
                            "pikpak.exe"
                        } else {
                            "pikpak"
                        })),
                tr!("Choose the official pikpak executable.")
            );
            cloud.binary = path.as_os_str().to_owned();
        }
        // An existing session is fine. Never request a new authorization here.
        let account = cloud.account()?;
        Ok(Self {
            cloud,
            selected,
            account,
        })
    }
}

impl Controller {
    pub(super) fn check_cli(&mut self, app: &Workspace, browse: bool) {
        if self.busy || self.account.is_some() {
            return;
        }
        self.busy = true;
        self.update_nav(app);
        self.background(move |cloud| {
            let (candidate, selected) = if browse {
                let Some(path) = rfd::FileDialog::new()
                    .set_title(tr!("Select the official PikPak CLI executable"))
                    .pick_file()
                else {
                    return Event::Setup(None);
                };
                (cloud, Some(path))
            } else {
                // The installer may have created the default binary since startup.
                (Cloud::new(cloud.profile, None), None)
            };
            Event::Setup(Some(CheckedCli::probe(candidate, selected)))
        });
    }

    pub(super) fn finish_setup(&mut self, app: &Workspace, result: Option<Result<CheckedCli>>) {
        self.busy = false;
        self.update_nav(app);
        if self.account.is_some() {
            return;
        }
        match result {
            None => {}
            Some(Err(error)) => {
                app.set_needs_cli(true);
                app.set_status(error.to_string().into());
            }
            Some(Ok(checked)) => {
                // The thumbnail workers own their own copy of Cloud.
                self.cloud = checked.cloud;
                self.thumbnails
                    .replace_cloud(self.cloud.clone(), self.http.clone());
                self.settings.cli_path = checked.selected;
                self.handle(app, Event::Auth(Ok(checked.account)));
                self.save_settings(app);
            }
        }
    }

    pub(super) fn open_browser(&self, url: String) {
        let output = self.output.clone();
        thread::spawn(move || {
            if gio::AppInfo::launch_default_for_uri(&url, None::<&gio::AppLaunchContext>).is_err() {
                let _ = output.send(Event::BrowserError);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_cli_is_distinct_from_a_sign_in_error() {
        let tmp = tempfile::tempdir().unwrap();
        let cloud = Cloud {
            binary: tmp.path().join("missing").into_os_string(),
            profile: tmp.path().join("profile"),
        };
        assert!(cloud.account().unwrap_err().is::<cloud::CliUnavailable>());
        assert!(CheckedCli::probe(cloud, Some(tmp.path().into())).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn checking_a_selection_only_reads_status_in_the_existing_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("directory with spaces/pikpak");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(
            std::fs::canonicalize("tests/fixtures/pikpak.sh").unwrap(),
            &path,
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("reply-auth status"),
            r#"{"logged_in":false}"#,
        )
        .unwrap();
        let profile = tmp.path().join("profile");
        let checked =
            CheckedCli::probe(Cloud::new(profile.clone(), None), Some(path.clone())).unwrap();
        assert!(checked.account.is_none());
        assert_eq!(checked.cloud.binary, path);
        assert_eq!(checked.cloud.profile, profile);
        assert_eq!(
            std::fs::read(tmp.path().join("calls")).unwrap(),
            b"auth\0status\0\xff"
        );
    }
}
