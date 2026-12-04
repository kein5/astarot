//! A stand-in for `astarot-rvc-worker`, for the tests of the voice-conversion crate and the core:
//! the same arguments and pipe contract ("VVC1"), no model and no ONNX Runtime. It is never part of
//! an application build.
//!
//! - `--probe`: exits with the number in `<runtime>/probe-exit` (0 without the file). While
//!   `<runtime>/probe-hold` is there (at most 30 s), it first writes `<runtime>/probe-started` and
//!   waits, as a slow check would.
//! - A conversion: the voice model file says how to behave. `cpu` answers ready on the CPU,
//!   `fail:<code>` refuses to start with that code, `silence` answers every block as silence,
//!   `stall` never answers a block, `slow:<ms>` answers each block that much later and keeps the
//!   count of the blocks it was sent in `<runtime>/blocks`, `quiet` never answers ready, `exit`
//!   ends right after ready, `garbage` writes eight bytes that are not a packet before its ready
//!   packet, `block:<ms>` confirms that block instead of the one asked for (`--block-ms`); anything
//!   else converts on the "GPU". A converted block is the input with every sample's sign turned,
//!   plus one, so it is never the input itself. Before anything else, the block it was asked for is
//!   written to `<runtime>/asked-block-ms`, its pitch and index rate to `<runtime>/asked-pitch`.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use astarot_voice_conversion::protocol::{self as p, Info};
use serde_json::{json, Value};

mod exiting;

fn argument(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn send(out: &mut dyn Write, info: Info, pcm: &[u8]) {
    let packet = p::encode_packet(&info, pcm).expect("a valid packet");
    if out.write_all(&packet).and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn main() {
    exiting::ignore_sigterm_while_exiting();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = argument(&args, "--runtime").unwrap_or_default();
    if args.iter().any(|a| a == "--probe") {
        let runtime = std::path::Path::new(&runtime);
        if runtime.join("probe-hold").exists() {
            let _ = std::fs::write(runtime.join("probe-started"), "");
        }
        let held = Instant::now();
        while runtime.join("probe-hold").exists() && held.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let code = std::fs::read_to_string(runtime.join("probe-exit")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        std::process::exit(code);
    }
    let session = argument(&args, "--session").expect("a session");
    let behaviour = argument(&args, "--model").and_then(|model| std::fs::read_to_string(model).ok()).unwrap_or_default();
    let behaviour = behaviour.trim();
    // For the tests: the block, the pitch and the index rate it was asked for.
    let _ = std::fs::write(std::path::Path::new(&runtime).join("asked-block-ms"), argument(&args, "--block-ms").unwrap_or_default());
    let pitch = format!("{} {}", argument(&args, "--pitch").unwrap_or_default(), argument(&args, "--index-rate").unwrap_or_default());
    let _ = std::fs::write(std::path::Path::new(&runtime).join("asked-pitch"), pitch);
    let mut stdout = std::io::stdout().lock();
    let mut stdin = std::io::stdin().lock();
    if let Some(code) = behaviour.strip_prefix("fail:") {
        let code = astarot_voice_conversion::Code::from_wire(code).expect("a code of the table");
        send(&mut stdout, p::failed_info(&session, code).expect("a code a worker may say"), &[]);
        return;
    }
    if behaviour == "quiet" {
        // Loading forever: it waits for its input to close.
        let _ = std::io::copy(&mut stdin, &mut std::io::sink());
        return;
    }
    let (profile, latency) = if behaviour == "cpu" { ("cpu", 1182) } else { ("low", 52) };
    // The block the owner asked for (`--block-ms`), as the real worker confirms it; the
    // behaviour `block:<ms>` confirms another, which the owner must refuse.
    let asked = argument(&args, "--block-ms").and_then(|ms| ms.parse().ok()).and_then(p::Block::from_ms).unwrap_or_default();
    let block = behaviour.strip_prefix("block:").and_then(|ms| ms.parse().ok()).and_then(p::Block::from_ms).unwrap_or(asked);
    if behaviour == "garbage" {
        let _ = stdout.write_all(b"VVC1\0\0\0\0").and_then(|()| stdout.flush());
    }
    send(&mut stdout, p::ready_info(&session, profile, latency, block).expect("a ready packet"), &[]);
    if behaviour == "exit" {
        return;
    }
    let delay = behaviour.strip_prefix("slow:").and_then(|ms| ms.parse().ok()).map(Duration::from_millis);
    let mut blocks = 0;
    loop {
        let Ok((info, pcm)) = p::read_packet(&mut stdin as &mut dyn Read) else { return };
        if behaviour == "stall" {
            continue;
        }
        if let Some(delay) = delay {
            blocks += 1;
            let _ = std::fs::write(std::path::Path::new(&runtime).join("blocks"), blocks.to_string());
            std::thread::sleep(delay);
        }
        let mut answer = info.clone();
        answer.insert("type".into(), json!("output"));
        let output: Vec<u8> = if behaviour == "silence" {
            answer.insert("state".into(), Value::from("vad_silence"));
            vec![0; pcm.len()]
        } else {
            answer.insert("state".into(), Value::from("converted"));
            pcm.as_chunks::<2>().0.iter().flat_map(|s| (i16::from_le_bytes(*s).wrapping_neg().wrapping_add(1)).to_le_bytes()).collect()
        };
        answer.remove("pcm_bytes");
        send(&mut stdout, answer, &output);
    }
}
