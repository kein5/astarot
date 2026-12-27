//! One owner per download root, across processes and interrupted runs.
//!
//! The owner holds an OS lock on the root's `.download.lock` (`flock` on the whole file; on
//! Windows a lock on its first byte). Any other lease of the same root, whether in another
//! process or in this one, finds the root busy until the owner lets go.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::catalog::Model;
use super::Error;
use crate::json::{Json, Object};
use astarot_app_identity::MODEL_DOWNLOAD_OWNER as PRODUCT;

pub const LOCK_NAME: &str = ".download.lock";
/// How long [`RootLease::acquire`] waits for another owner to let go before it answers
/// `download_busy`. On Linux a child that another thread of this process is starting holds a
/// copy of the lock from its fork until its exec (the app starts its workers and servers that
/// way, `crate::process`), so a lease taken again right after its close can find the lock held
/// for a few milliseconds.
const BUSY_WAIT: Duration = Duration::from_secs(1);
/// How often a waiting lease tries again.
const BUSY_POLL: Duration = Duration::from_millis(10);
const MARKER: &str = "owner.json";
const MARKER_LIMIT: u64 = 4096;

/// The exclusive lease on a download root, held until [`RootLease::close`] or drop.
pub struct RootLease {
    path: PathBuf,
    file: Option<File>,
}

impl RootLease {
    pub fn new(root: &Path) -> Self {
        RootLease { path: root.join(LOCK_NAME), file: None }
    }

    /// Takes the lease. Another owner: waits for it at most one second (`BUSY_WAIT`), then
    /// `download_busy`.
    /// A lock path that is not a regular file: `unsafe_destination`.
    pub fn acquire(&mut self) -> Result<(), Error> {
        self.acquire_within(BUSY_WAIT)
    }

    /// [`RootLease::acquire`], waiting at most `wait` for another owner.
    fn acquire_within(&mut self, wait: Duration) -> Result<(), Error> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = options.open(&self.path).map_err(Error::Io)?;
        if !file.metadata().map_err(Error::Io)?.file_type().is_file() {
            return Err(Error::Code("unsafe_destination"));
        }
        let deadline = Instant::now() + wait;
        loop {
            match lock(&mut file) {
                Err(error) if error.code() == Some("download_busy") && Instant::now() < deadline => {
                    thread::sleep(BUSY_POLL.min(deadline.saturating_duration_since(Instant::now())));
                }
                result => break result?,
            }
        }
        self.file = Some(file);
        Ok(())
    }

    pub fn close(&mut self) {
        // Closing the handle releases the lock.
        self.file = None;
    }
}

#[cfg(unix)]
fn lock(file: &mut File) -> Result<(), Error> {
    use std::os::fd::AsRawFd;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::EWOULDBLOCK) | Some(libc::EACCES) => Err(Error::Code("download_busy")),
        _ => Err(Error::Io(error)),
    }
}

#[cfg(windows)]
fn lock(file: &mut File) -> Result<(), Error> {
    use std::io::{Seek, SeekFrom};
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, HANDLE};
    use windows_sys::Win32::Storage::FileSystem::{LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY};
    use windows_sys::Win32::System::IO::OVERLAPPED;
    // msvcrt.locking locks bytes from the current position; Python wrote one byte first.
    if file.metadata().map_err(Error::Io)?.len() == 0 {
        file.write_all(b"\0").map_err(Error::Io)?;
        file.seek(SeekFrom::Start(0)).map_err(Error::Io)?;
    }
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    let done = unsafe { LockFileEx(file.as_raw_handle() as HANDLE, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &mut overlapped) };
    if done != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) || error.raw_os_error() == Some(33) {
        Err(Error::Code("download_busy"))
    } else {
        Err(Error::Io(error))
    }
}

