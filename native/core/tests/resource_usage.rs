//! `/get/data/resource_usage` (#1924): what the app uses of the PC now, for the resource readout,
//! read in the background only when asked. The readers here are stand-ins; no process or GPU of
//! the PC is read.

mod common;

use common::{Setup, Ui};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use astarot_core::gpu_memory::{AppUsage, Gpu, Part, UNSUPPORTED};
use astarot_core::process_usage::{ProcessId, Reader, Sample};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;

/// An integrated GPU and an 8 GiB separate one, 3 GiB of it used, 1.75 GiB of that the app's.
fn gpus(used: u64, speech: u64) -> Vec<Gpu> {
    vec![
        Gpu { name: "Integrated".into(), total: Some(128 * MIB), used: Some(64 * MIB), app: AppUsage::default(), app_shared: Some(0), integrated: true },
        Gpu {
            name: "Test GPU".into(),
            total: Some(8 * GIB),
            used: Some(used),
            app: AppUsage { speech, conversion: 512 * MIB, other: 256 * MIB },
            app_shared: Some(0),
            integrated: false,
        },
    ]
}

/// 32 GiB of RAM, 12 GiB of it used; the app's processes with `cpu` of processor time so far.
fn sample(cpu: Duration) -> Sample {
    Sample {
        ram: AppUsage { speech: 300 * MIB, conversion: 900 * MIB, other: 400 * MIB },
        cpu: [(ProcessId { pid: 10, started: 1 }, (Part::Other, cpu)), (ProcessId { pid: 11, started: 2 }, (Part::Speech, cpu * 2))]
            .into_iter()
            .collect(),
        processors: 4,
        ram_size: Some(32 * GIB),
        ram_used: Some(12 * GIB),
    }
}

fn start(processes: Reader, gpus: astarot_core::gpu_memory::Reader) -> Ui {
    start_every(processes, gpus, None)
}

/// As [`start`], with the processes read again only once the latest reading is `every` old.
fn start_every(processes: Reader, gpus: astarot_core::gpu_memory::Reader, every: Option<Duration>) -> Ui {
    let setup = Setup::default();
    Ui::with(Setup {
        services: setup.services.with(|s| {
            s.process_usage = processes;
            s.gpu_memory = gpus;
            if let Some(every) = every {
                s.resource_usage_refresh = every;
            }
        }),
        ..Setup::default()
    })
}

fn until(what: &str, ui: &Ui, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let answer = ui.ok("/get/data/resource_usage", None);
        if done(&answer) {
            return answer;
        }
        assert!(Instant::now() < deadline, "{what}: {answer}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn nothing_is_read_until_asked_and_the_answer_gives_each_memory_with_its_line() {
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let (counted, waiting) = (calls.clone(), gate.clone());
    // No reading ever grows old (`Duration::MAX`), however long the runner stops: the requests
    // below start no second one. Reading again once it is old is the next tests'.
    let ui = start_every(
        Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(waiting.lock().unwrap());
            Ok(sample(Duration::from_secs(1)))
        }),
        Arc::new(|| Ok(gpus(3 * GIB, GIB))),
        Some(Duration::MAX),
    );
    let snapshot = ui.ready();
    assert!(snapshot.get("/get/data/resource_usage").is_none(), "not in the start-up snapshot");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "the start-up reads no process");
    // The reading is held, yet the request is answered at once.
    let first = ui.ok("/get/data/resource_usage", None);
    assert_eq!(first["state"], "measuring");
    // The GPUs may be read by now (their reader is not held), so only the processes' figures are
    // sure to be missing.
    assert_eq!((first["ram"].clone(), first["cpu"].clone()), (Value::Null, Value::Null));
    drop(held);
    let ready = until("the readings arrive", &ui, |a| a["state"] == "ready" && !a["vram"].is_null());
    // The lines leave 4 GiB by default, as safe mode's do, with safe mode on or off.
    assert_eq!(
        ready["ram"],
        json!({ "app": { "speech": 300 * MIB, "conversion": 900 * MIB, "other": 400 * MIB }, "size": 32 * GIB, "used": 12 * GIB, "line": 28 * GIB })
    );
    assert_eq!(
        ready["vram"],
        json!({ "gpu": "Test GPU", "memory": {
            "app": { "speech": GIB, "conversion": 512 * MIB, "other": 256 * MIB }, "size": 8 * GIB, "used": 3 * GIB, "line": 4 * GIB } })
    );
    assert_eq!(ready["level"], "within");
    assert!(ready["cpu"].is_null(), "one reading has no time between two: {ready}");
    // Asked again at once: the same reading, no second one.
    ui.ok("/get/data/resource_usage", None);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    ui.stop();
}

