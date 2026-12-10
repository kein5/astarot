//! Temporary diagnosis for Issue #1073 (never merged): the start-up past its deadline, as
//! `lifecycle.rs::a_start_up_past_its_deadline_starts_nothing_once_it_goes_on` drives it, with the
//! time of each stage printed. It waits up to 60 s for the start-up's end instead of 5 s, so that a
//! start-up that is only slow is told from one that stopped.

mod common;

use common::{Setup, Ui};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()
}

/// The time of a log line ("2026-12-10 01:02:03,456 UTC - ...") in ms since the epoch.
fn line_ms(line: &str) -> Option<u128> {
    let (date, rest) = line.split_once(' ')?;
    let time = rest.get(..12)?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let (hms, ms) = time.split_once(',')?;
    let mut t = hms.split(':').map(|p| p.parse::<i64>().ok());
    let (h, mi, s) = (t.next()??, t.next()??, t.next()??);
    let ms: i64 = ms.parse().ok()?;
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((((days * 86_400 + h * 3600 + mi * 60 + s) * 1000) + ms) as u128)
}

fn label(line: &str) -> String {
    // The JSON record's "log" or "endpoint", else the text.
    let text = line.splitn(4, " - ").nth(3).unwrap_or(line);
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
        if let Some(l) = v.get("log").and_then(|l| l.as_str()) {
            return l.to_string();
        }
        if let Some(e) = v.get("endpoint").and_then(|l| l.as_str()) {
            return format!("{e} {}", v.get("result").map(|r| r.to_string()).unwrap_or_default().chars().take(20).collect::<String>());
        }
    }
    text.chars().take(80).collect()
}

fn one_run(n: usize) {
    let slow = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let woke = Arc::new(std::sync::Mutex::new(None::<u128>));
    let woke_in = Arc::clone(&woke);
    let services = Setup::default().services.with(|s| {
        s.translation.weight_available = Arc::new(move |_| {
            if slow.swap(false, std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1000));
                *woke_in.lock().unwrap() = Some(now_ms());
            }
            false
        });
    });
    let dir = tempfile::tempdir().unwrap();
    let t0 = now_ms();
    let began = Instant::now();
    let ui = Ui::with(Setup { services, startup_limit: Some(Duration::from_millis(200)), dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    let started_ms = now_ms() - t0;
    let exit = ui.wait_exit(Duration::from_secs(60));
    let exit_ms = now_ms() - t0;
    let log = || std::fs::read_to_string(dir.path().join("logs").join("process.log")).unwrap_or_default();
    let ended = |log: &str| log.contains("The run was stopped during the start-up") || log.contains("End Initialization");
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut seen_ms = None;
    while Instant::now() < deadline {
        if ended(&log()) {
            seen_ms = Some(now_ms() - t0);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = log();
    let errors = std::fs::read_to_string(dir.path().join("logs").join("error.log")).unwrap_or_default();
    let mut stages = Vec::new();
    for line in text.lines().chain(errors.lines()) {
        if let Some(ms) = line_ms(line) {
            stages.push((ms.saturating_sub(t0) as i64, label(line)));
        }
    }
    stages.sort_by_key(|(ms, _)| *ms);
    let handed_ms = stages.iter().find(|(_, l)| l.starts_with("The run was stopped during the start-up") || l == "End Initialization").map(|(ms, _)| *ms);
    let shutdown_ms = stages.iter().find(|(_, l)| l == "Shutdown").map(|(ms, _)| *ms);
    let woke_ms = woke.lock().unwrap().map(|w| w - t0);
    let wait_ms = seen_ms.map(|s| s as i64 - exit_ms as i64);
    let verdict = match (seen_ms, wait_ms) {
        (None, _) => "STUCK",
        (Some(_), Some(w)) if w > 5000 => "SLOW_OVER_5S",
        _ => "OK",
    };
    println!(
        "DIAG run={n} verdict={verdict} exit={exit:?} started_ms={started_ms} exit_ms={exit_ms} woke_ms={woke_ms:?} shutdown_ms={shutdown_ms:?} handed_ms={handed_ms:?} seen_ms={seen_ms:?} wait_after_exit_ms={wait_ms:?} total_ms={}",
        began.elapsed().as_millis()
    );
    if verdict != "OK" || std::env::var("DIAG_STAGES").is_ok() {
        for (ms, l) in &stages {
            println!("DIAG   run={n} +{ms:>6} ms {l}");
        }
    }
    let started_after_stop = ["Init Logger", "Init WebSocket Server", "Init Device Manager", "Telemetry Init"].iter().any(|s| text.contains(s));
    println!("DIAG run={n} started_after_stop={started_after_stop} open={}", ui.backend.dispatcher().is_open());
}

#[test]
fn diag_start_up_past_its_deadline() {
    let runs: usize = std::env::var("DIAG_RUNS").ok().and_then(|r| r.parse().ok()).unwrap_or(1);
    for n in 0..runs {
        one_run(n);
    }
}
