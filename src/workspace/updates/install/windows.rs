use super::*;
use std::fs;
use std::io::{Cursor, Write};
use std::process::Child;

// The tiny standalone worker uses only system DLLs. It never runs elevated.
// Dropping this handle before launch closes stdin without authorizing a swap.
pub(in crate::workspace) struct Restart {
    worker: Child,
    stage: TempDir,
}

impl Restart {
    pub(in crate::workspace) fn launch(mut self) -> Result<()> {
        let mut pipe = self.worker.stdin.take().context("Missing updater pipe")?;
        pipe.write_all(&std::process::id().to_le_bytes())?;
        let _ = self.stage.keep();
        Ok(())
    }
}

pub(super) fn prepare(exe: &Path, version: &Version, contents: Vec<u8>) -> Result<Restart> {
    let root = exe.parent().context("Invalid executable path")?;
    ensure!(
        exe == root.join("pikpak-rust.exe") && root.join("runtime/windows-dlls.txt").is_file(),
        "Not an installed portable copy"
    );
    let stage = tempfile::Builder::new()
        .prefix(".pikpak-update-")
        .tempdir_in(root)?;
    let extracted = super::super::portable::extract(Cursor::new(contents), stage.path())?;
    let payload = stage.path().join("new");
    fs::rename(extracted, &payload)?;
    ensure!(
        payload.join("runtime/bin/pikpak-update.exe").is_file(),
        "Missing updater"
    );
    check(&payload.join("pikpak-rust.exe"), version)?;

    let helper = stage.path().join("worker.exe");
    fs::copy(root.join("runtime/bin/pikpak-update.exe"), &helper)?;
    ensure!(
        command(&helper)
            .arg("--preflight")
            .current_dir(stage.path())
            .status()?
            .success(),
        "The installation cannot be updated safely"
    );
    let worker = command(&helper)
        .current_dir(stage.path())
        .stdin(Stdio::piped())
        .spawn()?;
    Ok(Restart { worker, stage })
}
