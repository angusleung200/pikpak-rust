// Standalone, non-elevated worker. The executable's location fixes all paths.
// No command line argument or IPC message can select a target or a command.
use std::collections::BTreeSet;
use std::fs;
use std::io;
#[cfg(windows)]
use std::io::Read;
use std::path::Path;
#[cfg(windows)]
use std::process::Command;

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Unexpected portable installation",
    )
}

fn managed(root: &Path) -> io::Result<BTreeSet<String>> {
    let mut entries = BTreeSet::new();
    for item in [
        "pikpak-rust.exe",
        "runtime",
        "LICENSE",
        "README.md",
        "README.zh-Hant.md",
        "README.zh-Hans.md",
    ] {
        if root.join(item).try_exists()? {
            entries.insert(item.to_owned());
        }
    }
    if !entries.contains("pikpak-rust.exe")
        || !entries.contains("runtime")
        || !root.join("runtime/gstreamer.manifest").is_file()
    {
        return Err(invalid());
    }
    for dll in fs::read_to_string(root.join("runtime/windows-dlls.txt"))?.lines() {
        if !dll.ends_with(".dll") || dll.contains(['/', '\\', ':', '\0']) {
            return Err(invalid());
        }
        if root.join(dll).try_exists()? {
            entries.insert(dll.to_owned());
        }
    }
    for item in &entries {
        let meta = root.join(item).symlink_metadata()?;
        if meta.is_symlink()
            || (item == "runtime" && !meta.is_dir())
            || (item != "runtime" && !meta.is_file())
        {
            return Err(invalid());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(invalid());
            }
        }
    }
    Ok(entries)
}

struct Plan {
    old: BTreeSet<String>,
    new: BTreeSet<String>,
}

impl Plan {
    fn checked(root: &Path, stage: &Path) -> io::Result<Self> {
        let old = managed(root)?;
        let new = managed(&stage.join("new"))?;
        // Never overwrite an unrelated file next to the portable installation.
        for name in new.difference(&old) {
            if root.join(name).symlink_metadata().is_ok() {
                return Err(invalid());
            }
        }
        Ok(Self { old, new })
    }

    fn apply(
        self,
        root: &Path,
        stage: &Path,
        launch: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let previous = stage.join("previous");
        let incoming = stage.join("new");
        fs::create_dir(&previous)?;
        let mut moved = Vec::new();
        let result = (|| {
            for (names, from, to) in [
                (&self.old, root, previous.as_path()),
                (&self.new, incoming.as_path(), root),
            ] {
                for name in names {
                    let source = from.join(name);
                    let destination = to.join(name);
                    if destination.symlink_metadata().is_ok() {
                        return Err(invalid());
                    }
                    fs::rename(&source, &destination)?;
                    moved.push((source, destination));
                }
            }
            launch()
        })();
        if result.is_err() {
            for (from, to) in moved.into_iter().rev() {
                if from.symlink_metadata().is_err() {
                    fs::rename(to, from)?;
                }
            }
        }
        result
    }
}

