//! File verification shared by catalog and built-in model transactions ([`verification.py`]).
//!
//! [`verification.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/verification.py

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::Error;

pub const CHUNK: usize = 1024 * 1024;

/// Opens a regular file without following a link at its own name (`O_NOFOLLOW` where the
/// system has it; on Windows the type was checked just before, as in Python).
pub(crate) fn open_regular(path: &Path) -> std::io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

/// Checks that `path` is a regular file of exactly `size` bytes whose SHA-256 is `sha256`.
/// `checkpoint` runs before, between blocks and after, so a cancel stops a long hash.
///
/// Errors: `unsafe_destination` (not a regular file), `size_mismatch`, `hash_mismatch`, an
/// I/O error (a missing file among them), or whatever `checkpoint` returns.
pub fn verify_file<E: From<Error>>(path: &Path, size: u64, sha256: &str, mut checkpoint: impl FnMut() -> Result<(), E>) -> Result<(), E> {
    verify_file_chunked(path, size, sha256, &mut checkpoint, &mut |_| {}, CHUNK)
}

/// [`verify_file`] in blocks of `chunk` bytes. `read` is told the bytes of each block once it is
/// hashed, so a job can show how far a long hash has come.
pub(crate) fn verify_file_chunked<E: From<Error>>(path: &Path, size: u64, sha256: &str, checkpoint: &mut impl FnMut() -> Result<(), E>, read: &mut impl FnMut(u64), chunk: usize) -> Result<(), E> {
    checkpoint()?;
    let meta = fs::symlink_metadata(path).map_err(Error::Io)?;
    if !meta.file_type().is_file() {
        return Err(Error::Code("unsafe_destination").into());
    }
    let file = open_regular(path).map_err(Error::Io)?;
    if file.metadata().map_err(Error::Io)?.len() != size {
        return Err(Error::Code("size_mismatch").into());
    }
    verify_reader_chunked(file, sha256, checkpoint, read, chunk)
}

