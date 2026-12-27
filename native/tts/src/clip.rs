//! A saved phrase's audio (#1746): a short sound the user chose, played as it is in place of
//! reading the phrase aloud.
//!
//! A clip never goes through the voice conversion (decision 1 of the playback deck, 2026-11-17 on
//! #445): a converted voice is kept in the file already converted. The speech bus plays it to the
//! speech output as it plays synthesized speech without the conversion
//! ([`crate::VoiceEventBus::publish_clip`]).
//!
//! Only WAV files are read: PCM of 8, 16, 24 or 32 bits or 32-bit floating point, mono or stereo,
//! at 8 to 192 kHz, from a file of at most [`MAX_FILE_BYTES`] with at most [`MAX_DURATION`] of
//! sound. A clip is kept as 16-bit PCM at its own rate and channels, and written in that form.
//! Nothing here logs or returns the audio or the file's path.

use std::fs::File;
use std::io::{BufReader, Read, Seek, Write};
use std::path::Path;
use std::time::Duration;

use crate::events::{AudioFrame, valid_rate};
use crate::playback::Frames;

/// The longest clip. A saved phrase is short; the speech bus gives a clip this long its own time
/// to play ([`Clip::play_time`]).
pub const MAX_DURATION: Duration = Duration::from_secs(30);
/// The largest file read: 30 seconds of 192 kHz stereo 32-bit audio is about 46 MB.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Why a file is not taken as a clip. Each has a fixed code the settings explain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipError {
    /// Not a WAV file, or a damaged one (and a file that could not be opened).
    Unreadable,
    /// A WAV file of another kind: more than two channels, a rate outside 8 to 192 kHz, or
    /// samples of another size.
    Unsupported,
    /// No sound in it.
    Empty,
    /// Longer than [`MAX_DURATION`].
    TooLong,
    /// Larger than [`MAX_FILE_BYTES`].
    TooLarge,
    /// The clip could not be written.
    WriteFailed,
}

impl ClipError {
    pub const fn code(self) -> &'static str {
        match self {
            ClipError::Unreadable => "saved_phrase_audio_unreadable",
            ClipError::Unsupported => "saved_phrase_audio_unsupported",
            ClipError::Empty => "saved_phrase_audio_empty",
            ClipError::TooLong => "saved_phrase_audio_too_long",
            ClipError::TooLarge => "saved_phrase_audio_too_large",
            ClipError::WriteFailed => "saved_phrase_audio_write_failed",
        }
    }
}

/// 16-bit PCM, interleaved, at its own rate and channel count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    pcm: Vec<u8>,
    sample_rate: u32,
    channels: u16,
}

impl Clip {
    /// Signed 16-bit little-endian PCM of one or two channels at 8 to 192 kHz, with sound in it
    /// and no longer than [`MAX_DURATION`].
    pub fn new(pcm: Vec<u8>, sample_rate: u32, channels: u16) -> Result<Self, ClipError> {
        if !valid_rate(sample_rate) || !matches!(channels, 1 | 2) || !pcm.len().is_multiple_of(2 * channels as usize) {
            return Err(ClipError::Unsupported);
        }
        let clip = Self { pcm, sample_rate, channels };
        if clip.frames() == 0 {
            return Err(ClipError::Empty);
        }
        if clip.duration() > MAX_DURATION {
            return Err(ClipError::TooLong);
        }
        Ok(clip)
    }

    /// Reads a WAV file at `path`: a regular file (a link to one too), never a device, a pipe or a
    /// folder, which could make the read wait or never end. The file is opened once, without
    /// waiting for a pipe's writer, and the opened file itself is checked, so a path changed after a
    /// look at it cannot hand over something else. The size is checked before anything is read.
    pub fn open(path: &Path) -> Result<Self, ClipError> {
        let file = open_without_waiting(path).map_err(|_| ClipError::Unreadable)?;
        let metadata = file.metadata().map_err(|_| ClipError::Unreadable)?;
        if !metadata.is_file() {
            return Err(ClipError::Unreadable);
        }
        if metadata.len() > MAX_FILE_BYTES {
            return Err(ClipError::TooLarge);
        }
        Self::read_wav(BufReader::new(file.take(MAX_FILE_BYTES)))
    }

