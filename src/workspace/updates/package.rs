// The feed can describe bytes, never where to fetch them or what to run.
use super::{METADATA, stable};
use anyhow::{Context, Result, ensure};
use reqwest::{Url, blocking::Client, redirect::Policy};
use semver::Version;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const RELEASES: &str = "https://github.com/angusleung200/pikpak-rust/releases/download";
const MAX_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, serde::Deserialize)]
struct Asset {
    bytes: u64,
    sha256: String,
}

#[derive(Debug)]
struct Package {
    name: String,
    url: String,
    asset: Asset,
}

#[derive(Debug)]
pub(in crate::workspace) struct Verified {
    path: PathBuf,
    asset: Asset,
}

pub(in crate::workspace) enum OpenError {
    Changed,
    Launch,
}

fn target(os: &str, arch: &str, version: &Version) -> Result<(String, String)> {
    let (key, cpu, deb) = match arch {
        "x86_64" => ("x64", "x86_64", "amd64"),
        "aarch64" => ("arm64", "arm64", "arm64"),
        _ => anyhow::bail!("Unsupported processor"),
    };
    let (platform, name) = match os {
        "linux" => ("ubuntu", format!("pikpak-rust_{version}_{deb}.deb")),
        "macos" => ("macos", format!("pikpak-rust-{version}-macos-{cpu}.dmg")),
        "windows" => (
            "windows",
            format!("pikpak-rust-{version}-windows-{cpu}.zip"),
        ),
        _ => anyhow::bail!("Unsupported platform"),
    };
    Ok((format!("{platform}-{key}"), name))
}

fn resolve(input: impl Read, version: &Version, os: &str, arch: &str) -> Result<Package> {
    #[derive(serde::Deserialize)]
    struct Feed {
        version: String,
        packages: std::collections::HashMap<String, Asset>,
    }
    let mut body = Vec::new();
    input.take(1025).read_to_end(&mut body)?;
    ensure!(body.len() <= 1024, "Update feed is too large");
    let mut feed: Feed = serde_json::from_slice(&body)?;
    ensure!(stable(&feed.version)? == *version, "The release changed");
    let (key, name) = target(os, arch, version)?;
    let asset = feed.packages.remove(&key).context("No matching build")?;
    ensure!(
        (1..=MAX_BYTES).contains(&asset.bytes)
            && asset.sha256.len() == 64
            && asset.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid package metadata"
    );
    Ok(Package {
        url: format!("{RELEASES}/v{version}/{name}"),
        name,
        asset,
    })
}

fn allowed_redirect(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some("github.com" | "release-assets.githubusercontent.com")
        )
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .referer(false)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(900))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() < 4 && allowed_redirect(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()?)
}

fn copy_verified(
    mut from: impl Read,
    mut to: impl Write,
    asset: &Asset,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
    let mut hash = Sha256::new();
    let mut count = 0;
    let mut buffer = [0; 64 * 1024];
    let mut last = 0;
    progress(0, asset.bytes);
    loop {
        ensure!(!cancelled.load(Ordering::Relaxed), "Cancelled");
        let n = from.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        ensure!(count <= asset.bytes, "Update exceeded the expected size");
        hash.update(&buffer[..n]);
        to.write_all(&buffer[..n])?;
        let percent = count * 100 / asset.bytes;
        if percent != last {
            progress(count, asset.bytes);
            last = percent;
        }
    }
    ensure!(asset.bytes == count, "Incomplete update");
    ensure!(
        format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&asset.sha256),
        "Invalid update checksum"
    );
    Ok(())
}

