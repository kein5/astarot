//! Taking named files out of a pinned archive: a zip (a wheel, a NuGet package of ONNX
//! Runtime) or a gzip tar (ONNX Runtime's GitHub archive for Linux until 2026-11-18), as
//! `unpack_members` in [`runtime_setup.py`] did.
//!
//! The archive's hash is checked before this runs. A name that is missing, a link, a folder,
//! an encrypted entry, or a file name that could leave the target refuses the whole archive.
//!
//! [`runtime_setup.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/runtime_setup.py

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Why an archive was refused (`source_entry_type`, `source_path_unsafe`), or an I/O error.
#[derive(Debug)]
pub enum ArchiveError {
    Refused(&'static str),
    Io(io::Error),
}

impl From<io::Error> for ArchiveError {
    fn from(error: io::Error) -> Self {
        ArchiveError::Io(error)
    }
}

type Result<T> = std::result::Result<T, ArchiveError>;

const ENTRY_TYPE: ArchiveError = ArchiveError::Refused("source_entry_type");

fn safe_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-'))
}

/// Copy `reader` to `target/name` through `name.part`.
fn write_member(reader: &mut dyn Read, target: &Path, name: &str) -> Result<()> {
    if !safe_name(name) {
        return Err(ArchiveError::Refused("source_path_unsafe"));
    }
    let part = target.join(format!("{name}.part"));
    {
        let mut writer = File::create(&part)?;
        io::copy(reader, &mut writer)?;
        writer.flush()?;
    }
    fs::rename(&part, target.join(name))?;
    Ok(())
}

/// Take `members` (`(path in the archive, file name in target)`) out of `archive` into `target`.
pub fn unpack_members(archive: &Path, members: &[(String, String)], target: &Path) -> Result<()> {
    fs::create_dir_all(target)?;
    let mut file = File::open(archive)?;
    let mut magic = [0u8; 4];
    let read = file.read(&mut magic)?;
    file.seek(SeekFrom::Start(0))?;
    if read == 4 && &magic == b"PK\x03\x04" {
        let entries = zip_entries(&mut file)?;
        for (member, name) in members {
            let entry = entries.iter().find(|entry| &entry.name == member).ok_or(ENTRY_TYPE)?;
            let mut reader = zip_reader(&mut file, entry)?;
            write_member(&mut reader, target, name)?;
            reader.finish()?;
        }
        return Ok(());
    }
    for (member, name) in members {
        // A tar has no index: read it once per member, as Python's getmember did.
        let file = File::open(archive)?;
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        let mut found = false;
        for entry in tar.entries()? {
            let mut entry = entry?;
            let path = entry.path()?.to_string_lossy().replace('\\', "/");
            if path.trim_start_matches("./") != member.as_str() {
                continue;
            }
            if entry.header().entry_type() != tar::EntryType::Regular {
                return Err(ENTRY_TYPE);
            }
            write_member(&mut entry, target, name)?;
            found = true;
            break;
        }
        if !found {
            return Err(ENTRY_TYPE);
        }
    }
    Ok(())
}

struct ZipEntry {
    name: String,
    method: u16,
    flags: u16,
    crc: u32,
    compressed: u64,
    size: u64,
    offset: u64,
    external: u32,
    made_by: u16,
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().expect("four bytes"))
}

fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(data[at..at + 8].try_into().expect("eight bytes"))
}

fn broken() -> ArchiveError {
    ArchiveError::Io(io::Error::new(io::ErrorKind::InvalidData, "zip"))
}

