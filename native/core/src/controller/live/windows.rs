//! Windows Named Pipe transport for live CLI control (ADR-029).
//!
//! Uses `PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS`,
//! `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first instance, `FILE_FLAG_OVERLAPPED` for bounded
//! read/write/accept waits, and a protected DACL granting access only to the current user SID.

use super::{
    PlatformStream, build_windows_file_sddl, build_windows_pipe_sddl, random_hex,
    windows_pipe_name,
};
use crate::controller::live::MAX_LIVE_CONNECTIONS;
use std::{
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA,
        ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ,
        GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1,
        },
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    Storage::FileSystem::{
        CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE,
        FILE_FLAG_OVERLAPPED, FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile,
        WriteFile,
    },
    System::{
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, PeekNamedPipe, WaitNamedPipeW,
        },
        Threading::{CreateEventW, GetCurrentProcess, OpenProcessToken, WaitForSingleObject},
    },
};

pub(super) const TRANSPORT_NAME: &str = "named_pipe";

const PIPE_BUFFER_SIZE: u32 = 64 * 1024;
const PIPE_DEFAULT_TIMEOUT_MS: u32 = 2_000;
const ERROR_BAD_PIPE: u32 = 230;
const ERROR_PIPE_NOT_CONNECTED: u32 = 233;

fn is_pipe_disconnected(code: u32) -> bool {
    matches!(
        code,
        ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_BAD_PIPE | ERROR_PIPE_NOT_CONNECTED
    )
}

fn encode_wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

struct SecurityDescriptorGuard {
    ptr: PSECURITY_DESCRIPTOR,
}

impl Drop for SecurityDescriptorGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                LocalFree(self.ptr);
            }
        }
    }
}

pub(super) fn current_user_sid_string() -> io::Result<String> {
    unsafe {
        let mut token: HANDLE = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len: u32 = 0;
        GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut len);
        if len == 0 {
            let err = io::Error::last_os_error();
            CloseHandle(token);
            return Err(err);
        }
        let mut buf = vec![0u8; len as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            len,
            &mut len,
        );
        CloseHandle(token);
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let token_user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        let mut sid_wide: *mut u16 = ptr::null_mut();
        if ConvertSidToStringSidW(token_user.User.Sid, &mut sid_wide) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut n = 0usize;
        while *sid_wide.add(n) != 0 {
            n += 1;
        }
        let slice = std::slice::from_raw_parts(sid_wide, n);
        let sid = String::from_utf16_lossy(slice);
        LocalFree(sid_wide.cast());
        Ok(sid)
    }
}

fn security_descriptor_from_sddl(sddl: &str) -> io::Result<SecurityDescriptorGuard> {
    let wide = encode_wide(sddl);
    let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            ptr::null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(SecurityDescriptorGuard { ptr: sd })
}

