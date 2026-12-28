// One local, inbound message pipe for each desktop profile. The UI polls it without blocking.
use anyhow::{Context, Result, ensure};
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::ptr;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_LISTENING, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_NOWAIT, PIPE_READMODE_MESSAGE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
};

const MAX_LINK: usize = 32 * 1024;

pub struct Instance {
    pipe: File,
    bytes: Vec<u8>,
}

impl Instance {
    pub fn claim(profile: &Path, argument: Option<&str>) -> Result<Option<Self>> {
        let mut hash = DefaultHasher::new();
        profile.hash(&mut hash);
        let path = format!(r"\\.\pipe\pikpak-{:016x}", hash.finish());
        let name: Vec<_> = path.encode_utf16().chain([0]).collect();
        // SAFETY: name is terminated and valid for this call. The default security
        // descriptor applies and remote clients are rejected.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_MESSAGE
                    | PIPE_READMODE_MESSAGE
                    | PIPE_NOWAIT
                    | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                (MAX_LINK + 1) as u32,
                0,
                ptr::null(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            // SAFETY: the handle was just created, and ownership passes to File exactly once.
            let pipe = unsafe { File::from_raw_handle(handle) };
            return Ok(Some(Self {
                pipe,
                bytes: vec![0; MAX_LINK + 1],
            }));
        }
        let error = io::Error::last_os_error();
        if !matches!(
            error.raw_os_error().map(|e| e as u32),
            Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
        ) {
            return Err(error).context("Cannot create application inbox");
        }

        // An empty activation is encoded as a single NUL, which cannot occur in argv.
        let bytes = match argument {
            None => &[0u8][..],
            Some(link) if !link.is_empty() && link.len() <= MAX_LINK => link.as_bytes(),
            Some(_) => b"invalid",
        };
        for _ in 0..50 {
            match File::options()
                .write(true)
                .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS)
                .open(&path)
            {
                Ok(mut pipe) => {
                    ensure!(pipe.write(bytes)? == bytes.len(), "Incomplete activation");
                    return Ok(None);
                }
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("The running PikPak window did not become ready.")
    }

    pub fn receive(&mut self) -> Option<&str> {
        let handle = self.pipe.as_raw_handle();
        let message = match self.pipe.read(&mut self.bytes) {
            // Leave the listener armed when idle or waiting for an open client to write.
            Err(e)
                if matches!(
                    e.raw_os_error().map(|n| n as u32),
                    Some(ERROR_NO_DATA | ERROR_PIPE_LISTENING)
                ) =>
            {
                return None;
            }
            Ok(n) if n > 0 => Some(&self.bytes[..n]),
            _ => None,
        };
        // SAFETY: the pipe is live and synchronous. PIPE_NOWAIT makes rearming
        // it immediate, including when a client has already connected.
        unsafe {
            DisconnectNamedPipe(handle);
            ConnectNamedPipe(handle, ptr::null_mut());
        }
        let bytes = message?;
        Some(if bytes == [0] {
            ""
        } else {
            std::str::from_utf8(bytes).unwrap_or("invalid")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forwards_activations_and_releases_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let mut owner = Instance::claim(dir.path(), None).unwrap().unwrap();
        assert!(owner.receive().is_none());
        for value in [Some("magnet:?xt=urn:btih:example"), None] {
            assert!(Instance::claim(dir.path(), value).unwrap().is_none());
            assert_eq!(owner.receive(), Some(value.unwrap_or("")));
        }
        drop(owner);
        assert!(Instance::claim(dir.path(), None).unwrap().is_some());
    }
}