/// The marker a staging directory carries, as Python's `mark_owned` writes it, naming `product`.
fn marker(product: &str, entry: &Model, directory: &str) -> Object {
    Object::new()
        .with("product", product)
        .with("id", entry.id.as_str())
        .with("revision", entry.revision.as_str())
        .with("files", entry.artifacts.iter().map(|a| Json::from(a.filename.as_str())).collect::<Vec<_>>())
        .with("directory", directory)
}

/// Writes `owner.json` (never over an existing one) and makes it durable.
pub fn mark_owned(path: &Path, entry: &Model) -> Result<(), Error> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let text = Json::from(marker(PRODUCT.current(), entry, name)).to_python_default();
    let mut out = OpenOptions::new().write(true).create_new(true).open(path.join(MARKER)).map_err(Error::Io)?;
    out.write_all(text.as_bytes()).map_err(Error::Io)?;
    out.flush().map_err(Error::Io)?;
    out.sync_all().map_err(Error::Io)
}

fn is_partial_name(name: &str) -> bool {
    name.strip_prefix(".partial-").is_some_and(|rest| rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// Removes staging directories an interrupted owner left behind. The caller holds the lease.
///
/// Only a `.partial-<32 hex>` directory whose marker names an entry of `entries` exactly, and
/// that holds nothing but that entry's files, the marker and the receipt (all regular files),
/// is removed. Links are never followed and anything unrecognized stays. A directory that cannot
/// be read or removed now, as when another program has a file in it open on Windows, stays for
/// the next owner and does not stop this one.
pub fn recover_owned(root: &Path, entries: &[Model], extra_files: &[&str]) -> Result<(), Error> {
    let listing = match fs::read_dir(root) {
        Ok(listing) => listing,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error::Io(e)),
    };
    for item in listing {
        let item = item.map_err(Error::Io)?;
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with(".partial-") {
            continue;
        }
        let _ = recover_one(&item.path(), name, entries, extra_files);
    }
    Ok(())
}

/// Removes the staging directory of a job that publishes nothing. While a file in it cannot be
/// removed the marker stays, so that [`recover_owned`] can finish later.
pub fn discard(path: &Path) -> Result<(), Error> {
    let children = fs::read_dir(path).and_then(|items| items.map(|item| Ok(item?.path())).collect()).map_err(Error::Io)?;
    remove_owned_files(children)?;
    fs::remove_dir_all(path).map_err(Error::Io)
}

const SKIP: Error = Error::Code("skip");

/// The marker of `path` as an object, or `skip` when there is none that could be one.
fn read_marker(path: &Path) -> Result<Object, Error> {
    let marker_path = path.join(MARKER);
    let meta = fs::symlink_metadata(&marker_path).map_err(Error::Io)?;
    if !meta.file_type().is_file() || fs::metadata(&marker_path).map_err(Error::Io)?.len() > MARKER_LIMIT {
        return Err(SKIP);
    }
    let text = fs::read(&marker_path).map_err(Error::Io)?;
    let data = Json::parse_slice(&text).map_err(|_| SKIP)?;
    data.as_object().cloned().ok_or(SKIP)
}

/// Moves a published entry whose files failed their check out of the way, so that it can be
/// downloaded again. Answers whether it moved.
///
/// Only a folder this app wrote is moved: its marker names `entry` exactly and the staging name
/// it was published from, and it holds nothing but the entry's files, the marker and the receipt
/// (all regular files). It goes back to that staging name, which makes it what an interrupted
/// download leaves, and is removed by the same rule as [`recover_owned`]; if the process stops in
/// between, the next owner of the root removes it. Anything else stays where it is (`false`), as
/// does a folder that cannot be moved now (a file in use on Windows). The caller holds the lease.
pub fn reclaim_published(root: &Path, destination: &Path, entry: &Model) -> Result<bool, Error> {
    let entries = std::slice::from_ref(entry);
    let name = match read_marker(destination) {
        Ok(data) => match data.get("directory").and_then(Json::as_str) {
            Some(name) if is_partial_name(name) => name.to_string(),
            _ => return Ok(false),
        },
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(Error::Code("skip")) => return Ok(false),
        Err(error) => return Err(error),
    };
    match check_owned(destination, &name, entries, &[]) {
        Ok(_) => {}
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(Error::Code("skip")) => return Ok(false),
        Err(error) => return Err(error),
    }
    let aside = root.join(&name);
    if !can_move_aside(fs::symlink_metadata(&aside)) || fs::rename(destination, &aside).is_err() {
        return Ok(false);
    }
    // A failure here leaves a staging folder the next owner of the root removes.
    let _ = recover_one(&aside, &name, entries, &[]);
    Ok(true)
}

fn can_move_aside(metadata: io::Result<fs::Metadata>) -> bool {
    matches!(metadata, Err(e) if e.kind() == io::ErrorKind::NotFound)
}

fn recover_one(path: &Path, name: &str, entries: &[Model], extra_files: &[&str]) -> Result<(), Error> {
    if !is_partial_name(name) || !fs::symlink_metadata(path).map_err(Error::Io)?.file_type().is_dir() {
        return Err(SKIP);
    }
    let children = check_owned(path, name, entries, extra_files)?;
    remove_owned_files(children)?;
    fs::remove_dir(path).map_err(Error::Io)
}

fn remove_owned_files(mut children: Vec<PathBuf>) -> Result<(), Error> {
    children.sort_unstable_by_key(|child| child.ends_with(MARKER));
    for child in children {
        fs::remove_file(child).map_err(Error::Io)?;
    }
    Ok(())
}

/// The children of `path` when its marker names an entry of `entries` and the staging name
/// `name` exactly, and every child is a regular file the entry owns. `skip` otherwise.
///
/// The marker's product may have either spelling (ADR-014, 2.11): this build writes the ASTAROT
/// one, and takes back what a 0.5.x build left under the VRCT-VOX one.
fn check_owned(path: &Path, name: &str, entries: &[Model], extra_files: &[&str]) -> Result<Vec<PathBuf>, Error> {
    let data = read_marker(path)?;
    let entry = data.get("id").and_then(Json::as_str).and_then(|id| entries.iter().find(|e| e.id == id)).ok_or(SKIP)?;
    let product = data.get("product").and_then(Json::as_str).filter(|product| PRODUCT.accepts(product)).ok_or(SKIP)?;
    if !data.same_as(&marker(product, entry, name)) {
        return Err(SKIP);
    }
    let mut children = Vec::new();
    for child in fs::read_dir(path).map_err(Error::Io)? {
        children.push(child.map_err(Error::Io)?);
    }
    for child in &children {
        let child_name = child.file_name();
        let child_name = child_name.to_str().unwrap_or_default();
        let allowed = child_name == MARKER || child_name == "receipt.json" || extra_files.contains(&child_name) || entry.artifacts.iter().any(|a| a.filename == child_name);
        if !allowed || !fs::symlink_metadata(child.path()).map_err(Error::Io)?.file_type().is_file() {
            return Err(SKIP);
        }
    }
    Ok(children.iter().map(fs::DirEntry::path).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_staging_path_allows_a_move() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!can_move_aside(fs::symlink_metadata(dir.path())));
        assert!(!can_move_aside(Err(io::ErrorKind::PermissionDenied.into())));
        assert!(can_move_aside(fs::symlink_metadata(dir.path().join("missing"))));
    }

    #[test]
    fn a_failed_cleanup_keeps_the_marker_for_the_next_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join(MARKER);
        let model = dir.path().join("model.gguf");
        fs::write(&marker, b"owner").unwrap();
        let result = remove_owned_files(vec![marker.clone(), model.clone()]);
        assert!(matches!(result, Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound));
        assert_eq!(fs::read(&marker).unwrap(), b"owner");

        fs::write(&model, b"model").unwrap();
        remove_owned_files(vec![marker, model]).unwrap();
        assert!(fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    fn busy(result: Result<(), Error>) -> bool {
        matches!(&result, Err(error) if error.code() == Some("download_busy"))
    }

    #[test]
    fn a_lease_its_owner_lets_go_of_while_it_waits_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let mut owner = RootLease::new(dir.path());
        owner.acquire().unwrap();
        let mut lease = RootLease::new(dir.path());
        assert!(busy(lease.acquire_within(Duration::ZERO)));
        let closer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            owner.close();
        });
        lease.acquire().unwrap();
        closer.join().unwrap();
    }

    #[test]
    fn a_lease_held_past_the_wait_is_busy() {
        let dir = tempfile::tempdir().unwrap();
        let mut owner = RootLease::new(dir.path());
        owner.acquire().unwrap();
        let mut lease = RootLease::new(dir.path());
        let wait = Duration::from_millis(100);
        let started = Instant::now();
        assert!(busy(lease.acquire_within(wait)));
        assert!(started.elapsed() >= wait, "answered busy after {:?}", started.elapsed());
        owner.close();
        lease.acquire().unwrap();
    }

    /// A child that another thread starts holds a copy of the lock from its fork until its
    /// exec. A lease taken again meanwhile waits for the exec instead of answering busy.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_child_forked_while_the_lease_was_held_does_not_keep_it_busy() {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        let dir = tempfile::tempdir().unwrap();
        let mut lease = RootLease::new(dir.path());
        lease.acquire().unwrap();
        // The child says it has been forked, then waits for a word (10 s at most) before its exec.
        let (mut forked, forked_end) = io::pipe().unwrap();
        let (go_end, mut go) = io::pipe().unwrap();
        let (forked_fd, go_fd) = (forked_end.as_raw_fd(), go_end.as_raw_fd());
        let mut command = Command::new("true");
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // Runs in the child between fork and exec: only async-signal-safe calls.
        unsafe {
            command.pre_exec(move || {
                libc::write(forked_fd, b"f".as_ptr().cast(), 1);
                let mut word = libc::pollfd { fd: go_fd, events: libc::POLLIN, revents: 0 };
                libc::poll(&mut word, 1, 10_000);
                Ok(())
            });
        }
        let starter = thread::spawn(move || {
            let spawned = command.spawn();
            // spawn returns after the exec, or after a failure that may come before any fork: closing
            // this end then turns a child that never said "f" into an end of file for the reader.
            drop(forked_end);
            spawned.and_then(|mut child| child.wait())
        });
        forked.read_exact(&mut [0]).expect("the child was forked");

        lease.close();
        assert!(busy(lease.acquire_within(Duration::ZERO)), "the forked child holds no copy of the lock");
        go.write_all(b"g").unwrap();
        lease.acquire().unwrap();
        assert!(starter.join().unwrap().unwrap().success());
        drop(go_end);
    }

    fn sample_model() -> Model {
        use super::super::catalog::Artifact;
        Model {
            id: "sample-q8".into(),
            target: "asr".into(),
            name: "Sample".into(),
            provider: "Test".into(),
            repo: "owner/repo".into(),
            revision: "0123456789abcdef0123456789abcdef01234567".into(),
            license: "MIT".into(),
            licenses: vec![],
            notice: "asr".into(),
            artifacts: vec![
                Artifact { filename: "a.gguf".into(), size: 1, sha256: "0".repeat(64), role: "model".into(), remote: None },
                Artifact { filename: "b.index".into(), size: 1, sha256: "1".repeat(64), role: "index".into(), remote: None },
            ],
        }
    }

    #[test]
    fn partial_directory_name_requires_exact_prefix_and_32_lowercase_hex_digits() {
        assert!(is_partial_name(".partial-0123456789abcdef0123456789abcdef"));
        for bad in [
            "",
            ".partial-",
            ".partial-0123456789abcdef0123456789abcde",
            ".partial-0123456789abcdef0123456789abcdef0",
            ".Partial-0123456789abcdef0123456789abcdef",
            ".partial_0123456789abcdef0123456789abcdef",
            "x.partial-0123456789abcdef0123456789abcdef",
            ".partial-A123456789abcdef0123456789abcdef",
            ".partial-0123456789abcdef0123456789abcdeg",
            ".partial-0123456789abcdeF0123456789abcdef",
            ".partial-/123456789abcdef0123456789abcdef",
            ".partial-:123456789abcdef0123456789abcdef",
            ".partial-é23456789abcdef0123456789abcdef",
        ] {
            assert!(!is_partial_name(bad), "{bad}");
        }
    }

    #[test]
    fn check_owned_verifies_extra_files_regular_types_and_exact_marker_fields() {
        let dir = tempfile::tempdir().unwrap();
        let name = ".partial-0123456789abcdef0123456789abcdef";
        let staging = dir.path().join(name);
        fs::create_dir(&staging).unwrap();
        let entry = sample_model();
        mark_owned(&staging, &entry).unwrap();
        fs::write(staging.join("a.gguf"), b"a").unwrap();
        fs::write(staging.join("b.index"), b"b").unwrap();
        fs::write(staging.join("side"), b"s").unwrap();

        // Extra file is allowed only when listed in extra_files.
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &[]).is_err());
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &["x", "side"]).is_ok());

        // Non-regular entry under an allowed name is rejected.
        fs::remove_file(staging.join("side")).unwrap();
        fs::create_dir(staging.join("side")).unwrap();
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &["side"]).is_err());
        fs::remove_dir(staging.join("side")).unwrap();

        // Marker must match revision, directory, product, and exact file list order and entries.
        let write_marker = |obj: Object| {
            fs::write(staging.join(MARKER), Json::from(obj).to_python_default()).unwrap();
        };
        let base = || marker(PRODUCT.current(), &entry, name);

        let mut wrong_rev = base();
        wrong_rev.insert("revision", "ffffffffffffffffffffffffffffffffffffffff");
        write_marker(wrong_rev);
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &[]).is_err());

        let mut wrong_dir = base();
        wrong_dir.insert("directory", ".partial-ffffffffffffffffffffffffffffffff");
        write_marker(wrong_dir);
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &[]).is_err());

        let mut reordered_files = base();
        reordered_files.insert("files", vec![Json::from("b.index"), Json::from("a.gguf")]);
        write_marker(reordered_files);
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &[]).is_err());

        let mut duplicate_files = base();
        duplicate_files.insert("files", vec![Json::from("a.gguf"), Json::from("a.gguf")]);
        write_marker(duplicate_files);
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &[]).is_err());

        let mut extra_field = base();
        extra_field.insert("extra", "1");
        write_marker(extra_field);
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &[]).is_err());

        write_marker(base());
        assert!(check_owned(&staging, name, std::slice::from_ref(&entry), &[]).is_ok());
    }

    #[test]
    fn reclaim_published_rejects_non_partial_directory_names_and_rename_failures() {
        let dir = tempfile::tempdir().unwrap();
        let entry = sample_model();

        // A marker naming a non-partial directory is left untouched.
        let dest = dir.path().join("published");
        fs::create_dir(&dest).unwrap();
        let bad_marker = marker(PRODUCT.current(), &entry, "not-a-partial-dir");
        fs::write(dest.join(MARKER), Json::from(bad_marker).to_python_default()).unwrap();
        fs::write(dest.join("a.gguf"), b"a").unwrap();
        assert!(!reclaim_published(dir.path(), &dest, &entry).unwrap());
        assert!(dest.exists());

        // When rename fails even though the aside path does not exist, reclaim returns Ok(false).
        let name = ".partial-0123456789abcdef0123456789abcdef";
        let dest2 = dir.path().join("published2");
        fs::create_dir(&dest2).unwrap();
        let good_marker = marker(PRODUCT.current(), &entry, name);
        fs::write(dest2.join(MARKER), Json::from(good_marker).to_python_default()).unwrap();
        fs::write(dest2.join("a.gguf"), b"a").unwrap();
        let missing_root = dir.path().join("no-such-root");
        assert!(!reclaim_published(&missing_root, &dest2, &entry).unwrap());
        assert!(dest2.exists());
    }
}
