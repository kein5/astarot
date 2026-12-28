//! Unix domain socket transport for live CLI control (Linux / Unix).

use super::{PlatformStream, random_hex, state_dir_hash16};
use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        io::AsRawFd,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub(super) const TRANSPORT_NAME: &str = "unix";

/// Maximum safe `sun_path` length on Linux (108 bytes including NUL).
const MAX_UNIX_SOCKET_PATH_BYTES: usize = 96;

pub(super) struct Listener {
    inner: UnixListener,
    endpoint: String,
    identity: Option<(u64, u64)>,
}

impl Listener {
    pub(super) fn bind(state_dir: &Path, pid: u32) -> io::Result<Self> {
        let hash16 = state_dir_hash16(state_dir);
        let socket_path = select_socket_path(&hash16, pid)?;
        Self::bind_socket(&socket_path, false)
    }

    pub(super) fn bind_path(socket_path: &Path) -> io::Result<Self> {
        let Some(parent) = socket_path.parent() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unix socket path must have a parent directory",
            ));
        };
        let uid = unsafe { libc::geteuid() };
        ensure_private_dir(parent, uid)?;
        if socket_path.as_os_str().as_encoded_bytes().len() >= MAX_UNIX_SOCKET_PATH_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unix socket path exceeds safe sun_path limit",
            ));
        }
        Self::bind_socket(socket_path, true)
    }

    fn bind_socket(socket_path: &Path, check_live: bool) -> io::Result<Self> {
        let _lock = if check_live {
            Some(lock_bind_path(socket_path)?)
        } else {
            None
        };
        match fs::symlink_metadata(socket_path) {
            Ok(meta) if meta.file_type().is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "unix socket path is a directory",
                ));
            }
            Ok(meta) if check_live => {
                if !meta.file_type().is_socket() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "unix socket path already exists and is not a socket",
                    ));
                }
                match UnixStream::connect(socket_path) {
                    Ok(stream) => {
                        drop(stream);
                        return Err(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            "unix socket is already active",
                        ));
                    }
                    Err(err) if err.kind() == io::ErrorKind::ConnectionRefused => {
                        fs::remove_file(socket_path)?;
                    }
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
            }
            Ok(_) => {
                let _ = fs::remove_file(socket_path);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let inner = UnixListener::bind(socket_path)?;
        fs::set_permissions(socket_path, fs::Permissions::from_mode(0o600))?;
        let identity = fs::symlink_metadata(socket_path)
            .ok()
            .map(|meta| (meta.dev(), meta.ino()));
        inner.set_nonblocking(true)?;
        Ok(Self {
            inner,
            endpoint: socket_path.to_string_lossy().into_owned(),
            identity,
        })
    }

    pub(super) fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub(super) fn accept(&self, stopped: &AtomicBool) -> io::Result<Option<Stream>> {
        let mut pfd = libc::pollfd {
            fd: self.inner.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, 100) };
        if rc == 0 || stopped.load(Ordering::Acquire) {
            return Ok(None);
        }
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                return Ok(None);
            }
            return Err(err);
        }
        match self.inner.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false)?;
                verify_peer_uid(&stream)?;
                Ok(Some(Stream(stream)))
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(err) => Err(err),
        }
    }

    pub(super) fn cleanup(&self) {
        if let Some((dev, ino)) = self.identity {
            if let Ok(meta) = fs::symlink_metadata(&self.endpoint) {
                if (meta.dev(), meta.ino()) != (dev, ino) {
                    return;
                }
            } else {
                return;
            }
        }
        cleanup_endpoint(&self.endpoint);
    }
}

pub(super) struct Stream(UnixStream);

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl PlatformStream for Stream {
    fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(Stream)
    }

    fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(dur)
    }

    fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(dur)
    }

    fn has_pending_bytes(&self) -> io::Result<bool> {
        let mut byte = 0u8;
        loop {
            let rc = unsafe {
                libc::recv(
                    self.0.as_raw_fd(),
                    (&mut byte as *mut u8).cast::<libc::c_void>(),
                    1,
                    libc::MSG_PEEK | libc::MSG_DONTWAIT,
                )
            };
            if rc > 0 {
                return Ok(true);
            }
            if rc == 0 {
                return Ok(false);
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if err.kind() == io::ErrorKind::WouldBlock {
                return Ok(false);
            }
            return Err(err);
        }
    }
}

