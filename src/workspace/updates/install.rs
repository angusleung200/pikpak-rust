// Only packages verified against a specific public release reach this module.
// Neither the feed nor the download path determines the installation location.
use super::package::Verified;
use anyhow::{Context, Result, ensure};
use semver::Version;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::TempDir;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(in crate::workspace) use windows::Restart;

#[derive(Debug)]
pub(in crate::workspace) enum Failure {
    Changed,
    #[cfg(target_os = "linux")]
    Cancelled,
    Install,
}

// launch.sh and the platform runtime set process-local GStreamer paths. Do
// not pass those paths to system tools or the next version's bundle check.
fn command(program: &Path) -> Command {
    let mut cmd = crate::platform::background_process(program);
    for name in [
        "LD_LIBRARY_PATH",
        "PIKPAK_GST_UBUNTU26",
        "DYLD_LIBRARY_PATH",
        "GIO_MODULE_DIR",
        "GST_REGISTRY_1_0",
        "GST_PLUGIN_SCANNER_1_0",
        "GST_PLUGIN_SYSTEM_PATH_1_0",
        "GST_PLUGIN_PATH_1_0",
    ] {
        cmd.env_remove(name);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn check(program: &Path, version: &Version) -> Result<()> {
    use std::time::Duration;
    use wait_timeout::ChildExt;
    let mut child = command(program)
        .current_dir(program.parent().context("Invalid application path")?)
        .arg("--check-update-bundle")
        .arg(version.to_string())
        .spawn()?;
    let Some(status) = child.wait_timeout(Duration::from_secs(90))? else {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("Update validation timed out");
    };
    ensure!(status.success(), "Update bundle check failed");
    Ok(())
}

pub(super) fn install(update: &Verified) -> Result<Restart, Failure> {
    let exe = std::env::current_exe().map_err(|_| Failure::Install)?;
    if crate::runtime::Bundle::cli_path().is_none() || !super::newer(&update.version) {
        return Err(Failure::Install);
    }
    let contents = update.contents().map_err(|_| Failure::Changed)?;
    #[cfg(target_os = "linux")]
    let result = linux::prepare(&exe, &update.version, &contents);
    #[cfg(target_os = "macos")]
    let result = macos::prepare(&exe, &update.version, &contents);
    #[cfg(windows)]
    let result = windows::prepare(&exe, &update.version, contents);
    result.map_err(|err| {
        #[cfg(target_os = "linux")]
        if err.is::<linux::AuthorizationDenied>() {
            return Failure::Cancelled;
        }
        let _ = err;
        Failure::Install
    })
}

#[cfg(unix)]
pub(in crate::workspace) struct Restart {
    program: PathBuf,
    backup: Option<Swap>,
}

#[cfg(unix)]
struct Swap {
    current: PathBuf,
    previous: PathBuf,
    stage: TempDir,
}

#[cfg(unix)]
fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE).map_err(Into::into)
}

#[cfg(unix)]
impl Swap {
    fn activate(stage: TempDir, incoming: PathBuf, current: &Path) -> Result<Self> {
        for path in [current, &incoming] {
            ensure!(
                path.symlink_metadata()?.is_dir(),
                "Expected an application directory"
            );
        }
        ensure!(incoming.starts_with(stage.path()), "Invalid stage");
        exchange(&incoming, current)?;
        Ok(Self {
            current: current.to_owned(),
            previous: incoming,
            stage,
        })
    }

    fn rollback(self) -> Result<()> {
        if let Err(err) = exchange(&self.previous, &self.current) {
            // The old bundle is the only recovery copy. Never unlink it here.
            let _ = self.stage.keep();
            return Err(err.into());
        }
        Ok(())
    }
}

#[cfg(unix)]
impl Restart {
    fn start(&self) -> Result<()> {
        #[cfg(target_os = "macos")]
        ensure!(
            command(Path::new("/usr/bin/open"))
                .arg("-n")
                .arg(&self.program)
                .status()?
                .success(),
            "Could not reopen PikPak Rust"
        );
        #[cfg(target_os = "linux")]
        command(&self.program).current_dir("/").spawn()?;
        Ok(())
    }

    pub(in crate::workspace) fn launch(mut self) -> Result<()> {
        if let Err(error) = self.start() {
            if let Some(backup) = self.backup.take() {
                backup.rollback()?;
                return self.start();
            }
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_failed_relaunch_can_restore_the_previous_directory() {
        let parent = tempfile::tempdir().unwrap();
        let current = parent.path().join("PikPak Rust");
        let stage = tempfile::tempdir_in(parent.path()).unwrap();
        let incoming = stage.path().join("new");
        for (path, content) in [(&current, "current"), (&incoming, "new")] {
            fs::create_dir(path).unwrap();
            fs::write(path.join("version"), content).unwrap();
        }
        let swap = Swap::activate(stage, incoming, &current).unwrap();
        assert_eq!(fs::read_to_string(current.join("version")).unwrap(), "new");
        swap.rollback().unwrap();
        assert_eq!(
            fs::read_to_string(current.join("version")).unwrap(),
            "current"
        );
    }
}