/// Protect the directory and let only the current account inherit access to new files.
pub(crate) fn protect_directory(path: &Path) -> io::Result<()> {
    use windows_sys::Win32::Security::{SetFileSecurityW, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION};
    let sid = current_user_sid_string()?;
    let sd = security_descriptor_from_sddl(&format!("D:P(A;OICI;FA;;;{sid})"))?;
    // SAFETY: both the terminated path and the DACL remain live through this call.
    if unsafe { SetFileSecurityW(encode_wide(path).as_ptr(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, sd.ptr) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn create_pipe_instance(
    wide_name: &[u16],
    sd: &SecurityDescriptorGuard,
    first_instance: bool,
) -> io::Result<HANDLE> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.ptr,
        bInheritHandle: 0,
    };
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first_instance {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // Allow one extra listening instance beyond MAX_LIVE_CONNECTIONS so accept_loop can accept
    // and immediately reject a (MAX_LIVE_CONNECTIONS + 1)th client with LiveUnavailable instead
    // of stalling that client in WaitNamedPipeW until Timeout.
    let max_instances = (MAX_LIVE_CONNECTIONS + 1) as u32;
    let handle = unsafe {
        CreateNamedPipeW(
            wide_name.as_ptr(),
            open_mode,
            pipe_mode,
            max_instances,
            PIPE_BUFFER_SIZE,
            PIPE_BUFFER_SIZE,
            PIPE_DEFAULT_TIMEOUT_MS,
            &sa,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(handle)
}

pub(super) struct Listener {
    endpoint: String,
    wide_name: Vec<u16>,
    sddl: String,
    first_handle: Mutex<Option<usize>>,
}

impl Listener {
    pub(super) fn bind(state_dir: &Path, pid: u32) -> io::Result<Self> {
        let suffix = random_hex(4)?;
        Self::bind_named(windows_pipe_name(state_dir, pid, &suffix))
    }

    pub(super) fn bind_named(endpoint: String) -> io::Result<Self> {
        let wide_name = encode_wide(&endpoint);
        let user_sid = current_user_sid_string()?;
        let sddl = build_windows_pipe_sddl(&user_sid)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let sd = security_descriptor_from_sddl(&sddl)?;
        let first = create_pipe_instance(&wide_name, &sd, true)?;
        Ok(Self {
            endpoint,
            wide_name,
            sddl,
            first_handle: Mutex::new(Some(first as usize)),
        })
    }

    pub(super) fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub(super) fn accept(&self, stopped: &AtomicBool) -> io::Result<Option<Stream>> {
        let handle = if let Some(h) = self.first_handle.lock().unwrap().take() {
            h as HANDLE
        } else {
            let sd = security_descriptor_from_sddl(&self.sddl)?;
            create_pipe_instance(&self.wide_name, &sd, false)?
        };

        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() {
            let err = io::Error::last_os_error();
            unsafe {
                CloseHandle(handle);
            }
            return Err(err);
        }

        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;

        let ok = unsafe { ConnectNamedPipe(handle, &mut overlapped) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if code == ERROR_PIPE_CONNECTED {
                // Client connected before ConnectNamedPipe was called.
            } else if code == ERROR_IO_PENDING {
                loop {
                    let wait = unsafe { WaitForSingleObject(event, 100) };
                    if wait == WAIT_OBJECT_0 {
                        let mut transferred = 0u32;
                        let res = unsafe {
                            GetOverlappedResult(handle, &overlapped, &mut transferred, 0)
                        };
                        if res == 0 {
                            let err = io::Error::last_os_error();
                            unsafe {
                                CloseHandle(event);
                                CloseHandle(handle);
                            }
                            return Err(err);
                        }
                        break;
                    }
                    if wait == WAIT_TIMEOUT {
                        if stopped.load(Ordering::Acquire) {
                            unsafe {
                                CancelIoEx(handle, &overlapped);
                                let mut transferred = 0u32;
                                GetOverlappedResult(handle, &overlapped, &mut transferred, 1);
                                CloseHandle(event);
                                CloseHandle(handle);
                            }
                            return Ok(None);
                        }
                        continue;
                    }
                    let err = io::Error::last_os_error();
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        CloseHandle(event);
                        CloseHandle(handle);
                    }
                    return Err(err);
                }
            } else {
                let err = io::Error::from_raw_os_error(code as i32);
                unsafe {
                    CloseHandle(event);
                    CloseHandle(handle);
                }
                return Err(err);
            }
        }

        unsafe {
            CloseHandle(event);
        }
        Ok(Some(Stream::new(handle, true)))
    }

    pub(super) fn cleanup(&self) {
        if let Some(h) = self.first_handle.lock().unwrap().take() {
            unsafe {
                CloseHandle(h as HANDLE);
            }
        }
    }
}

struct PipeInner {
    handle: usize,
    is_server: bool,
    read_timeout: Mutex<Option<Duration>>,
    write_timeout: Mutex<Option<Duration>>,
}

impl Drop for PipeInner {
    fn drop(&mut self) {
        let handle = self.handle as HANDLE;
        unsafe {
            if self.is_server {
                DisconnectNamedPipe(handle);
            }
            CloseHandle(handle);
        }
    }
}

pub(super) struct Stream {
    inner: Arc<PipeInner>,
}

impl Stream {
    fn new(handle: HANDLE, is_server: bool) -> Self {
        Self {
            inner: Arc::new(PipeInner {
                handle: handle as usize,
                is_server,
                read_timeout: Mutex::new(None),
                write_timeout: Mutex::new(None),
            }),
        }
    }

    fn wait_overlapped(
        &self,
        overlapped: &mut OVERLAPPED,
        event: HANDLE,
        timeout: Option<Duration>,
        eof_on_disconnect: bool,
    ) -> io::Result<u32> {
        let handle = self.inner.handle as HANDLE;
        let timeout_ms = timeout
            .map(|d| d.as_millis().min(u32::MAX as u128) as u32)
            .unwrap_or(u32::MAX);
        let wait = unsafe { WaitForSingleObject(event, timeout_ms) };
        if wait == WAIT_OBJECT_0 {
            let mut transferred = 0u32;
            let ok = unsafe { GetOverlappedResult(handle, overlapped, &mut transferred, 0) };
            if ok == 0 {
                let code = unsafe { GetLastError() };
                if is_pipe_disconnected(code) {
                    return if eof_on_disconnect {
                        Ok(0)
                    } else {
                        Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
                    };
                }
                return Err(io::Error::from_raw_os_error(code as i32));
            }
            return Ok(transferred);
        }
        if wait == WAIT_TIMEOUT {
            unsafe {
                CancelIoEx(handle, overlapped);
                let mut transferred = 0u32;
                GetOverlappedResult(handle, overlapped, &mut transferred, 1);
            }
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "named pipe I/O timed out",
            ));
        }
        Err(io::Error::last_os_error())
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let handle = self.inner.handle as HANDLE;
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut read_bytes = 0u32;
        let to_read = buf.len().min(u32::MAX as usize) as u32;
        let ok = unsafe {
            ReadFile(
                handle,
                buf.as_mut_ptr(),
                to_read,
                &mut read_bytes,
                &mut overlapped,
            )
        };
        let result = if ok != 0 {
            Ok(read_bytes as usize)
        } else {
            let code = unsafe { GetLastError() };
            if code == ERROR_IO_PENDING {
                let timeout = *self.inner.read_timeout.lock().unwrap();
                self.wait_overlapped(&mut overlapped, event, timeout, true)
                    .map(|n| n as usize)
            } else if is_pipe_disconnected(code) {
                Ok(0)
            } else if code == ERROR_OPERATION_ABORTED {
                Err(io::Error::new(io::ErrorKind::TimedOut, "read aborted"))
            } else {
                Err(io::Error::from_raw_os_error(code as i32))
            }
        };
        unsafe {
            CloseHandle(event);
        }
        result
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let handle = self.inner.handle as HANDLE;
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut written = 0u32;
        let to_write = buf.len().min(u32::MAX as usize) as u32;
        let ok = unsafe {
            WriteFile(
                handle,
                buf.as_ptr(),
                to_write,
                &mut written,
                &mut overlapped,
            )
        };
        let result = if ok != 0 {
            Ok(written as usize)
        } else {
            let code = unsafe { GetLastError() };
            if code == ERROR_IO_PENDING {
                let timeout = *self.inner.write_timeout.lock().unwrap();
                self.wait_overlapped(&mut overlapped, event, timeout, false)
                    .map(|n| n as usize)
            } else if is_pipe_disconnected(code) {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
            } else {
                Err(io::Error::from_raw_os_error(code as i32))
            }
        };
        unsafe {
            CloseHandle(event);
        }
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        let handle = self.inner.handle as HANDLE;
        let ok = unsafe { FlushFileBuffers(handle) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            if is_pipe_disconnected(code) {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"));
            }
        }
        Ok(())
    }
}

impl PlatformStream for Stream {
    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            inner: Arc::clone(&self.inner),
        })
    }

    fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        *self.inner.read_timeout.lock().unwrap() = dur;
        Ok(())
    }

    fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        *self.inner.write_timeout.lock().unwrap() = dur;
        Ok(())
    }

    fn has_pending_bytes(&self) -> io::Result<bool> {
        let mut avail = 0u32;
        let ok = unsafe {
            PeekNamedPipe(
                self.inner.handle as HANDLE,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut avail,
                ptr::null_mut(),
            )
        };
        if ok != 0 {
            return Ok(avail > 0);
        }
        let code = unsafe { GetLastError() };
        if is_pipe_disconnected(code) {
            return Ok(false);
        }
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

pub(super) fn connect(endpoint: &str, timeout: Duration) -> io::Result<Stream> {
    connect_with_flags(endpoint, timeout, 0)
}

#[cfg(test)]
pub(super) fn connect_verified(endpoint: &str, timeout: Duration) -> io::Result<Stream> {
    use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    connect_with_flags(endpoint, timeout, SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
}

fn connect_with_flags(endpoint: &str, timeout: Duration, flags: u32) -> io::Result<Stream> {
    let wide = encode_wide(endpoint);
    let deadline = Instant::now() + timeout;
    loop {
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | flags,
                ptr::null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
            return Ok(Stream::new(handle, false));
        }
        let code = unsafe { GetLastError() };
        if code == ERROR_FILE_NOT_FOUND {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "live CLI pipe not found",
            ));
        }
        if code == ERROR_PIPE_BUSY {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timed out waiting for live CLI pipe",
                ));
            };
            let wait_ms = remaining.as_millis().clamp(1, u32::MAX as u128) as u32;
            unsafe {
                WaitNamedPipeW(wide.as_ptr(), wait_ms);
            }
            continue;
        }
        return Err(io::Error::from_raw_os_error(code as i32));
    }
}