#[test]
fn the_processor_share_is_the_time_used_between_two_readings() {
    // Each reading finds a second more for this process and two more for speech.cpp.
    let seconds = Arc::new(AtomicU64::new(0));
    let counted = seconds.clone();
    let ui = start(
        Arc::new(move || Ok(sample(Duration::from_secs(counted.fetch_add(1, Ordering::SeqCst))))),
        Arc::new(|| Ok(gpus(3 * GIB, GIB))),
    );
    ui.ready();
    until("the first reading", &ui, |a| a["state"] == "ready");
    // The next reading is due 1.5 s after the first; four processors over at least that long.
    std::thread::sleep(Duration::from_millis(1600));
    let answer = until("a second reading", &ui, |a| !a["cpu"].is_null());
    let (speech, other) = (answer["cpu"]["speech"].as_f64().unwrap(), answer["cpu"]["other"].as_f64().unwrap());
    assert!(speech > 0.0 && speech <= 2.0 / (1.5 * 4.0) * 100.0 + 0.1, "{answer}");
    assert!(other > 0.0 && other <= 1.0 / (1.5 * 4.0) * 100.0 + 0.1, "{answer}");
    assert_eq!(answer["cpu"]["conversion"], 0.0);
    ui.stop();
}

#[test]
fn gpu_memory_read_before_is_not_passed_off_as_new_by_a_newer_reading_of_the_processes() {
    // The GPUs' second reading is held: the processes' second one ends, the GPUs' does not.
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let (counted, waiting) = (calls.clone(), gate.clone());
    let ui = start(
        Arc::new(|| Ok(sample(Duration::ZERO))),
        Arc::new(move || {
            if counted.fetch_add(1, Ordering::SeqCst) > 0 {
                drop(waiting.lock().unwrap());
            }
            Ok(gpus(3 * GIB, GIB))
        }),
    );
    ui.ready();
    until("the first readings", &ui, |a| a["state"] == "ready" && !a["vram"].is_null());
    std::thread::sleep(Duration::from_millis(1600));
    // The processor's share needs the processes' second reading: it has ended.
    let answer = until("the processes' second reading", &ui, |a| !a["cpu"].is_null());
    assert!(answer["age_ms"].as_u64().is_some_and(|age| age >= 1600), "as old as the GPU memory it shows: {answer}");
    drop(held);
    until("the GPUs' second reading", &ui, |a| a["age_ms"].as_u64().is_some_and(|age| age < 1500));
    ui.stop();
}

