// A portable Windows release has no installer. Stage it next to the ZIP in a
// new directory so that a running copy and any unrelated user files stay intact.
use anyhow::{Context, Result, ensure};
use std::fs::{self, File};
use std::io::{Read, Seek};
use std::path::{Component, Path, PathBuf};

pub(super) fn extract(input: impl Read + Seek, parent: &Path) -> Result<PathBuf> {
    let mut archive = zip::ZipArchive::new(input)?;
    ensure!(archive.len() <= 4096, "Too many entries");
    let stage = tempfile::Builder::new()
        .prefix("PikPak Rust ")
        .tempdir_in(parent)?;
    let mut remaining = 1024 * 1024 * 1024_u64;
    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        let name = file.enclosed_name().context("Invalid update path")?;
        for part in name.components() {
            let Component::Normal(part) = part else {
                anyhow::bail!("Invalid archive path")
            };
            let part = part.to_str().context("Invalid path encoding")?;
            ensure!(!part.contains([':', '\\']), "Invalid archive path");
            #[cfg(windows)]
            crate::platform::validate_filename(part)?;
        }
        let path = stage.path().join(name);
        ensure!(!file.is_symlink(), "Unexpected link");
        if file.is_dir() {
            fs::create_dir_all(path)?;
        } else {
            let size = file.size();
            remaining = remaining.checked_sub(size).context("Update is too large")?;
            fs::create_dir_all(path.parent().context("Missing directory")?)?;
            let mut dest = File::create_new(path)?;
            let bytes = std::io::copy(&mut file.take(size + 1), &mut dest)?;
            ensure!(size == bytes, "Unexpected file size");
        }
    }
    for required in [
        "pikpak-rust.exe",
        "runtime/gstreamer.manifest",
        "runtime/bin/pikpak.exe",
    ] {
        ensure!(stage.path().join(required).is_file(), "Incomplete update");
    }
    Ok(stage.keep())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn fixture(extra: &str) -> Cursor<Vec<u8>> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for path in [
            "pikpak-rust.exe",
            "runtime/gstreamer.manifest",
            "runtime/bin/pikpak.exe",
            extra,
        ] {
            writer
                .start_file(path, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"fixture").unwrap();
        }
        writer.finish().unwrap()
    }

    #[test]
    fn windows_update_preserves_the_old_copy_and_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("pikpak-rust.exe");
        fs::write(&old, b"old").unwrap();
        let installed = extract(fixture("README.md"), dir.path()).unwrap();
        assert_eq!(
            fs::read(installed.join("pikpak-rust.exe")).unwrap(),
            b"fixture"
        );
        assert!(extract(fixture("../outside"), dir.path()).is_err());
        assert!(extract(fixture("extra:stream"), dir.path()).is_err());
        assert!(!dir.path().join("outside").exists());
        assert_eq!(fs::read(old).unwrap(), b"old");
    }
}