fn save(
    package: Package,
    source: impl Read,
    folder: &Path,
    cancelled: &AtomicBool,
    progress: impl FnMut(u64, u64),
) -> Result<Verified> {
    // Never replace a download that already belongs to the user.
    let mut temp = tempfile::Builder::new()
        .prefix(".pikpak-")
        .suffix(".part")
        .tempfile_in(folder)?;
    copy_verified(source, &mut temp, &package.asset, cancelled, progress)?;
    temp.as_file().sync_all()?;
    ensure!(!cancelled.load(Ordering::Relaxed), "Cancelled");
    let mut name = folder.join(&package.name);
    for n in 1..=100 {
        match temp.persist_noclobber(&name) {
            Ok(_) => {
                return Ok(Verified {
                    path: name,
                    asset: package.asset,
                });
            }
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temp = e.file;
                name = folder.join(format!("{n}-{}", package.name));
            }
            Err(e) => return Err(e.error.into()),
        }
    }
    anyhow::bail!("Too many existing packages")
}

pub(super) fn download(
    version: &Version,
    cancelled: &AtomicBool,
    progress: impl FnMut(u64, u64),
) -> Result<Verified> {
    ensure!(super::newer(version), "Not a newer version");
    let http = client()?;
    let response = http.get(METADATA).timeout(Duration::from_secs(15)).send()?;
    ensure!(response.status() == 200, "Update feed unavailable");
    let package = resolve(
        response,
        version,
        std::env::consts::OS,
        std::env::consts::ARCH,
    )?;
    ensure!(!cancelled.load(Ordering::Relaxed), "Cancelled");
    let response = http.get(&package.url).send()?;
    ensure!(
        response.status() == 200
            && response
                .content_length()
                .is_none_or(|n| n == package.asset.bytes),
        "Unexpected package response"
    );
    let folder = gio::glib::user_special_dir(gio::glib::UserDirectory::Downloads)
        .unwrap_or_else(|| crate::cloud::home().join("Downloads"));
    ensure!(folder.is_absolute(), "Unknown Downloads folder");
    crate::platform::directory()
        .recursive(true)
        .create(&folder)?;
    save(package, response, &folder, cancelled, progress)
}

impl Verified {
    fn checked_file(&self) -> Result<File> {
        let metadata = self.path.symlink_metadata()?;
        ensure!(
            metadata.is_file() && !crate::platform::is_link(&metadata),
            "Invalid update file"
        );
        let mut file = File::open(&self.path)?;
        copy_verified(
            &mut file,
            std::io::sink(),
            &self.asset,
            &AtomicBool::new(false),
            |_, _| {},
        )?;
        file.rewind()?;
        Ok(file)
    }

    pub(super) fn folder(&self) -> &Path {
        self.path.parent().expect("download is in a directory")
    }

    pub(super) fn open(&self) -> Result<(), OpenError> {
        let file = self.checked_file().map_err(|_| OpenError::Changed)?;
        #[cfg(windows)]
        let path = super::portable::extract(file, self.folder()).map_err(|_| OpenError::Launch)?;
        #[cfg(not(windows))]
        let path = {
            drop(file);
            self.path.clone()
        };
        open_local(&path).map_err(|_| OpenError::Launch)
    }
}