#[test]
fn the_level_says_when_the_app_passes_a_line_or_a_memory_is_nearly_full() {
    // The app holds 5 GiB of the 8 GiB GPU: past the 4 GiB line.
    let used = Arc::new(AtomicU64::new(6 * GIB));
    let speech = Arc::new(AtomicU64::new(4 * GIB + 256 * MIB));
    let (gpu_used, gpu_speech) = (used.clone(), speech.clone());
    let ui = start(
        Arc::new(|| Ok(sample(Duration::ZERO))),
        Arc::new(move || Ok(gpus(gpu_used.load(Ordering::SeqCst), gpu_speech.load(Ordering::SeqCst)))),
    );
    ui.ready();
    assert_eq!(until("over the line", &ui, |a| !a["level"].is_null() && !a["vram"].is_null())["level"], "over_line");
    // Leaving 2 GiB draws the line at 6 GiB: within it.
    ui.ok("/set/data/resource_budget_deduction_gib", Some(json!(2)));
    // Both lines are drawn anew; the GPUs and the processes are read on threads of their own, and
    // either may answer first.
    let within = until("the new lines", &ui, |a| a["vram"]["memory"]["line"] == json!(6 * GIB) && a["ram"]["line"] == json!(30 * GIB));
    assert_eq!(within["level"], "within");
    // Another program fills the GPU: nearly full, whoever fills it.
    used.store(8 * GIB - 100 * MIB, Ordering::SeqCst);
    speech.store(GIB, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(1600));
    until("nearly full", &ui, |a| a["level"] == "nearly_full");
    ui.stop();
}

#[test]
fn without_a_gpu_reading_the_main_memory_is_still_given() {
    let ui = start(Arc::new(|| Ok(sample(Duration::ZERO))), Arc::new(|| Err(UNSUPPORTED)));
    ui.ready();
    let answer = until("the reading ends", &ui, |a| a["state"] == "ready");
    assert!(answer["vram"].is_null(), "{answer}");
    assert_eq!(answer["ram"]["line"], json!(28 * GIB));
    assert_eq!(answer["level"], "within");
    ui.stop();
}

#[test]
fn a_pc_with_only_an_integrated_gpu_has_no_gpu_memory_whatever_its_size() {
    // An APU whose firmware gives its GPU 2 GiB of the main memory, which the app uses. It works in
    // the main memory: the readout gives no GPU memory, so no line of 0 is drawn for those 2 GiB.
    let apu = Gpu {
        name: "Granite Ridge [Radeon 610M]".into(),
        total: Some(2 * GIB),
        used: Some(187 * MIB),
        app: AppUsage { speech: 0, conversion: 0, other: 163 * MIB },
        app_shared: None,
        integrated: true,
    };
    let ui = start(Arc::new(|| Ok(sample(Duration::ZERO))), Arc::new(move || Ok(vec![apu.clone()])));
    ui.ready();
    // One reading of the GPUs serves both answers: the flow panel's says when it has ended.
    let deadline = Instant::now() + Duration::from_secs(10);
    let gpus = loop {
        let answer = ui.ok("/get/data/gpu_memory", None);
        if answer["state"] == "ready" {
            break answer;
        }
        assert!(Instant::now() < deadline, "the GPUs' reading: {answer}");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(gpus["gpus"][0]["integrated"], true, "{gpus}");
    let answer = until("the processes' reading", &ui, |a| a["state"] == "ready");
    assert!(answer["vram"].is_null(), "{answer}");
    assert_eq!(answer["level"], "within", "{answer}");
    ui.stop();
}

#[test]
fn unsupported_and_failed_readings_say_so_without_numbers() {
    let ui = start(Arc::new(|| Err(UNSUPPORTED)), Arc::new(|| Err(UNSUPPORTED)));
    ui.ready();
    let answer = until("the reading ends", &ui, |a| a["state"] != "measuring");
    assert_eq!((answer["state"].clone(), answer["ram"].clone(), answer["level"].clone()), (json!("unsupported"), Value::Null, Value::Null));
    ui.stop();

    let ui = start(Arc::new(|| panic!("a failure reading the processes")), Arc::new(|| Err(UNSUPPORTED)));
    ui.ready();
    let answer = until("the reading ends", &ui, |a| a["state"] != "measuring");
    assert_eq!((answer["state"].clone(), answer["ram"].clone(), answer["cpu"].clone()), (json!("failed"), Value::Null, Value::Null));
    ui.stop();
}
