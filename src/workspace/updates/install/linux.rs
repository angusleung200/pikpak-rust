use super::*;
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use std::fs::{self, File};
use std::io::Write;
use std::os::fd::AsRawFd;

const SYSTEM: &str = "/usr/lib/pikpak-rust/pikpak-rust";
const LAUNCHER: &str = "/usr/bin/pikpak-rust";

#[derive(Debug)]
pub(super) struct AuthorizationDenied;
impl std::fmt::Display for AuthorizationDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("System authorization was cancelled or unavailable")
    }
}
impl std::error::Error for AuthorizationDenied {}

// The package manager reopens the file after the user authorizes it. Keep
// the verified bytes immutable for that whole interval, including the prompt.
fn sealed_deb(data: &[u8]) -> Result<File> {
    let mut file = File::from(memfd_create(
        "pikpak-rust.deb",
        MemfdFlags::ALLOW_SEALING | MemfdFlags::CLOEXEC,
    )?);
    file.write_all(data)?;
    fcntl_add_seals(
        &file,
        SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL,
    )?;
    Ok(file)
}

fn identity(version: &Version) -> Result<String> {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        _ => anyhow::bail!("Unsupported processor"),
    };
    Ok(format!("pikpak-rust {version} {arch}"))
}

fn inspect(path: &Path, expected: &Version) -> Result<()> {
    let info = command(Path::new("/usr/bin/dpkg-deb"))
        .args([
            "--show",
            "--showformat=${Package} ${Version} ${Architecture}",
        ])
        .arg(path)
        .stdout(Stdio::piped())
        .output()?;
    ensure!(
        info.status.success() && info.stdout == identity(expected)?.as_bytes(),
        "Wrong Debian package, version or architecture"
    );
    Ok(())
}

fn system_install(path: &Path) -> Result<()> {
    let status = command(Path::new("/usr/bin/pkexec"))
        .args(["--disable-internal-agent", "/usr/bin/dpkg", "--install"])
        .arg(path)
        .status()?;
    if matches!(status.code(), Some(126 | 127)) {
        return Err(AuthorizationDenied.into());
    }
    ensure!(status.success(), "System package manager failed");
    Ok(())
}

pub(super) fn prepare(exe: &Path, version: &Version, contents: &[u8]) -> Result<Restart> {
    let file = sealed_deb(contents)?;
    let archive = PathBuf::from(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        file.as_raw_fd()
    ));
    inspect(&archive, version)?;

    let local = crate::cloud::xdg("XDG_DATA_HOME", ".local/share").join("pikpak-media-rust");
    let system = exe == Path::new(SYSTEM);
    let stage = if system {
        tempfile::tempdir()?
    } else {
        ensure!(
            exe == local.join("pikpak-rust") && local.join("launch.sh").is_file(),
            "Not a managed PikPak Rust installation"
        );
        // A user may have placed unrelated files in this directory.
        for item in fs::read_dir(&local)? {
            ensure!(
                matches!(
                    item?.file_name().to_str(),
                    Some("pikpak-rust" | "runtime" | "launch.sh" | "LICENSE")
                ),
                "Unmanaged files in installation directory"
            );
        }
        tempfile::tempdir_in(local.parent().context("Invalid app directory")?)?
    };
    let root = stage.path().join("expanded");
    ensure!(
        command(Path::new("/usr/bin/dpkg-deb"))
            .arg("--extract")
            .arg(&archive)
            .arg(&root)
            .status()?
            .success(),
        "Cannot unpack the update"
    );
    let app = root.join("usr/lib/pikpak-rust");
    check(&app.join("launch.sh"), version)?;

    if system {
        system_install(&archive)?;
        check(Path::new(LAUNCHER), version)?;
        Ok(Restart {
            program: PathBuf::from(LAUNCHER),
            backup: None,
        })
    } else {
        fs::copy(
            root.join("usr/share/doc/pikpak-rust/copyright"),
            app.join("LICENSE"),
        )?;
        let backup = Swap::activate(stage, app, &local)?;
        Ok(Restart {
            program: local.join("launch.sh"),
            backup: Some(backup),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staged_package_cannot_be_modified_or_replaced_by_changing_the_download() {
        let mut snapshot = sealed_deb(b"verified").unwrap();
        let path = format!("/proc/{}/fd/{}", std::process::id(), snapshot.as_raw_fd());
        assert!(snapshot.write_all(b"changed").is_err());
        assert!(snapshot.set_len(1).is_err());
        assert_eq!(fs::read(path).unwrap(), b"verified");
    }
}