#[cfg(target_os = "macos")]
pub(super) fn open_local(path: &Path) -> Result<()> {
    ensure!(
        std::process::Command::new("/usr/bin/open")
            .arg(path)
            .status()?
            .success(),
        "Could not open update in Finder"
    );
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub(super) fn open_local(path: &Path) -> Result<()> {
    use gio::prelude::FileExt;
    gio::AppInfo::launch_default_for_uri(
        &gio::File::for_path(path).uri(),
        None::<&gio::AppLaunchContext>,
    )?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sample() -> Package {
        let data = b"fixture";
        Package {
            name: "test.deb".into(),
            url: String::new(),
            asset: Asset {
                bytes: data.len() as u64,
                sha256: format!("{:x}", Sha256::digest(data)),
            },
        }
    }

    #[test]
    fn native_build_selection_uses_fixed_release_urls() {
        for (os, arch, key, name) in [
            (
                "linux",
                "x86_64",
                "ubuntu-x64",
                "pikpak-rust_1.2.3_amd64.deb",
            ),
            (
                "linux",
                "aarch64",
                "ubuntu-arm64",
                "pikpak-rust_1.2.3_arm64.deb",
            ),
            (
                "macos",
                "x86_64",
                "macos-x64",
                "pikpak-rust-1.2.3-macos-x86_64.dmg",
            ),
            (
                "macos",
                "aarch64",
                "macos-arm64",
                "pikpak-rust-1.2.3-macos-arm64.dmg",
            ),
            (
                "windows",
                "x86_64",
                "windows-x64",
                "pikpak-rust-1.2.3-windows-x86_64.zip",
            ),
            (
                "windows",
                "aarch64",
                "windows-arm64",
                "pikpak-rust-1.2.3-windows-arm64.zip",
            ),
        ] {
            let body = serde_json::json!({"version":"1.2.3","packages":{(key):{
                "url":"https://example.invalid/install","bytes":100,"sha256":"a".repeat(64)
            }}})
            .to_string();
            let info = resolve(body.as_bytes(), &Version::new(1, 2, 3), os, arch).unwrap();
            assert_eq!(info.url, format!("{RELEASES}/v1.2.3/{name}"));
            assert_eq!(info.name, name);
            assert!(resolve(body.as_bytes(), &Version::new(1, 2, 4), os, arch).is_err());
            assert!(resolve(body.as_bytes(), &Version::new(1, 2, 3), os, "i686").is_err());
        }
    }

    #[test]
    fn missing_or_invalid_metadata_never_starts_a_download() {
        let parse = |body: &[u8]| resolve(body, &Version::new(1, 2, 3), "linux", "x86_64");
        assert!(parse(br#"{"version":"1.2.3"}"#).is_err());
        for (size, sha) in [
            (0, "0".repeat(64)),
            (MAX_BYTES + 1, "0".repeat(64)),
            (123, "b".repeat(63)),
            (1, "g".repeat(64)),
        ] {
            let body=serde_json::json!({"version":"1.2.3","packages":{"ubuntu-x64":{"bytes":size,"sha256":sha}}}).to_string();
            assert!(parse(body.as_bytes()).is_err());
        }
        assert!(parse(&[b' '; 1025]).is_err());
    }

    #[test]
    fn restricts_release_redirects_to_https_and_exact_hosts() {
        for url in [
            "http://github.com/x",
            "https://github.com.example.org/x",
            "https://example.org@github.com/x",
            "https://release-assets.githubusercontent.com:8443/",
        ] {
            assert!(!allowed_redirect(&Url::parse(url).unwrap()));
        }
        assert!(allowed_redirect(
            &Url::parse("https://release-assets.githubusercontent.com/asset").unwrap()
        ));
    }

    #[test]
    fn corrupt_short_long_and_cancelled_downloads_leave_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        for data in ["fixtur", "fixture-extra", "fixturE"] {
            assert!(save(sample(), data.as_bytes(), dir.path(), &cancel, |_, _| {}).is_err());
        }
        assert!(
            save(
                sample(),
                b"fixture".as_slice(),
                dir.path(),
                &cancel,
                |n, _| {
                    if n > 0 {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn progress_does_not_clobber_files_and_open_rechecks_the_digest() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("test.deb");
        fs::write(&original, b"existing").unwrap();
        let mut seen = vec![];
        let file = save(
            sample(),
            b"fixture".as_slice(),
            dir.path(),
            &AtomicBool::new(false),
            |n, total| seen.push((n, total)),
        )
        .unwrap();
        assert_eq!(seen, [(0, 7), (7, 7)]);
        assert_eq!(fs::read(original).unwrap(), b"existing");
        assert!(file.checked_file().is_ok());
        fs::write(&file.path, b"altered").unwrap();
        assert!(file.checked_file().is_err());
        fs::remove_file(&file.path).unwrap();
        assert!(file.checked_file().is_err());
    }
}
