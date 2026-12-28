// One receiver per desktop user and PikPak profile. A second invocation
// forwards its argument before creating a window or touching the drive.
use anyhow::{Context, Result, bail};
use std::fs::{self, File, TryLockError};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, OpenOptionsExt};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_LINK: usize = 32 * 1024;

pub struct Instance {
    _lock: File,
    path: PathBuf,
    socket: UnixDatagram,
    bytes: Vec<u8>,
}

impl Instance {
    pub fn claim(profile: &Path, argument: Option<&str>) -> Result<Option<Self>> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_dir())
            .unwrap_or_else(|| profile.to_owned());
        let mut hash = DefaultHasher::new();
        profile.hash(&mut hash);
        Self::start(
            &runtime.join(format!("pikpak-{:016x}", hash.finish())),
            argument,
        )
    }

    fn start(directory: &Path, argument: Option<&str>) -> Result<Option<Self>> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        let path = directory.join("inbox");
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(directory.join("owner"))?;
        let sender = UnixDatagram::unbound()?;
        sender.set_write_timeout(Some(Duration::from_secs(1)))?;
        let bytes = match argument {
            Some(value) if !value.is_empty() && value.len() <= MAX_LINK => value.as_bytes(),
            Some(_) => b"invalid",
            None => b"".as_slice(),
        };
        // Serialize rebinding after a crash. A concurrent launch can own
        // the lock briefly before its inbox is ready.
        for _ in 0..50 {
            match lock.try_lock() {
                Ok(()) => {
                    if let Ok(meta) = path.symlink_metadata() {
                        anyhow::ensure!(meta.file_type().is_socket(), "Invalid application inbox");
                        fs::remove_file(&path)?;
                    }
                    let socket =
                        UnixDatagram::bind(&path).context("Cannot create application inbox")?;
                    socket.set_nonblocking(true)?;
                    return Ok(Some(Self {
                        _lock: lock,
                        path,
                        socket,
                        bytes: vec![0; MAX_LINK + 1],
                    }));
                }
                Err(TryLockError::WouldBlock) => match sender.send_to(bytes, &path) {
                    Ok(_) => return Ok(None),
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::ConnectionRefused | ErrorKind::NotFound
                        ) =>
                    {
                        std::thread::sleep(Duration::from_millis(20))
                    }
                    Err(error) => return Err(error.into()),
                },
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        bail!("The running PikPak window did not become ready.")
    }

    pub fn receive(&mut self) -> Option<&str> {
        let len = self.socket.recv(&mut self.bytes).ok()?;
        Some(std::str::from_utf8(&self.bytes[..len]).unwrap_or("invalid"))
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activations_and_links_reach_the_owner_and_the_inbox_can_be_reused() {
        let dir = std::env::temp_dir().join(format!("pikpak-instance-{}", std::process::id()));
        let mut owner = Instance::start(&dir, None).unwrap().unwrap();
        let a = "magnet:?xt=urn:btih:abc&dn=Demo%20clip";
        let b = "magnet:?xt=urn:btih:def";
        for link in [Some(a), Some(b), None] {
            assert!(Instance::start(&dir, link).unwrap().is_none());
        }
        assert_eq!(owner.receive(), Some(a));
        assert_eq!(owner.receive(), Some(b));
        assert_eq!(owner.receive(), Some(""));
        assert_eq!(owner.receive(), None);
        drop(owner);
        drop(UnixDatagram::bind(dir.join("inbox")).unwrap());
        drop(Instance::start(&dir, None).unwrap().unwrap());
        fs::remove_file(dir.join("owner")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
