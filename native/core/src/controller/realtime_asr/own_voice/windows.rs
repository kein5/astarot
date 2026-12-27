//! One local, nonblocking byte pipe per CLI invocation. speech.cpp reads a WAV
//! sequentially. Close the writer after the complete RIFF stream to signal EOF.
use super::*;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
    sync::atomic::AtomicBool,
};
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, GetLastError, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_OUTBOUND, WriteFile},
    System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS},
};

pub(super) struct Wave<'a> {
    pub path: String,
    handle: OwnedHandle,
    bytes: &'a [u8],
}

impl<'a> Wave<'a> {
    pub fn new(bytes: &'a [u8]) -> Option<Self> {
        let path = format!(r"\\.\pipe\astarot-{}", Uuid::new_v4());
        let name: Vec<_> = path.encode_utf16().chain([0]).collect();
        // SAFETY: name is terminated and the returned handle is owned by this instance.
        let raw = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                bytes.len().try_into().ok()?,
                0,
                0,
                ptr::null(),
            )
        };
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            return None;
        }
        // SAFETY: each successful handle is transferred once.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        Some(Self { path, handle, bytes })
    }

    pub fn send(self, expected: u32, until: Instant, cancel: &AtomicBool) -> bool {
        let pipe = self.handle.as_raw_handle();
        while Instant::now() < until && !cancel.load(Ordering::Acquire) {
            // SAFETY: the live handle is synchronous and all output pointers are local.
            unsafe {
                if ConnectNamedPipe(pipe, ptr::null_mut()) == 0 {
                    match GetLastError() {
                        ERROR_PIPE_LISTENING => {
                            thread::sleep(Duration::from_millis(5));
                            continue;
                        }
                        ERROR_PIPE_CONNECTED => (),
                        _ => return false,
                    }
                }
                let mut pid = 0;
                // In NOWAIT mode the first successful connect can mean the
                // instance has just begun listening. Wait for the actual reader.
                if GetNamedPipeClientProcessId(pipe, &mut pid) == 0 || pid == 0 {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                if pid != expected {
                    return false;
                }
                let mut written = 0;
                return WriteFile(
                    pipe,
                    self.bytes.as_ptr(),
                    self.bytes.len() as u32,
                    &mut written,
                    ptr::null_mut(),
                ) != 0
                    && written as usize == self.bytes.len();
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_expected_reader_gets_the_wave() {
        for expected in [std::process::id(), 0] {
            let bytes = vec![42; 240_044];
            let pipe = Wave::new(&bytes).unwrap();
            let name = pipe.path.clone();
            let reader = thread::spawn(move || fs::read(name).unwrap_or_default());
            let sent = pipe.send(expected, Instant::now() + Duration::from_secs(3), &AtomicBool::new(false));
            assert_eq!(sent, expected != 0);
            let read = reader.join().unwrap();
            if sent { assert_eq!(read, bytes); } else { assert!(read.is_empty()); }
        }
    }
}