    /// Reads WAV audio. The length the header gives is checked before the samples are read.
    pub fn read_wav<R: Read>(reader: R) -> Result<Self, ClipError> {
        let mut reader = hound::WavReader::new(reader).map_err(|_| ClipError::Unreadable)?;
        let spec = reader.spec();
        if !valid_rate(spec.sample_rate) || !matches!(spec.channels, 1 | 2) {
            return Err(ClipError::Unsupported);
        }
        if u64::from(reader.duration()) * 1000 > MAX_DURATION.as_millis() as u64 * u64::from(spec.sample_rate) {
            return Err(ClipError::TooLong);
        }
        let samples: Vec<i16> = match (spec.sample_format, spec.bits_per_sample) {
            (hound::SampleFormat::Int, bits @ (8 | 16 | 24 | 32)) => {
                // The most significant 16 bits of each sample; 8-bit samples come signed from hound.
                let shift = i32::from(bits) - 16;
                reader
                    .samples::<i32>()
                    .map(|sample| sample.map(|value| if shift >= 0 { (value >> shift) as i16 } else { (value << -shift) as i16 }))
                    .collect::<Result<_, _>>()
                    .map_err(|_| ClipError::Unreadable)?
            }
            (hound::SampleFormat::Float, 32) => reader
                .samples::<f32>()
                .map(|sample| sample.map(float_sample))
                .collect::<Result<_, _>>()
                .map_err(|_| ClipError::Unreadable)?,
            _ => return Err(ClipError::Unsupported),
        };
        let pcm = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        Self::new(pcm, spec.sample_rate, spec.channels)
    }

