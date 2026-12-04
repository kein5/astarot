//! The child the process tests start (tests/process.rs). Its first argument says what it does:
//!
//! - `sleep <ms>`: sleeps, then exits with 0;
//! - `write <stdout bytes> <stderr bytes>`: writes that many bytes to each stream, a block to one
//!   and then one to the other, and exits with 0;
//! - `deaf <ready file>`: ignores SIGTERM (on Unix), writes the ready file, then sleeps 30 s;
//! - `exit <code>`: exits with that code;
//! - `leave <ms>`: starts itself with `sleep <ms>`, which holds this one's output, and exits
//!   with 0.

use std::io::Write;
use std::time::Duration;

fn number(argument: Option<&String>) -> u64 {
    argument.and_then(|text| text.parse().ok()).expect("a number")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("sleep") => std::thread::sleep(Duration::from_millis(number(args.get(1)))),
        Some("write") => {
            let (mut out, mut err) = (number(args.get(1)) as usize, number(args.get(2)) as usize);
            let block = [b'x'; 4096];
            let (mut stdout, mut stderr) = (std::io::stdout().lock(), std::io::stderr().lock());
            while out > 0 || err > 0 {
                let (to_out, to_err) = (out.min(block.len()), err.min(block.len()));
                stdout.write_all(&block[..to_out]).unwrap();
                stderr.write_all(&block[..to_err]).unwrap();
                (out, err) = (out - to_out, err - to_err);
            }
            stdout.flush().unwrap();
        }
        Some("deaf") => {
            #[cfg(unix)]
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_IGN);
            }
            std::fs::write(args.get(1).expect("a ready file"), "ready").unwrap();
            std::thread::sleep(Duration::from_secs(30));
        }
        Some("exit") => std::process::exit(number(args.get(1)) as i32),
        Some("leave") => {
            let exe = std::env::current_exe().unwrap();
            // Not waited for: it is meant to outlive this process.
            std::process::Command::new(exe).arg("sleep").arg(args.get(1).expect("a time")).spawn().unwrap();
            println!("left");
        }
        _ => std::process::exit(2),
    }
}