fn verify_reader_chunked<E: From<Error>>(mut file: impl Read, sha256: &str, checkpoint: &mut impl FnMut() -> Result<(), E>, read: &mut impl FnMut(u64), chunk: usize) -> Result<(), E> {
    let mut digest = Sha256::new();
    let mut block = vec![0u8; chunk];
    loop {
        let n = file.read(&mut block).map_err(Error::Io)?;
        if n == 0 {
            break;
        }
        checkpoint()?;
        digest.update(&block[..n]);
        read(n as u64);
    }
    checkpoint()?;
    if hex(&digest.finalize()) != sha256 {
        return Err(Error::Code("hash_mismatch").into());
    }
    Ok(())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    fn checked(path: &Path, size: u64, sha256: &str) -> Result<(), Error> {
        verify_file(path, size, sha256, || Ok(()))
    }

    fn code(result: Result<(), Error>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn a_file_passes_only_as_a_regular_file_of_its_size_and_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.gguf");
        fs::write(&path, b"weights").unwrap();
        assert!(checked(&path, 7, &sha(b"weights")).is_ok());
        assert_eq!(code(checked(&path, 8, &sha(b"weights"))), "size_mismatch");
        assert_eq!(code(checked(&path, 7, &sha(b"weighTs"))), "hash_mismatch");
        assert_eq!(code(checked(dir.path(), 0, &sha(b""))), "unsafe_destination");
        assert!(matches!(checked(&dir.path().join("none.gguf"), 7, &sha(b"weights")), Err(Error::Io(_))));
        #[cfg(unix)]
        {
            let link = dir.path().join("link.gguf");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert_eq!(code(checked(&link, 7, &sha(b"weights"))), "unsafe_destination", "a link is not followed");
        }
    }

    #[test]
    fn the_checkpoint_runs_between_blocks_and_its_error_stops_the_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("model.gguf");
        let data = vec![7u8; 10];
        fs::write(&path, &data).unwrap();
        // Before, once per block of 4 bytes (three blocks) and after.
        let (mut calls, mut blocks) = (0, Vec::new());
        verify_file_chunked(&path, 10, &sha(&data), &mut || {
            calls += 1;
            Ok::<(), Error>(())
        }, &mut |n| blocks.push(n), 4)
        .unwrap();
        assert_eq!(calls, 5);
        // Each block is told once it is hashed, the last one short.
        assert_eq!(blocks, [4, 4, 2]);
        // A cancel in the middle ends it with the checkpoint's own error.
        let (mut calls, mut blocks) = (0, Vec::new());
        let stopped = verify_file_chunked(&path, 10, &sha(&data), &mut || {
            calls += 1;
            if calls == 3 { Err(Error::Code("cancelled")) } else { Ok(()) }
        }, &mut |n| blocks.push(n), 4);
        assert_eq!(code(stopped), "cancelled");
        assert_eq!(calls, 3);
        assert_eq!(blocks, [4], "a block the cancel stopped is not told");
    }

    #[test]
    fn empty_file_and_boundary_checkpoints_stop_before_opening_or_finalizing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.gguf");
        fs::write(&path, b"").unwrap();

        let (mut calls, mut blocks) = (0, Vec::new());
        verify_file_chunked(&path, 0, &sha(b""), &mut || {
            calls += 1;
            Ok::<(), Error>(())
        }, &mut |n| blocks.push(n), 4)
        .unwrap();
        assert_eq!(calls, 2);
        assert!(blocks.is_empty());

        // Cancelling at the initial checkpoint stops before touching the path.
        let missing = dir.path().join("missing.gguf");
        let (mut calls, mut blocks) = (0, Vec::new());
        let stopped = verify_file_chunked(&missing, 0, &sha(b""), &mut || {
            calls += 1;
            Err(Error::Code("cancelled"))
        }, &mut |n| blocks.push(n), 4);
        assert_eq!(code(stopped), "cancelled");
        assert_eq!(calls, 1);
        assert!(blocks.is_empty());

        // Cancelling at the final checkpoint stops before reporting success.
        let data = b"abcdefg";
        let full = dir.path().join("full.gguf");
        fs::write(&full, data).unwrap();
        let (mut calls, mut blocks) = (0, Vec::new());
        let stopped = verify_file_chunked(&full, data.len() as u64, &sha(data), &mut || {
            calls += 1;
            if calls == 3 { Err(Error::Code("cancelled")) } else { Ok(()) }
        }, &mut |n| blocks.push(n), 16);
        assert_eq!(code(stopped), "cancelled");
        assert_eq!(calls, 3);
        assert_eq!(blocks, [7]);
    }

    struct ScriptedReader {
        steps: std::collections::VecDeque<std::io::Result<Vec<u8>>>,
    }

    impl Read for ScriptedReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.steps.pop_front() {
                Some(Ok(bytes)) => {
                    let n = bytes.len().min(buf.len());
                    buf[..n].copy_from_slice(&bytes[..n]);
                    Ok(n)
                }
                Some(Err(err)) => Err(err),
                None => Ok(0),
            }
        }
    }

    #[test]
    fn read_errors_return_io_error_and_eof_stops_further_reads() {
        let failing = ScriptedReader {
            steps: vec![Ok(b"hello".to_vec()), Err(std::io::Error::other("disk error"))].into(),
        };
        let (mut calls, mut blocks) = (0, Vec::new());
        let err = verify_reader_chunked(failing, &sha(b"hello"), &mut || {
            calls += 1;
            Ok::<(), Error>(())
        }, &mut |n| blocks.push(n), 8)
        .unwrap_err();
        assert!(matches!(err, Error::Io(_)), "expected Error::Io, got {err:?}");
        assert_eq!(calls, 1);
        assert_eq!(blocks, [5]);

        let eof_before_error = ScriptedReader {
            steps: vec![Ok(b"ok".to_vec()), Ok(Vec::new()), Err(std::io::Error::other("unreachable"))].into(),
        };
        let (mut calls, mut blocks) = (0, Vec::new());
        verify_reader_chunked(eof_before_error, &sha(b"ok"), &mut || {
            calls += 1;
            Ok::<(), Error>(())
        }, &mut |n| blocks.push(n), 8)
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(blocks, [2]);
    }
}
