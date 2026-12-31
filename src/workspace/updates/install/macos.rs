use super::*;
use std::fs;

fn verify_app(app: &Path, version: &Version) -> Result<()> {
    ensure!(
        app.symlink_metadata()?.is_dir(),
        "Invalid application bundle"
    );
    for (name, expected) in [
        (
            "CFBundleIdentifier",
            "io.github.PikPakMedia.Rust".to_string(),
        ),
        ("CFBundleExecutable", "pikpak-rust".to_string()),
        ("CFBundleShortVersionString", version.to_string()),
    ] {
        let output = command(Path::new("/usr/libexec/PlistBuddy"))
            .arg("-c")
            .arg(format!("Print :{name}"))
            .arg(app.join("Contents/Info.plist"))
            .stdout(Stdio::piped())
            .output()?;
        ensure!(
            output.status.success() && std::str::from_utf8(&output.stdout)?.trim() == expected,
            "Wrong app identity or version"
        );
    }
    ensure!(
        command(Path::new("/usr/bin/codesign"))
            .args(["--verify", "--deep", "--strict"])
            .arg(app)
            .status()?
            .success(),
        "Application signature check failed"
    );
    Ok(())
}

fn copy_image(data: &[u8], target: &Path) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let image = dir.path().join("update.dmg");
    let mount = dir.path().join("disk");
    fs::write(&image, data)?;
    fs::create_dir(&mount)?;
    ensure!(
        command(Path::new("/usr/bin/hdiutil"))
            .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
            .arg(&mount)
            .arg(&image)
            .status()?
            .success(),
        "Unable to mount update"
    );
    let app = mount.join("PikPak Rust.app");
    let result = (|| -> Result<()> {
        ensure!(
            app.symlink_metadata()?.is_dir(),
            "Missing app on disk image"
        );
        ensure!(
            command(Path::new("/usr/bin/ditto"))
                .arg(&app)
                .arg(target)
                .status()?
                .success(),
            "Unable to copy app"
        );
        Ok(())
    })();
    if !command(Path::new("/usr/bin/hdiutil"))
        .arg("detach")
        .arg(&mount)
        .status()
        .is_ok_and(|status| status.success())
    {
        // Never recursively clean a directory that still holds a mounted volume.
        let _ = dir.keep();
        anyhow::bail!("Unable to detach update");
    }
    result
}

pub(super) fn prepare(exe: &Path, version: &Version, contents: &[u8]) -> Result<Restart> {
    let current = exe.ancestors().nth(3).context("Missing app directory")?;
    ensure!(
        current.extension().is_some_and(|ext| ext == "app")
            && current.join("Contents/MacOS/pikpak-rust") == exe,
        "Run the installed PikPak Rust app"
    );
    verify_app(current, &Version::parse(super::super::CURRENT)?)?;
    let parent = current.parent().context("Missing app parent")?;
    let stage = tempfile::Builder::new()
        .prefix(".pikpak-update-")
        .tempdir_in(parent)?;
    let new_app = stage.path().join("PikPak Rust.app");
    copy_image(contents, &new_app)?;
    verify_app(&new_app, version)?;
    check(&new_app.join("Contents/MacOS/pikpak-rust"), version)?;
    let backup = Swap::activate(stage, new_app, current)?;
    Ok(Restart {
        program: current.to_owned(),
        backup: Some(backup),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a freshly packaged Mac app and DMG"]
    fn packaged_dmg_can_replace_and_restore_an_installed_bundle() {
        let target = tempfile::tempdir().unwrap();
        let current = target.path().join("PikPak Rust.app");
        let image = fs::read(std::env::var_os("PIKPAK_TEST_DMG").unwrap()).unwrap();
        copy_image(&image, &current).unwrap();
        let version = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        let binary = current.join("Contents/MacOS/pikpak-rust");
        let restart = prepare(&binary, &version, &image).unwrap();
        verify_app(&current, &version).unwrap();
        restart.backup.unwrap().rollback().unwrap();
        verify_app(&current, &version).unwrap();
    }
}
