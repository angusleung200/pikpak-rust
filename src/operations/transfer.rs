use super::*;
use std::sync::{Arc, atomic::AtomicBool};

#[derive(Clone, Default)]
pub struct TransferControl {
    state: Arc<ControlState>,
}

#[derive(Default)]
struct ControlState {
    paused: AtomicBool,
    cancelled: AtomicBool,
}

impl TransferControl {
    pub fn set_paused(&self, paused: bool) {
        self.state.paused.store(paused, Ordering::Release);
    }

    pub fn cancel(&self) {
        self.state.cancelled.store(true, Ordering::Release);
    }

    pub fn cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn paused(&self) -> bool {
        self.state.paused.load(Ordering::Acquire)
    }

    pub(crate) fn checkpoint(&self) -> Result<()> {
        while self.paused() && !self.cancelled() {
            std::thread::sleep(Duration::from_millis(80));
        }
        ensure!(!self.cancelled(), tr!("Transfer cancelled."));
        Ok(())
    }
}

pub(crate) fn pause_process(child: &std::process::Child, paused: bool) -> Result<()> {
    #[cfg(unix)]
    {
        // Only signal the process we spawned. Arguments never pass through a shell.
        let status = std::process::Command::new("/bin/kill")
            .arg(if paused { "-STOP" } else { "-CONT" })
            .arg(child.id().to_string())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        ensure!(
            status.success(),
            tr!("Could not change the transfer's pause state.")
        );
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn NtSuspendProcess(handle: *mut std::ffi::c_void) -> i32;
            fn NtResumeProcess(handle: *mut std::ffi::c_void) -> i32;
        }
        // The child owns this live process handle for the duration of the call.
        let status = unsafe {
            if paused {
                NtSuspendProcess(child.as_raw_handle())
            } else {
                NtResumeProcess(child.as_raw_handle())
            }
        };
        ensure!(
            status >= 0,
            tr!("Could not change the transfer's pause state.")
        );
    }
    Ok(())
}

pub(crate) fn json_result(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice(bytes).ok().or_else(|| {
        bytes
            .split(|byte| *byte == b'\n')
            .rev()
            .find_map(|line| serde_json::from_slice(line).ok())
    })
}

pub(crate) fn json_progress(bytes: &[u8]) -> Option<(u64, Option<u64>)> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let value = if value["progress"].is_object() {
        &value["progress"]
    } else {
        &value
    };
    let integer = |value: &Value| value.as_u64().or_else(|| value.as_str()?.parse().ok());
    let done = [
        "bytes_transferred",
        "uploaded_bytes",
        "downloaded_bytes",
        "completed_bytes",
        "transferred_bytes",
    ]
    .iter()
    .find_map(|key| integer(&value[key]))?;
    let total = ["total_bytes", "total_size"]
        .iter()
        .find_map(|key| integer(&value[key]));
    Some((done, total))
}

pub(super) fn upload_size(path: &Path, depth: usize, control: &TransferControl) -> Result<u64> {
    control.checkpoint()?;
    ensure!(depth <= 128, tr!("The upload folder is too deeply nested."));
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        !crate::platform::is_link(&metadata),
        tr!("Uploads cannot contain symbolic links.")
    );
    if metadata.is_file() {
        return Ok(metadata.len());
    }
    ensure!(
        metadata.is_dir(),
        tr!("Choose a regular file or folder to upload.")
    );
    let mut total = 0u64;
    for child in fs::read_dir(path)? {
        total = total
            .checked_add(upload_size(&child?.path(), depth + 1, control)?)
            .ok_or_else(|| anyhow!(tr!("This upload is too large.")))?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloned_controls_share_pause_and_cancel() {
        let first = TransferControl::default();
        let second = first.clone();
        first.set_paused(true);
        assert!(second.paused());
        second.cancel();
        assert!(first.cancelled());
        assert!(first.checkpoint().is_err());
        let err = upload_size(Path::new("unused"), 0, &first).unwrap_err();
        assert_eq!(err.to_string(), first.checkpoint().unwrap_err().to_string());
    }

    #[test]
    fn progress_requires_byte_counters() {
        assert_eq!(json_progress(br#"{"progress":50}"#), None);
        assert_eq!(
            json_progress(br#"{"progress":{"uploaded_bytes":"512","total_bytes":1024}}"#),
            Some((512, Some(1024)))
        );
        assert_eq!(json_progress(br#"{"bytes_transferred":-1}"#), None);
    }
}