/// The central directory, with ZIP64 sizes and offsets where an entry has them.
fn zip_entries(file: &mut File) -> Result<Vec<ZipEntry>> {
    let length = file.seek(SeekFrom::End(0))?;
    let tail = length.min(65_557 + 20);
    file.seek(SeekFrom::Start(length - tail))?;
    let mut end = vec![0u8; tail as usize];
    file.read_exact(&mut end)?;
    let at = (0..end.len().saturating_sub(21)).rev().find(|&i| end[i..i + 4] == *b"PK\x05\x06").ok_or_else(broken)?;
    let mut count = u64::from(u16_at(&end, at + 10));
    let mut directory_size = u64::from(u32_at(&end, at + 12));
    let mut directory_offset = u64::from(u32_at(&end, at + 16));
    if at >= 20 && end[at - 20..at - 16] == *b"PK\x06\x07" {
        let record = u64_at(&end, at - 20 + 8);
        file.seek(SeekFrom::Start(record))?;
        let mut zip64 = [0u8; 56];
        file.read_exact(&mut zip64)?;
        if zip64[..4] != *b"PK\x06\x06" {
            return Err(broken());
        }
        count = u64_at(&zip64, 32);
        directory_size = u64_at(&zip64, 40);
        directory_offset = u64_at(&zip64, 48);
    }
    if directory_size > 64 * 1024 * 1024 {
        return Err(broken());
    }
    file.seek(SeekFrom::Start(directory_offset))?;
    let mut directory = vec![0u8; directory_size as usize];
    file.read_exact(&mut directory)?;
    let mut entries = Vec::new();
    let mut at = 0;
    for _ in 0..count {
        if at + 46 > directory.len() || directory[at..at + 4] != *b"PK\x01\x02" {
            return Err(broken());
        }
        let name_length = u16_at(&directory, at + 28) as usize;
        let extra_length = u16_at(&directory, at + 30) as usize;
        let comment_length = u16_at(&directory, at + 32) as usize;
        let name_end = at + 46 + name_length;
        if name_end + extra_length > directory.len() {
            return Err(broken());
        }
        let mut entry = ZipEntry {
            name: String::from_utf8_lossy(&directory[at + 46..name_end]).into_owned(),
            made_by: u16_at(&directory, at + 4),
            flags: u16_at(&directory, at + 8),
            method: u16_at(&directory, at + 10),
            crc: u32_at(&directory, at + 16),
            compressed: u64::from(u32_at(&directory, at + 20)),
            size: u64::from(u32_at(&directory, at + 24)),
            external: u32_at(&directory, at + 38),
            offset: u64::from(u32_at(&directory, at + 42)),
        };
        // ZIP64: the fields that were 0xFFFFFFFF follow in the extra field, in this order.
        let mut extra = name_end;
        while extra + 4 <= name_end + extra_length {
            let id = u16_at(&directory, extra);
            let size = u16_at(&directory, extra + 2) as usize;
            // A field that runs past the entry's extra field breaks the archive, as Python's
            // zipfile has it ("Corrupt extra field").
            if extra + 4 + size > name_end + extra_length {
                return Err(broken());
            }
            if id == 1 {
                let mut field = extra + 4;
                for value in [&mut entry.size, &mut entry.compressed, &mut entry.offset] {
                    if *value == u64::from(u32::MAX) && field + 8 <= extra + 4 + size {
                        *value = u64_at(&directory, field);
                        field += 8;
                    }
                }
            }
            extra += 4 + size;
        }
        entries.push(entry);
        at = name_end + extra_length + comment_length;
    }
    Ok(entries)
}

/// The entry's data, checked against its size and CRC when read to the end.
struct ZipReader<'a> {
    inner: Box<dyn Read + 'a>,
    crc: crc32fast::Hasher,
    expected_crc: u32,
    expected_size: u64,
    read: u64,
}

impl Read for ZipReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.crc.update(&buffer[..count]);
        self.read += count as u64;
        if self.read > self.expected_size {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "zip size"));
        }
        Ok(count)
    }
}

impl ZipReader<'_> {
    fn finish(self) -> Result<()> {
        if self.read != self.expected_size || self.crc.finalize() != self.expected_crc {
            return Err(broken());
        }
        Ok(())
    }
}