    /// Writes the clip as a 16-bit PCM WAV file.
    pub fn write_wav<W: Write + Seek>(&self, writer: W) -> Result<(), ClipError> {
        let spec = hound::WavSpec { channels: self.channels, sample_rate: self.sample_rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut wav = hound::WavWriter::new(writer, spec).map_err(|_| ClipError::WriteFailed)?;
        let mut samples = wav.get_i16_writer(self.pcm.len() as u32 / 2);
        for sample in self.pcm.as_chunks::<2>().0 {
            samples.write_sample(i16::from_le_bytes(*sample));
        }
        samples.flush().map_err(|_| ClipError::WriteFailed)?;
        wav.finalize().map_err(|_| ClipError::WriteFailed)
    }

    /// Writes the clip to `path` as a whole: into a file beside it first, then moved over it, so a
    /// failed write never leaves half a clip under the name.
    pub fn save(&self, path: &Path) -> Result<(), ClipError> {
        let mut partial = path.as_os_str().to_owned();
        partial.push(".part");
        let partial = std::path::PathBuf::from(partial);
        let written = File::create(&partial)
            .map_err(|_| ClipError::WriteFailed)
            .and_then(|file| {
                let mut writer = std::io::BufWriter::new(file);
                self.write_wav(&mut writer)?;
                let file = writer.into_inner().map_err(|_| ClipError::WriteFailed)?;
                file.sync_all().map_err(|_| ClipError::WriteFailed)
            })
            .and_then(|()| std::fs::rename(&partial, path).map_err(|_| ClipError::WriteFailed));
        if written.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        written
    }

    pub fn pcm(&self) -> &[u8] {
        &self.pcm
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// How many samples each channel has.
    pub fn frames(&self) -> usize {
        self.pcm.len() / (2 * self.channels as usize)
    }

    pub fn duration(&self) -> Duration {
        Duration::from_nanos((self.frames() as u64).saturating_mul(1_000_000_000) / u64::from(self.sample_rate))
    }

    /// How long the speech bus lets the clip play before it gives up on it: the clip and five
    /// seconds for the output to open and drain.
    pub fn play_time(&self) -> Duration {
        self.duration() + Duration::from_secs(5)
    }

    /// The clip as the speech output takes speech: one frame of all of it.
    pub fn frames_iter(&self) -> Frames {
        let frame = AudioFrame::new(self.pcm.clone(), self.sample_rate, self.channels).expect("checked when the clip was made");
        Box::new(std::iter::once(Ok(frame)))
    }
}

/// Opens `path` for reading. On Unix a pipe opens at once instead of waiting for a writer
/// (`O_NONBLOCK`); a regular file reads as usual with the flag.
fn open_without_waiting(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    options.open(path)
}

/// A floating-point sample as 16 bits: -1.0 to 1.0 scaled, louder ones held at the limits.
fn float_sample(value: f32) -> i16 {
    if value.is_nan() {
        return 0;
    }
    (value.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn wav(spec: hound::WavSpec, write: impl FnOnce(&mut hound::WavWriter<&mut Cursor<Vec<u8>>>)) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(&mut bytes, spec).unwrap();
            write(&mut writer);
            writer.finalize().unwrap();
        }
        bytes.into_inner()
    }

    fn spec(channels: u16, sample_rate: u32, bits: u16, format: hound::SampleFormat) -> hound::WavSpec {
        hound::WavSpec { channels, sample_rate, bits_per_sample: bits, sample_format: format }
    }

    fn samples(clip: &Clip) -> Vec<i16> {
        clip.pcm().as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
    }

    #[test]
    fn every_kind_of_pcm_is_read_as_its_top_16_bits() {
        let int = |bits: u16, values: &[i32]| {
            let bytes = wav(spec(1, 48000, bits, hound::SampleFormat::Int), |w| values.iter().for_each(|v| w.write_sample(*v).unwrap()));
            samples(&Clip::read_wav(Cursor::new(bytes)).unwrap())
        };
        assert_eq!(int(16, &[0, 1000, -1000, i32::from(i16::MAX)]), vec![0, 1000, -1000, i16::MAX]);
        assert_eq!(int(24, &[256 * 1000, -256 * 1000]), vec![1000, -1000]);
        assert_eq!(int(32, &[65536 * 1000, -65536 * 1000]), vec![1000, -1000]);
        assert_eq!(int(8, &[1, -1, 127]), vec![256, -256, 127 * 256]);
        let float = wav(spec(1, 48000, 32, hound::SampleFormat::Float), |w| {
            for v in [0.0f32, 0.5, -0.5, 2.0, -2.0, f32::NAN] {
                w.write_sample(v).unwrap();
            }
        });
        assert_eq!(samples(&Clip::read_wav(Cursor::new(float)).unwrap()), vec![0, 16384, -16384, i16::MAX, -i16::MAX, 0]);
    }

    #[test]
    fn a_clip_keeps_its_rate_and_channels_and_is_written_back_the_same() {
        let bytes = wav(spec(2, 22050, 16, hound::SampleFormat::Int), |w| {
            for v in [1i16, 2, 3, 4] {
                w.write_sample(v).unwrap();
            }
        });
        let clip = Clip::read_wav(Cursor::new(bytes)).unwrap();
        assert_eq!((clip.sample_rate(), clip.channels(), clip.frames()), (22050, 2, 2));
        let mut written = Cursor::new(Vec::new());
        clip.write_wav(&mut written).unwrap();
        assert_eq!(Clip::read_wav(Cursor::new(written.into_inner())).unwrap(), clip);
        let frames: Vec<_> = clip.frames_iter().map(Result::unwrap).collect();
        assert_eq!(frames, vec![AudioFrame::new(clip.pcm().to_vec(), 22050, 2).unwrap()]);
    }

    #[test]
    fn other_files_and_formats_are_refused_with_their_own_code() {
        assert_eq!(Clip::read_wav(Cursor::new(b"not a wave file".to_vec())), Err(ClipError::Unreadable));
        let three = wav(spec(3, 48000, 16, hound::SampleFormat::Int), |w| (0..3).for_each(|_| w.write_sample(0i16).unwrap()));
        assert_eq!(Clip::read_wav(Cursor::new(three)), Err(ClipError::Unsupported));
        let slow = wav(spec(1, 4000, 16, hound::SampleFormat::Int), |w| w.write_sample(0i16).unwrap());
        assert_eq!(Clip::read_wav(Cursor::new(slow)), Err(ClipError::Unsupported));
        let empty = wav(spec(1, 48000, 16, hound::SampleFormat::Int), |_| {});
        assert_eq!(Clip::read_wav(Cursor::new(empty)), Err(ClipError::Empty));
        // 30 seconds and one sample more, at 8 kHz.
        let long = wav(spec(1, 8000, 16, hound::SampleFormat::Int), |w| (0..8000 * 30 + 1).for_each(|_| w.write_sample(0i16).unwrap()));
        assert_eq!(Clip::read_wav(Cursor::new(long)), Err(ClipError::TooLong));
        let just = wav(spec(1, 8000, 16, hound::SampleFormat::Int), |w| (0..8000 * 30).for_each(|_| w.write_sample(0i16).unwrap()));
        assert_eq!(Clip::read_wav(Cursor::new(just)).unwrap().duration(), MAX_DURATION);
        // A cut file: the header promises more samples than there are.
        let mut cut = wav(spec(1, 48000, 16, hound::SampleFormat::Int), |w| (0..100).for_each(|_| w.write_sample(1i16).unwrap()));
        cut.truncate(cut.len() - 51);
        assert_eq!(Clip::read_wav(Cursor::new(cut)), Err(ClipError::Unreadable));
        assert_eq!(Clip::new(vec![0; 3], 48000, 1), Err(ClipError::Unsupported));
        let codes: Vec<_> = [ClipError::Unreadable, ClipError::Unsupported, ClipError::Empty, ClipError::TooLong, ClipError::TooLarge, ClipError::WriteFailed]
            .map(ClipError::code)
            .into();
        assert!(codes.iter().all(|code| code.starts_with("saved_phrase_audio_")), "{codes:?}");
    }

    #[test]
    fn a_clip_is_saved_whole_or_not_at_all_and_a_large_file_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let clip = Clip::new([1i16, -1].iter().flat_map(|s| s.to_le_bytes()).collect(), 48000, 1).unwrap();
        let path = dir.path().join("clip.wav");
        clip.save(&path).unwrap();
        assert_eq!(Clip::open(&path).unwrap(), clip);
        assert!(!dir.path().join("clip.wav.part").exists());
        assert_eq!(clip.save(&dir.path().join("missing").join("clip.wav")), Err(ClipError::WriteFailed));
        assert!(std::fs::read_dir(dir.path()).unwrap().count() == 1, "nothing is left of a failed save");
        assert_eq!(Clip::open(&dir.path().join("none.wav")), Err(ClipError::Unreadable));
        assert_eq!(Clip::open(dir.path()), Err(ClipError::Unreadable), "a folder is not read");
        #[cfg(unix)]
        {
            assert_eq!(Clip::open(Path::new("/dev/zero")), Err(ClipError::Unreadable), "a device is not read");
            // A pipe without a writer: opened without waiting, and refused.
            let pipe = dir.path().join("pipe.wav");
            let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert_eq!(Clip::open(&pipe), Err(ClipError::Unreadable), "a pipe is not read");
        }
        let large = dir.path().join("large.wav");
        File::create(&large).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
        assert_eq!(Clip::open(&large), Err(ClipError::TooLarge));
        assert_eq!(clip.play_time(), clip.duration() + Duration::from_secs(5));
    }