pub(super) fn connect(endpoint: &str, timeout: Duration) -> io::Result<Stream> {
    let stream = UnixStream::connect(endpoint)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    Ok(Stream(stream))
}

pub(super) fn wake_listener(_endpoint: &str) {
    // Accept loop uses `poll(..., 100ms)` so shutdown wakes promptly without self-connecting.
}

pub(super) fn cleanup_endpoint(endpoint: &str) {
    let _ = fs::remove_file(endpoint);
}

pub(super) fn write_private_atomic(dir: &Path, file_name: &str, bytes: &[u8]) -> io::Result<()> {
    let suffix = random_hex(6)?;
    let tmp_path = dir.join(format!(".{file_name}.tmp-{}-{suffix}", std::process::id()));
    let dst_path = dir.join(file_name);
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
    if let Err(err) = fs::rename(&tmp_path, &dst_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn select_socket_path(hash16: &str, pid: u32) -> io::Result<PathBuf> {
    let filename = format!("live-{hash16}-{pid}.sock");
    let uid = unsafe { libc::geteuid() };

    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR")
        && !xdg.is_empty()
    {
        let dir = PathBuf::from(&xdg).join("astarot");
        let candidate = dir.join(&filename);
        if candidate.to_string_lossy().len() <= MAX_UNIX_SOCKET_PATH_BYTES
            && ensure_private_dir(&dir, uid).is_ok()
        {
            return Ok(candidate);
        }
    }

    let fallback_dir = std::env::temp_dir().join(format!("astarot-uid-{uid}"));
    ensure_private_dir(&fallback_dir, uid)?;
    let candidate = fallback_dir.join(&filename);
    if candidate.to_string_lossy().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
        return Ok(candidate);
    }
    let short_dir = PathBuf::from(format!("/tmp/astarot-{uid}"));
    ensure_private_dir(&short_dir, uid)?;
    Ok(short_dir.join(&filename))
}

fn ensure_private_dir(dir: &Path, expected_uid: u32) -> io::Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "live socket directory is not a private directory",
                ));
            }
            if meta.uid() != expected_uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "live socket directory is owned by another user",
                ));
            }
            if (meta.mode() & 0o077) != 0 {
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            Ok(())
        }
        Err(err) => Err(err),
    }
}

#[cfg(target_os = "linux")]
fn verify_peer_uid(stream: &UnixStream) -> io::Result<()> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    let expected = unsafe { libc::geteuid() };
    if cred.uid != expected {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("peer uid {} does not match server uid {expected}", cred.uid),
        ));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn verify_peer_uid(stream: &UnixStream) -> io::Result<()> {
    let mut euid: libc::uid_t = u32::MAX;
    let mut egid: libc::gid_t = u32::MAX;
    let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut euid, &mut egid) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    let expected = unsafe { libc::geteuid() };
    if euid != expected {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("peer uid {euid} does not match server uid {expected}"),
        ));
    }
    Ok(())
}

struct BindLock(fs::File);

impl Drop for BindLock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Serializes fixed-path socket check, stale unlink, and bind across processes on the same machine.
fn lock_bind_path(socket_path: &Path) -> io::Result<BindLock> {
    let mut lock_name = socket_path.as_os_str().to_os_string();
    lock_name.push(".lock");
    let lock_path = PathBuf::from(lock_name);
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&lock_path)?;
    loop {
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc == 0 {
            return Ok(BindLock(file));
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err);
    }
}

/// Connects to a local Unix domain socket and verifies the server's peer UID.
#[cfg(test)]
pub(super) fn connect_verified(path: &Path, timeout: Duration) -> io::Result<Stream> {
    let stream = UnixStream::connect(path)?;
    verify_peer_uid(&stream)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    Ok(Stream(stream))
}