pub(super) fn wake_listener(_endpoint: &str) {
    // Accept loop waits on the overlapped event in 100ms slices and cancels cleanly on stop.
}

pub(super) fn cleanup_endpoint(_endpoint: &str) {
    // Windows Named Pipes are removed automatically when the last handle closes.
}

pub(super) fn write_private_atomic(dir: &Path, file_name: &str, bytes: &[u8]) -> io::Result<()> {
    let user_sid = current_user_sid_string()?;
    let sddl = build_windows_file_sddl(&user_sid)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let sd = security_descriptor_from_sddl(&sddl)?;
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.ptr,
        bInheritHandle: 0,
    };

    let suffix = random_hex(6)?;
    let tmp_path = dir.join(format!(".{file_name}.tmp-{}-{suffix}", std::process::id()));
    let dst_path = dir.join(file_name);
    let wide_tmp = encode_wide(&tmp_path);

    let handle = unsafe {
        CreateFileW(
            wide_tmp.as_ptr(),
            GENERIC_WRITE,
            0,
            &sa,
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(io::Error::last_os_error());
    }

    let mut written_total = 0usize;
    while written_total < bytes.len() {
        let mut written = 0u32;
        let chunk = (bytes.len() - written_total).min(u32::MAX as usize) as u32;
        let ok = unsafe {
            WriteFile(
                handle,
                bytes.as_ptr().add(written_total),
                chunk,
                &mut written,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            let err = io::Error::last_os_error();
            unsafe {
                CloseHandle(handle);
            }
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        written_total += written as usize;
    }
    unsafe {
        FlushFileBuffers(handle);
        CloseHandle(handle);
    }

    if let Err(err) = fs::rename(&tmp_path, &dst_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}
