//! Experimental media pipe, independent of manifest versions and text/control traffic.
//!
//! One host-selected format per direction. Each frame starts with a 16-byte header:
//! "ASM1", kind (1 = mono signed PCM16LE, 2 = packed RGBA8), zero reserved byte,
//! two little-endian u16 fields (Hz and sample count, or width and height), two zero
//! bytes and a little-endian u32 payload length. Pipe order is frame order.
//! Close the stream on any error. The caller owns consent, pacing, deadlines and stop.

use std::io::{self, Read, Write};

#[derive(Clone, Copy, Debug)]
pub enum Format {
    /// One fixed 20 or 40 ms block per frame.
    Pcm {
        hz: u16,
        samples: u16,
    },
    Rgba {
        width: u16,
        height: u16,
    },
}

/// Validated before reading any plugin-controlled data.
#[derive(Clone, Copy, Debug)]
pub struct PipeFormat {
    header: [u8; 16],
    bytes: usize,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid plugin media frame")
}

impl PipeFormat {
    pub fn new(format: Format) -> io::Result<Self> {
        let (kind, a, b, bytes) = match format {
            Format::Pcm { hz, samples }
                if matches!(hz, 16000 | 24000 | 48000)
                    && (samples == hz / 50 || samples == hz / 25) =>
            {
                (1, hz, samples, usize::from(samples) * 2)
            }
            Format::Rgba { width, height }
                if (1..=1280).contains(&width) && (1..=1280).contains(&height) =>
            {
                (
                    2,
                    width,
                    height,
                    usize::from(width) * usize::from(height) * 4,
                )
            }
            _ => return Err(invalid()),
        };
        if bytes > 4 * 1024 * 1024 {
            return Err(invalid());
        }
        let mut header = [0; 16];
        header[..4].copy_from_slice(b"ASM1");
        header[4] = kind;
        header[6..8].copy_from_slice(&a.to_le_bytes());
        header[8..10].copy_from_slice(&b.to_le_bytes());
        header[12..].copy_from_slice(&(bytes as u32).to_le_bytes());
        Ok(Self { header, bytes })
    }

    pub fn write(&self, mut pipe: impl Write, payload: &[u8]) -> io::Result<()> {
        if payload.len() != self.bytes {
            return Err(invalid());
        }
        pipe.write_all(&self.header)?;
        pipe.write_all(payload)?;
        pipe.flush()
    }

    pub fn read(&self, mut pipe: impl Read) -> io::Result<Vec<u8>> {
        let mut header = [0; 16];
        pipe.read_exact(&mut header)?;
        if header != self.header {
            return Err(invalid());
        }
        let mut payload = vec![0; self.bytes];
        pipe.read_exact(&mut payload)?;
        Ok(payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_frames_on_fragmented_pipe() {
        for (format, size) in [
            (
                Format::Pcm {
                    hz: 16000,
                    samples: 320,
                },
                640,
            ),
            (
                Format::Pcm {
                    hz: 24000,
                    samples: 960,
                },
                1920,
            ),
            (
                Format::Pcm {
                    hz: 48000,
                    samples: 960,
                },
                1920,
            ),
            (
                Format::Rgba {
                    width: 1024,
                    height: 1024,
                },
                4194304,
            ),
        ] {
            let codec = PipeFormat::new(format).unwrap();
            let mut wire = Vec::new();
            for byte in [0, 255] {
                codec.write(&mut wire, &vec![byte; size]).unwrap();
            }
            let mut input =
                io::BufReader::with_capacity(7, wire.as_slice().take(13).chain(&wire[13..]));
            for byte in [0, 255] {
                assert_eq!(codec.read(&mut input).unwrap(), vec![byte; size]);
            }
            assert_eq!(
                codec.read(input).unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
    }

    #[test]
    fn rejects_bad_header_before_consuming_payload() {
        let codec = PipeFormat::new(Format::Rgba {
            width: 1,
            height: 1,
        })
        .unwrap();
        let mut wire = Vec::new();
        assert!(codec.write(&mut wire, &[0; 5]).is_err());
        assert!(wire.is_empty());
        codec.write(&mut wire, &[0; 4]).unwrap();
        assert_eq!(&wire[..16], b"ASM1\x02\0\x01\0\x01\0\0\0\x04\0\0\0");
        for i in 0..16 {
            let mut bad = wire.clone();
            bad[i] ^= 255;
            let mut input = bad.as_slice();
            assert_eq!(
                codec.read(&mut input).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(input.len(), 4);
        }
        for end in 0..wire.len() {
            assert_eq!(
                codec.read(&wire[..end]).unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
    }

    #[test]
    fn rejects_unsupported_or_oversized_formats() {
        for format in [
            Format::Pcm {
                hz: 44100,
                samples: 882,
            },
            Format::Pcm {
                hz: 48000,
                samples: 961,
            },
            Format::Rgba {
                width: 0,
                height: 1,
            },
            Format::Rgba {
                width: 1,
                height: 1281,
            },
            Format::Rgba {
                width: 1280,
                height: 1280,
            },
        ] {
            assert!(PipeFormat::new(format).is_err());
        }
    }
}