fn zip_reader<'a>(file: &'a mut File, entry: &ZipEntry) -> Result<ZipReader<'a>> {
    // Unix file type in the high bits when the archive was made on Unix (3): regular or none.
    let kind = if entry.made_by >> 8 == 3 { (entry.external >> 16) & 0o170000 } else { 0 };
    if entry.name.ends_with('/') || !(kind == 0 || kind == 0o100000) || entry.flags & 1 != 0 {
        return Err(ENTRY_TYPE);
    }
    file.seek(SeekFrom::Start(entry.offset))?;
    let mut local = [0u8; 30];
    file.read_exact(&mut local)?;
    if local[..4] != *b"PK\x03\x04" {
        return Err(broken());
    }
    let skip = u64::from(u16_at(&local, 26)) + u64::from(u16_at(&local, 28));
    file.seek(SeekFrom::Current(skip as i64))?;
    let data = file.take(entry.compressed);
    let inner: Box<dyn Read + 'a> = match entry.method {
        0 => Box::new(data),
        8 => Box::new(flate2::read::DeflateDecoder::new(data)),
        _ => return Err(ENTRY_TYPE),
    };
    Ok(ZipReader { inner, crc: crc32fast::Hasher::new(), expected_crc: entry.crc, expected_size: entry.size, read: 0 })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    /// A zip with the given `(name, data, deflate)` entries.
    pub(crate) fn zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        zip_with(entries, &[], &[])
    }

    /// A zip with the given entries, each with `extra` and `comment` in the central directory.
    fn zip_with(entries: &[(&str, &[u8], bool)], extra: &[u8], comment: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflate) in entries {
            let body = if *deflate {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(data).unwrap();
                encoder.finish().unwrap()
            } else {
                data.to_vec()
            };
            let crc = crc32fast::hash(data);
            let method: u16 = if *deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            out.extend(b"PK\x03\x04");
            out.extend(20u16.to_le_bytes());
            out.extend(0u16.to_le_bytes());
            out.extend(method.to_le_bytes());
            out.extend([0u8; 4]);
            out.extend(crc.to_le_bytes());
            out.extend((body.len() as u32).to_le_bytes());
            out.extend((data.len() as u32).to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(0u16.to_le_bytes());
            out.extend(name.as_bytes());
            out.extend(&body);
            central.extend(b"PK\x01\x02");
            central.extend(20u16.to_le_bytes());
            central.extend(20u16.to_le_bytes());
            central.extend(0u16.to_le_bytes());
            central.extend(method.to_le_bytes());
            central.extend([0u8; 4]);
            central.extend(crc.to_le_bytes());
            central.extend((body.len() as u32).to_le_bytes());
            central.extend((data.len() as u32).to_le_bytes());
            central.extend((name.len() as u16).to_le_bytes());
            central.extend((extra.len() as u16).to_le_bytes());
            central.extend((comment.len() as u16).to_le_bytes());
            central.extend([0u8; 4]);
            central.extend(0u32.to_le_bytes());
            central.extend(offset.to_le_bytes());
            central.extend(name.as_bytes());
            central.extend(extra);
            central.extend(comment);
        }
        let start = out.len() as u32;
        out.extend(&central);
        out.extend(b"PK\x05\x06");
        out.extend([0u8; 4]);
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((central.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out
    }

    #[test]
    fn named_files_come_out_of_a_zip_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.whl");
        std::fs::write(&archive, zip(&[("nvidia/cu13/lib/libx.so", b"library bytes", true), ("other.txt", b"x", false)])).unwrap();
        let target = dir.path().join("lib");
        unpack_members(&archive, &[("nvidia/cu13/lib/libx.so".into(), "libx.so".into())], &target).unwrap();
        assert_eq!(std::fs::read(target.join("libx.so")).unwrap(), b"library bytes");
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 1);
        assert!(matches!(unpack_members(&archive, &[("missing".into(), "m".into())], &target), Err(ArchiveError::Refused("source_entry_type"))));
        assert!(matches!(unpack_members(&archive, &[("other.txt".into(), "../escape".into())], &target), Err(ArchiveError::Refused("source_path_unsafe"))));
    }

    #[test]
    fn named_files_come_out_of_a_gzip_tar() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.tgz");
        {
            let encoder = flate2::write::GzEncoder::new(File::create(&archive).unwrap(), Compression::default());
            let mut builder = tar::Builder::new(encoder);
            let mut header = tar::Header::new_gnu();
            header.set_size(5);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, "ort/lib/libonnxruntime.so.1.31.0", &b"hello"[..]).unwrap();
            let mut link = tar::Header::new_gnu();
            link.set_entry_type(tar::EntryType::Symlink);
            link.set_size(0);
            link.set_cksum();
            builder.append_link(&mut link, "ort/lib/link.so", "libonnxruntime.so.1.31.0").unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let target = dir.path().join("lib");
        unpack_members(&archive, &[("ort/lib/libonnxruntime.so.1.31.0".into(), "libonnxruntime.so".into())], &target).unwrap();
        assert_eq!(std::fs::read(target.join("libonnxruntime.so")).unwrap(), b"hello");
        assert!(matches!(unpack_members(&archive, &[("ort/lib/link.so".into(), "link.so".into())], &target), Err(ArchiveError::Refused("source_entry_type"))));
        assert!(matches!(unpack_members(&archive, &[("ort/lib/missing.so".into(), "missing.so".into())], &target), Err(ArchiveError::Refused("source_entry_type"))));
    }

    /// A zip of one stored entry in the ZIP64 form, which tools write for archives over 4 GiB:
    /// the end of the central directory is 0xFFFF and 0xFFFFFFFF, with a locator before it that
    /// points to the ZIP64 end record, and the entry's fields that are 0xFFFFFFFF in the central
    /// directory follow in its ZIP64 extra field. With `large` these are its sizes and offset;
    /// without, only its offset, after an extended timestamp field as Info-ZIP writes one.
    /// Python's zipfile and unzip read both.
    fn zip64(name: &str, data: &[u8], large: bool) -> Vec<u8> {
        let crc = crc32fast::hash(data);
        let mut out = Vec::new();
        out.extend(b"PK\x03\x04");
        out.extend(45u16.to_le_bytes());
        out.extend([0u8; 4]);
        out.extend([0u8; 4]);
        out.extend(crc.to_le_bytes());
        out.extend(u32::MAX.to_le_bytes());
        out.extend(u32::MAX.to_le_bytes());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend(20u16.to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend((data.len() as u64).to_le_bytes());
        out.extend((data.len() as u64).to_le_bytes());
        out.extend(data);
        let start = out.len() as u64;
        out.extend(b"PK\x01\x02");
        out.extend(45u16.to_le_bytes());
        out.extend(45u16.to_le_bytes());
        out.extend([0u8; 8]);
        out.extend(crc.to_le_bytes());
        let sizes = if large { u32::MAX } else { data.len() as u32 };
        out.extend(sizes.to_le_bytes());
        out.extend(sizes.to_le_bytes());
        let mut extra = Vec::new();
        if !large {
            extra.extend(0x5455u16.to_le_bytes());
            extra.extend(5u16.to_le_bytes());
            extra.push(1);
            extra.extend(1_700_000_000u32.to_le_bytes());
        }
        extra.extend(1u16.to_le_bytes());
        extra.extend((if large { 24u16 } else { 8 }).to_le_bytes());
        if large {
            extra.extend((data.len() as u64).to_le_bytes());
            extra.extend((data.len() as u64).to_le_bytes());
        }
        extra.extend(0u64.to_le_bytes());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend((extra.len() as u16).to_le_bytes());
        out.extend([0u8; 6]);
        out.extend(0u32.to_le_bytes());
        out.extend(u32::MAX.to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(extra);
        let size = out.len() as u64 - start;
        let record = out.len() as u64;
        out.extend(b"PK\x06\x06");
        out.extend(44u64.to_le_bytes());
        out.extend(45u16.to_le_bytes());
        out.extend(45u16.to_le_bytes());
        out.extend([0u8; 8]);
        out.extend(1u64.to_le_bytes());
        out.extend(1u64.to_le_bytes());
        out.extend(size.to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend(b"PK\x06\x07");
        out.extend(0u32.to_le_bytes());
        out.extend(record.to_le_bytes());
        out.extend(1u32.to_le_bytes());
        out.extend(b"PK\x05\x06");
        out.extend([0u8; 4]);
        out.extend(u16::MAX.to_le_bytes());
        out.extend(u16::MAX.to_le_bytes());
        out.extend(u32::MAX.to_le_bytes());
        out.extend(u32::MAX.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out
    }

    /// Where the central directory of a zip without ZIP64 starts.
    fn central(archive: &[u8]) -> usize {
        u32_at(archive, archive.len() - 22 + 16) as usize
    }

    fn put_u16(archive: &mut [u8], at: usize, value: u16) {
        archive[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(archive: &mut [u8], at: usize, value: u32) {
        archive[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// What taking `member` out of `archive` gives.
    fn unpack(archive: &[u8], member: &str) -> Result<Vec<u8>> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        std::fs::write(&path, archive).unwrap();
        let target = dir.path().join("lib");
        unpack_members(&path, &[(member.into(), "out.so".into())], &target)?;
        Ok(std::fs::read(target.join("out.so")).unwrap())
    }

    fn broken_zip(result: Result<Vec<u8>>) -> bool {
        matches!(result, Err(ArchiveError::Io(error)) if error.kind() == io::ErrorKind::InvalidData)
    }

    #[test]
    fn a_zip64_archive_gives_its_sizes_and_offsets_from_the_zip64_fields() {
        let archive = zip64("runtimes/linux-x64/native/libonnxruntime.so", b"library bytes", true);
        assert_eq!(unpack(&archive, "runtimes/linux-x64/native/libonnxruntime.so").unwrap(), b"library bytes");
        // Only the offset over 4 GiB, after another extra field.
        let offset_only = zip64("runtimes/linux-x64/native/libonnxruntime.so", b"library bytes", false);
        assert_eq!(unpack(&offset_only, "runtimes/linux-x64/native/libonnxruntime.so").unwrap(), b"library bytes");
        // A locator that points to anything but a ZIP64 end record: the archive is broken.
        let mut moved = archive.clone();
        let record = moved.len() - 22 - 20 - 56;
        moved[record..record + 4].copy_from_slice(b"PK\x06\x05");
        assert!(broken_zip(unpack(&moved, "runtimes/linux-x64/native/libonnxruntime.so")));
    }

    #[test]
    fn a_zip64_field_without_the_values_its_entry_needs_is_refused() {
        // The field holds the size only, and the central directory ends there; the compressed
        // size and the offset are still 0xFFFFFFFF.
        let name = "lib/libx.so";
        let mut archive = zip64(name, b"library bytes", true);
        let start = 30 + name.len() + 20 + b"library bytes".len();
        put_u16(&mut archive, start + 30, 12);
        put_u16(&mut archive, start + 46 + name.len() + 2, 8);
        let record = archive.len() - 22 - 20 - 56;
        archive[record + 40..record + 48].copy_from_slice(&((46 + name.len() + 12) as u64).to_le_bytes());
        assert!(unpack(&archive, name).is_err());
    }

    #[test]
    fn a_zip64_field_that_runs_past_its_entry_breaks_the_archive() {
        // The entry's extra field holds only the ZIP64 field's header, which still says 24
        // bytes follow, and the central directory ends there. Reading the field went past the
        // directory and panicked, which ended the setup's thread with its job still under way.
        // Python's zipfile refuses such a field as a corrupt extra field.
        let name = "lib/libx.so";
        let mut archive = zip64(name, b"library bytes", true);
        let start = 30 + name.len() + 20 + b"library bytes".len();
        put_u16(&mut archive, start + 30, 4);
        let record = archive.len() - 22 - 20 - 56;
        archive[record + 40..record + 48].copy_from_slice(&((46 + name.len() + 4) as u64).to_le_bytes());
        assert!(broken_zip(unpack(&archive, name)));
        // The whole field but its last byte.
        let mut short = zip64(name, b"library bytes", true);
        put_u16(&mut short, start + 30, 27);
        let record = short.len() - 22 - 20 - 56;
        short[record + 40..record + 48].copy_from_slice(&((46 + name.len() + 27) as u64).to_le_bytes());
        assert!(broken_zip(unpack(&short, name)));
    }

    #[test]
    fn each_entry_is_found_past_the_extra_field_and_the_comment_of_the_one_before() {
        // An extended timestamp field, as Info-ZIP writes one, and a comment on every entry.
        let timestamp = [0x55, 0x54, 5, 0, 1, 0x00, 0xf1, 0x53, 0x65];
        let archive = zip_with(&[("lib/a.so", b"first", false), ("lib/b.so", b"second", true)], &timestamp, b"built");
        assert_eq!(unpack(&archive, "lib/b.so").unwrap(), b"second");
        assert_eq!(unpack(&archive, "lib/a.so").unwrap(), b"first");
    }

    #[test]
    fn the_end_is_found_behind_the_longest_comment_a_zip_may_have() {
        // 65,535 bytes of comment after the end record, and the ZIP64 locator before it.
        let mut archive = zip64("lib/libx.so", b"library bytes", true);
        let end = archive.len() - 22;
        put_u16(&mut archive, end + 20, u16::MAX);
        archive.extend(vec![b'#'; usize::from(u16::MAX)]);
        assert_eq!(unpack(&archive, "lib/libx.so").unwrap(), b"library bytes");
    }

    #[test]
    fn a_broken_zip_is_refused_as_broken() {
        let good = zip(&[("lib/libx.so", b"library bytes", false)]);
        let at = central(&good);
        let patched = |patch: &dyn Fn(&mut Vec<u8>)| {
            let mut archive = good.clone();
            patch(&mut archive);
            unpack(&archive, "lib/libx.so")
        };
        assert_eq!(patched(&|_| {}).unwrap(), b"library bytes");
        // No end of the central directory.
        assert!(broken_zip(patched(&|archive| archive.truncate(at))));
        // A central directory said to be over 64 MiB.
        assert!(broken_zip(patched(&|archive| {
            let end = archive.len() - 22;
            put_u32(archive, end + 12, 64 * 1024 * 1024 + 1);
        })));
        // More entries than the central directory holds.
        assert!(broken_zip(patched(&|archive| {
            let end = archive.len() - 22;
            put_u16(archive, end + 10, 2);
        })));
        // An entry that does not start as one.
        assert!(broken_zip(patched(&|archive| archive[at + 3] = 0)));
        // A name, or an extra field, longer than the central directory.
        assert!(broken_zip(patched(&|archive| put_u16(archive, at + 28, 200))));
        assert!(broken_zip(patched(&|archive| put_u16(archive, at + 30, 200))));
        // An offset that does not point to the entry's local header.
        assert!(broken_zip(patched(&|archive| put_u32(archive, at + 42, 4))));
        // A CRC, or a size larger than the data, that does not match what is read.
        assert!(broken_zip(patched(&|archive| put_u32(archive, at + 16, 0))));
        assert!(broken_zip(patched(&|archive| put_u32(archive, at + 24, 20))));
        // More data than the entry's size: refused while it is read.
        let longer = patched(&|archive| put_u32(archive, at + 24, 5));
        assert!(matches!(longer, Err(ArchiveError::Io(error)) if error.to_string() == "zip size"));
        // An archive that is not there is an I/O error, not a refusal.
        let dir = tempfile::tempdir().unwrap();
        let missing = unpack_members(&dir.path().join("missing.zip"), &[], &dir.path().join("lib"));
        assert!(matches!(missing, Err(ArchiveError::Io(error)) if error.kind() == io::ErrorKind::NotFound));
    }

    #[test]
    fn only_plain_files_stored_or_deflated_come_out_of_a_zip() {
        let good = zip(&[("lib/libx.so", b"library bytes", true)]);
        let at = central(&good);
        let patched = |patch: &dyn Fn(&mut Vec<u8>)| {
            let mut archive = good.clone();
            patch(&mut archive);
            unpack(&archive, "lib/libx.so")
        };
        let refused = |result: Result<Vec<u8>>| matches!(result, Err(ArchiveError::Refused("source_entry_type")));
        // Made on Unix (3): a regular file comes out, a link does not.
        let unix = |mode: u32| {
            move |archive: &mut Vec<u8>| {
                put_u16(archive, at + 4, 3 << 8 | 20);
                put_u32(archive, at + 38, mode << 16);
            }
        };
        assert_eq!(patched(&unix(0o100644)).unwrap(), b"library bytes");
        assert!(refused(patched(&unix(0o120777))));
        // Encrypted, or compressed by a method other than deflate (12, bzip2).
        assert!(refused(patched(&|archive| put_u16(archive, at + 8, 1))));
        assert!(refused(patched(&|archive| put_u16(archive, at + 10, 12))));
        // A folder.
        let folder = zip(&[("lib/", b"", false)]);
        assert!(refused(unpack(&folder, "lib/")));
    }
}
