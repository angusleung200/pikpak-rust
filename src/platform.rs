// Permissions for private application state and no-clobber download publication.
use anyhow::{Context, Result, ensure};
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

pub fn background_process(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(unix)]
    command
}

pub fn directory() -> fs::DirBuilder {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder
    }
    #[cfg(windows)]
    fs::DirBuilder::new()
}

pub fn private_output() -> fs::OpenOptions {
    let mut options = File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

#[cfg(unix)]
pub fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.is_symlink()
}

#[cfg(windows)]
pub fn is_link(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(windows)]
pub fn validate_filename(name: &str) -> Result<()> {
    // Drive prefixes, alternate data streams and DOS devices are not regular files.
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n));
    ensure!(
        !device
            && !name.contains([':', '<', '>', '"', '|', '?', '*'])
            && !name.ends_with([' ', '.']),
        tr!("Choose a valid Windows filename.")
    );
    Ok(())
}

pub struct Destination {
    path: PathBuf,
    #[cfg(unix)]
    _handle: File,
    #[cfg(windows)]
    _handles: Vec<File>,
}

impl Destination {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn open(path: &Path) -> Result<Self> {
        let absolute = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()?.join(path)
        };
        ensure!(
            absolute.is_absolute() && !absolute.components().any(|c| c == Component::ParentDir),
            tr!("Choose an absolute folder without parent-directory components.")
        );
        Self::open_checked(&absolute).context(tr!(
            "Choose an existing download folder without symbolic links"
        ))
    }

    #[cfg(unix)]
    fn open_checked(absolute: &Path) -> Result<Self> {
        use rustix::fs::{Mode, OFlags, openat};
        let mut folder = File::open("/")?;
        for component in absolute.components() {
            if let Component::Normal(name) = component {
                folder = openat(
                    &folder,
                    name,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )?
                .into();
            }
        }
        // On Linux the CLI can use the parent's pinned descriptor. macOS has no /proc.
        #[cfg(target_os = "linux")]
        let path = {
            use std::os::fd::AsRawFd;
            PathBuf::from(format!(
                "/proc/{}/fd/{}",
                std::process::id(),
                folder.as_raw_fd()
            ))
        };
        #[cfg(not(target_os = "linux"))]
        let path = absolute.to_owned();
        Ok(Self {
            path,
            _handle: folder,
        })
    }

    #[cfg(windows)]
    fn open_checked(absolute: &Path) -> Result<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        // Keep handles open without FILE_SHARE_DELETE while the CLI writes into this tree.
        let mut path = PathBuf::new();
        let mut handles = Vec::new();
        for part in absolute.components() {
            path.push(part);
            if !matches!(part, Component::Normal(_) | Component::RootDir) {
                continue;
            }
            let handle = File::options()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)?;
            let meta = handle.metadata()?;
            ensure!(
                meta.is_dir() && !is_link(&meta),
                tr!("Select a regular directory.")
            );
            handles.push(handle);
        }
        Ok(Self {
            path,
            _handles: handles,
        })
    }
}

#[cfg(unix)]
pub fn rename_exclusive(source: &Path, target: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, source, CWD, target, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(windows)]
pub fn rename_exclusive(source: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let mut s: Vec<_> = path.as_os_str().encode_wide().collect();
        if s.contains(&0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        s.push(0);
        Ok(s)
    }
    let (from, to) = (wide(source)?, wide(target)?);
    // SAFETY: both paths are NUL-terminated and live through this non-replacing move.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_preserves_existing_files_and_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dest = Destination::open(&root).unwrap();
        let a = dest.path().join("source");
        let b = dest.path().join("target");
        fs::write(&a, b"new").unwrap();
        fs::write(&b, b"original").unwrap();
        assert_eq!(
            rename_exclusive(&a, &b).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&b).unwrap(), b"original");
        fs::remove_file(&b).unwrap();
        rename_exclusive(&a, &b).unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"new");
        fs::remove_file(&b).unwrap();
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        assert!(rename_exclusive(&a, &b).is_err());
        assert!(a.is_dir() && b.is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_reserved_windows_names_and_streams() {
        for name in [
            "NUL.txt",
            "com1",
            "Lpt².mp4",
            "C:clip",
            "movie:stream",
            "movie.",
        ] {
            assert!(validate_filename(name).is_err(), "{name}");
        }
        validate_filename("片段 01.mp4").unwrap();
    }
}