#[cfg(windows)]
fn wait_for_exit(id: u32) -> io::Result<()> {
    type Handle = *mut std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
        fn WaitForSingleObject(handle: Handle, timeout: u32) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
    }
    // SAFETY: request only SYNCHRONIZE for the exiting process. This function
    // owns the returned handle and never uses it after CloseHandle.
    unsafe {
        let handle = OpenProcess(0x0010_0000, 0, id);
        if handle.is_null() {
            let err = io::Error::last_os_error();
            return if err.raw_os_error() == Some(87) {
                Ok(())
            } else {
                Err(err)
            };
        }
        let status = WaitForSingleObject(handle, 60000);
        CloseHandle(handle);
        if status != 0 {
            return Err(io::Error::other("PikPak Rust did not exit"));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn main() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let stage = exe.parent().ok_or_else(invalid)?;
    if !stage
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.starts_with(".pikpak-update-"))
    {
        return Err(invalid());
    }
    let root = stage.parent().ok_or_else(invalid)?;
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--preflight")) {
        Plan::checked(root, stage)?;
        return Ok(());
    }
    let mut pid = [0u8; 4];
    io::stdin().read_exact(&mut pid)?;
    wait_for_exit(u32::from_le_bytes(pid))?;
    let launch = || {
        Command::new(root.join("pikpak-rust.exe"))
            .current_dir(root)
            .spawn()
            .map(|_| ())
    };
    let result = Plan::checked(root, stage).and_then(|plan| plan.apply(root, stage, launch));
    if result.is_err() {
        // The previous files have been restored. Report the failed update on restart.
        Command::new(root.join("pikpak-rust.exe"))
            .current_dir(root)
            .arg("--update-failed")
            .spawn()?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("pikpak-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (p, bytes) in [(&root, "before"), (&root.join("stage/new"), "after")] {
            fs::create_dir_all(p.join("runtime")).unwrap();
            fs::write(p.join("runtime/gstreamer.manifest"), "ok").unwrap();
            fs::write(p.join("runtime/windows-dlls.txt"), "example.dll\n").unwrap();
            for f in ["pikpak-rust.exe", "example.dll"] {
                fs::write(p.join(f), bytes).unwrap();
            }
        }
        fs::write(root.join("notes.txt"), "personal").unwrap();
        root
    }
    #[test]
    fn updates_only_managed_files_and_rolls_back_a_failed_start() {
        for success in [true, false] {
            let root = example(if success { "success" } else { "rollback" });
            let stage = root.join("stage");
            let result = Plan::checked(&root, &stage)
                .unwrap()
                .apply(
                    &root,
                    &stage,
                    || {
                        if success { Ok(()) } else { Err(invalid()) }
                    },
                );
            assert_eq!(result.is_ok(), success);
            for f in ["pikpak-rust.exe", "example.dll"] {
                assert_eq!(
                    fs::read_to_string(root.join(f)).unwrap(),
                    if success { "after" } else { "before" }
                );
            }
            assert_eq!(
                fs::read_to_string(root.join("notes.txt")).unwrap(),
                "personal"
            );
            fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn rejects_path_traversal_and_unmanaged_collisions() {
        let root = example("collision");
        let stage = root.join("stage");
        let list = stage.join("new/runtime/windows-dlls.txt");
        fs::write(&list, "../bad.dll").unwrap();
        assert!(Plan::checked(&root, &stage).is_err());
        fs::write(&list, "extra.dll").unwrap();
        fs::write(stage.join("new/extra.dll"), "update").unwrap();
        fs::write(root.join("extra.dll"), "personal").unwrap();
        assert!(Plan::checked(&root, &stage).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn worker_waits_for_exit_and_relaunches_the_replacement() {
        use std::io::Write;
        use std::process::Stdio;
        let test = std::env::current_exe().unwrap();
        if test.file_name().unwrap() == "pikpak-rust.exe" {
            fs::write(test.with_file_name("started.txt"), "new process").unwrap();
            return;
        }
        let root = example("worker");
        let stage = root.join(".pikpak-update-test");
        fs::rename(root.join("stage"), &stage).unwrap();
        let worker = stage.join("worker.exe");
        fs::copy(
            test.parent().unwrap().join("runtime/bin/pikpak-update.exe"),
            &worker,
        )
        .unwrap();
        fs::copy(&test, stage.join("new/pikpak-rust.exe")).unwrap();
        assert!(
            Command::new(&worker)
                .arg("--preflight")
                .status()
                .unwrap()
                .success()
        );
        let mut old = Command::new(test)
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut helper = Command::new(worker).stdin(Stdio::piped()).spawn().unwrap();
        helper
            .stdin
            .take()
            .unwrap()
            .write_all(&old.id().to_le_bytes())
            .unwrap();
        old.wait().unwrap();
        assert!(helper.wait().unwrap().success());
        for _ in 0..100 {
            if root.join("started.txt").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(root.join("started.txt").exists());
        assert_eq!(
            fs::read(stage.join("previous/pikpak-rust.exe")).unwrap(),
            b"before"
        );
        // The just-launched test process may still have its image open.
        let _ = fs::remove_dir_all(root);
    }
}