    #[test]
    fn float_sample_rounds_half_away_from_zero_in_f32_and_clamps_infinities() {
        for (bits, expected) in [
            (0x3780_00ffu32, 0i16),
            (0x3780_0100, 1),
            (0xb780_0100, -1),
            (0x38a0_0140, 3),
            (0x3f00_0200, 16385),
        ] {
            assert_eq!(float_sample(f32::from_bits(bits)), expected, "bits {bits:#010x}");
        }
        assert_eq!(
            [1.0, -1.0, f32::INFINITY, f32::NEG_INFINITY, f32::from_bits(0xffc0_0001)].map(float_sample),
            [i16::MAX, -i16::MAX, i16::MAX, -i16::MAX, 0]
        );
    }

    #[test]
    fn integer_pcm_uses_arithmetic_shift_keeps_full_range_and_refuses_other_bit_depths() {
        let int = |bits: u16, values: &[i32]| {
            let bytes = wav(spec(1, 48000, bits, hound::SampleFormat::Int), |w| values.iter().for_each(|v| w.write_sample(*v).unwrap()));
            samples(&Clip::read_wav(Cursor::new(bytes)).unwrap())
        };
        assert_eq!(int(24, &[-1, -257, 255]), vec![-1, -2, 0]);
        assert_eq!(int(32, &[-1, -65537, 65535]), vec![-1, -2, 0]);
        assert_eq!(int(8, &[-128]), vec![i16::MIN]);
        assert_eq!(int(16, &[i32::from(i16::MIN)]), vec![i16::MIN]);
        assert_eq!(int(24, &[-(1 << 23), (1 << 23) - 1]), vec![i16::MIN, i16::MAX]);
        assert_eq!(int(32, &[i32::MIN, i32::MAX]), vec![i16::MIN, i16::MAX]);

        let extensible_pcm_wav = |container_bits: u16, valid_bits: u16| -> Vec<u8> {
            let block_align = container_bits / 8;
            let data_len = u32::from(block_align);
            let mut out = Vec::new();
            out.extend_from_slice(b"RIFF");
            out.extend_from_slice(&(4 + 8 + 40 + 8 + data_len).to_le_bytes());
            out.extend_from_slice(b"WAVE");
            out.extend_from_slice(b"fmt ");
            out.extend_from_slice(&40u32.to_le_bytes());
            out.extend_from_slice(&0xFFFEu16.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&48_000u32.to_le_bytes());
            out.extend_from_slice(&(48_000u32 * u32::from(block_align)).to_le_bytes());
            out.extend_from_slice(&block_align.to_le_bytes());
            out.extend_from_slice(&container_bits.to_le_bytes());
            out.extend_from_slice(&22u16.to_le_bytes());
            out.extend_from_slice(&valid_bits.to_le_bytes());
            out.extend_from_slice(&4u32.to_le_bytes());
            out.extend_from_slice(&[0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
            out.extend_from_slice(b"data");
            out.extend_from_slice(&data_len.to_le_bytes());
            out.extend(std::iter::repeat_n(0u8, usize::from(block_align)));
            out
        };
        for (container_bits, valid_bits) in [(16u16, 12u16), (24, 20)] {
            assert_eq!(Clip::read_wav(Cursor::new(extensible_pcm_wav(container_bits, valid_bits))), Err(ClipError::Unsupported), "{valid_bits}-bit");
        }
    }

    #[test]
    fn clip_new_checks_format_before_emptiness_and_truncates_sub_nanosecond_duration() {
        assert_eq!(Clip::new(vec![0; 4], 7999, 2), Err(ClipError::Unsupported));
        assert_eq!(Clip::new(vec![0; 4], 192_001, 2), Err(ClipError::Unsupported));
        assert_eq!(Clip::new(vec![0; 6], 48000, 2), Err(ClipError::Unsupported));
        assert_eq!(Clip::new(vec![], 0, 0), Err(ClipError::Unsupported));
        assert_eq!(Clip::new(vec![], 48000, 3), Err(ClipError::Unsupported));
        assert_eq!(Clip::new(vec![], 192_000, 2), Err(ClipError::Empty));

        let clip_44k = Clip::new(vec![0; 4], 44_100, 2).unwrap();
        assert_eq!(clip_44k.duration(), Duration::from_nanos(22_675));
        assert_eq!(clip_44k.play_time(), Duration::from_nanos(5_000_022_675));

        let clip_192k = Clip::new(vec![0; 4], 192_000, 2).unwrap();
        assert_eq!(clip_192k.duration(), Duration::from_nanos(5_208));
        assert_eq!(clip_192k.play_time(), Duration::from_nanos(5_000_005_208));
    }
}
