//! Run under the timeout in run.sh. The fixture must pass every denial probe
//! before it can return even one byte of the synthetic frame.
#[path = "../../native/core/src/plugin/media.rs"]
mod media;

use media::{Format, PipeFormat};
use std::process::{Command, Stdio};

fn main() {
    assert_eq!(std::fs::read("private").unwrap(), b"control");
    for (format, size) in [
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
        let mut child = Command::new("./restrict")
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let payload = vec![0x55; size];
        // Drain stdout concurrently even when the frame exceeds pipe capacity.
        let writer = std::thread::spawn(move || {
            codec.write(input, &payload).unwrap();
            payload
        });
        let reply = codec.read(child.stdout.take().unwrap());
        let status = child.wait().unwrap();
        assert!(status.success(), "fixture failed: {status}");
        assert_eq!(reply.unwrap(), writer.join().unwrap());
        assert!(!std::path::Path::new("new").exists());
        println!("{size} bytes echoed, sockets and file access denied, child exited");
    }
}
