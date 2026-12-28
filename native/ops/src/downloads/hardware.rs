//! Inspect the fixed speech.cpp device list, without models or network access ([`hardware.py`]).
//!
//! [`hardware.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/hardware.py

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::json::{Json, Object};
use crate::process::{Keep, OwnedChild, RunError, Running};

const MAX_DEVICES: usize = 32;
/// Output beyond this is not a device list (`hardware_invalid`); it is read and dropped.
pub(crate) const OUTPUT_LIMIT: usize = 65536;
const MAX_TEXT: usize = 256;
const MAX_MEMORY: u64 = (1 << 53) - 1;

/// One row of `speech devices --json`. A memory that cannot be reported is `None`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Device {
    pub name: String,
    pub description: String,
    pub kind: String,
    pub memory_total: Option<u64>,
    pub memory_free: Option<u64>,
}

/// Checks the device list and returns its rows; anything doubtful is `hardware_invalid`,
/// never a guess of more capacity than reported.
pub fn parse_devices(value: &serde_json::Value) -> Result<Vec<Device>, &'static str> {
    const INVALID: &str = "hardware_invalid";
    let rows = value.get("devices").and_then(|d| d.as_array()).filter(|d| value.is_object() && d.len() <= MAX_DEVICES).ok_or(INVALID)?;
    let text_ok = |v: Option<&serde_json::Value>| -> Option<String> {
        let s = v?.as_str()?;
        (!s.is_empty() && s.chars().count() <= MAX_TEXT && !s.chars().any(|c| (c as u32) < 32)).then(|| s.to_string())
    };
    // An integer from 0 to 2^53-1, or null/missing. Booleans and floats are not integers.
    let memory = |v: Option<&serde_json::Value>| -> Result<Option<u64>, &'static str> {
        match v {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::Number(n)) => n.as_u64().filter(|m| *m <= MAX_MEMORY).map(Some).ok_or(INVALID),
            Some(_) => Err(INVALID),
        }
    };
    let mut out: Vec<Device> = Vec::new();
    for row in rows {
        let row = row.as_object().ok_or(INVALID)?;
        let name = text_ok(row.get("name")).ok_or(INVALID)?;
        let description = text_ok(row.get("description")).ok_or(INVALID)?;
        let kind = row.get("kind").and_then(|k| k.as_str()).filter(|k| ["cpu", "gpu", "igpu"].contains(k)).ok_or(INVALID)?;
        if out.iter().any(|d| d.name == name) {
            return Err(INVALID);
        }
        let (total, free) = (memory(row.get("memory_total"))?, memory(row.get("memory_free"))?);
        if let (Some(t), Some(f)) = (total, free) {
            if f > t {
                return Err(INVALID);
            }
        }
        // Zero total means the backend cannot report capacity. A zero free with a known
        // positive total is real exhaustion, never an unknown value.
        let (total, free) = if total.unwrap_or(0) == 0 { (None, None) } else { (total, free) };
        out.push(Device { name, description, kind: kind.to_string(), memory_total: total, memory_free: free });
    }
    Ok(out)
}

/// Where the bundled speech.cpp executable is, or why it cannot be used.
pub type BinarySource = Arc<dyn Fn() -> Result<PathBuf, String> + Send + Sync>;

#[derive(Clone)]
struct ProbeState {
    phase: &'static str,
    devices: Vec<Device>,
    measured_at_ms: Option<u64>,
    error_code: Option<&'static str>,
}

impl ProbeState {
    fn apply(&mut self, outcome: Result<Option<Vec<Device>>, &'static str>) {
        *self = match outcome {
            Ok(Some(devices)) => ProbeState { phase: "ready", devices, measured_at_ms: Some(now_ms()), error_code: None },
            Ok(None) => return,
            Err(code) => ProbeState { phase: "failed", devices: Vec::new(), measured_at_ms: self.measured_at_ms, error_code: Some(code) },
        };
    }
}

struct Shared {
    binary: BinarySource,
    timeout: Duration,
    state: Mutex<ProbeState>,
    closed: AtomicBool,
    child: Mutex<Option<Arc<OwnedChild>>>,
    worker: Mutex<Option<(thread::JoinHandle<()>, Arc<OnceLock<Instant>>)>>,
}

/// Asks speech.cpp for its devices in the background, one probe at a time.
pub struct HardwareProbe {
    shared: Arc<Shared>,
}

impl HardwareProbe {
    pub fn new(binary: BinarySource, timeout: Duration) -> Self {
        HardwareProbe {
            shared: Arc::new(Shared {
                binary,
                timeout,
                state: Mutex::new(ProbeState { phase: "unknown", devices: Vec::new(), measured_at_ms: None, error_code: None }),
                closed: AtomicBool::new(false),
                child: Mutex::new(None),
                worker: Mutex::new(None),
            }),
        }
    }

    /// `{phase, devices, measured_at_ms, error_code, observation_id}`.
    pub fn state(&self) -> Json {
        let state = self.shared.state.lock().unwrap().clone();
        let devices = state.devices.iter().map(Json::from_serialize).collect::<Vec<_>>();
        Object::new()
            .with("phase", state.phase)
            .with("devices", devices)
            .with("measured_at_ms", state.measured_at_ms)
            .with("error_code", state.error_code)
            .with("observation_id", observation_id())
            .into()
    }

    /// Starts a probe unless one is running. After [`close`](Self::close): `hardware_closed`.
    pub fn refresh(&self) -> Result<Json, &'static str> {
        self.refresh_with(|shared, finished| {
            thread::Builder::new().name("model-hardware".into()).spawn(move || {
                shared.run();
                finished.set(Instant::now()).expect("one completion per probe");
            })
        })
    }

    fn refresh_with(&self, spawn: impl FnOnce(Arc<Shared>, Arc<OnceLock<Instant>>) -> std::io::Result<thread::JoinHandle<()>>) -> Result<Json, &'static str> {
        {
            let mut worker = self.shared.worker.lock().unwrap();
            if self.shared.closed.load(Ordering::SeqCst) {
                return Err("hardware_closed");
            }
            let running = worker.as_ref().is_some_and(|(_, done)| done.get().is_none());
            if !running {
                // Publish probing only after spawn succeeds, before the worker can publish its result.
                let mut state = self.shared.state.lock().unwrap();
                let done = Arc::new(OnceLock::new());
                let handle = spawn(self.shared.clone(), done.clone()).map_err(|_| "hardware_unavailable")?;
                *state = ProbeState { phase: "probing", devices: Vec::new(), measured_at_ms: None, error_code: None };
                *worker = Some((handle, done));
            }
        }
        Ok(self.state())
    }

    /// Whether a probe child is running now (for tests and diagnostics).
    pub fn child_running(&self) -> bool {
        self.shared.child.lock().unwrap().as_ref().is_some_and(|c| c.running())
    }

    /// Stops a running probe (terminate, then kill after 0.2 s) and refuses new ones. `false`
    /// if the probe thread is still running at the deadline.
    pub fn close(&self, timeout: Duration) -> bool {
        self.close_until(Instant::now() + timeout)
    }

    fn close_until(&self, deadline: Instant) -> bool {
        {
            let _worker = self.shared.worker.lock().unwrap();
            self.shared.closed.store(true, Ordering::SeqCst);
            let mut state = self.shared.state.lock().unwrap();
            state.phase = "closed";
            state.devices.clear();
        }
        let child = self.shared.child.lock().unwrap().clone();
        if let Some(child) = &child {
            child.terminate();
        }
        let done = self.shared.worker.lock().unwrap().as_ref().map(|(_, done)| done.clone());
        let Some(done) = done else { return true };
        let wait_until = |until: Instant| {
            while done.get().is_none() && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait_until((Instant::now() + Duration::from_millis(200)).min(deadline));
        if let Some(child) = &child {
            child.kill();
        }
        wait_until(deadline);
        done.get().is_some_and(|finished| *finished <= deadline)
    }
}

impl Shared {
    fn run(&self) {
        let outcome = self.probe();
        let mut state = self.state.lock().unwrap();
        if !self.closed.load(Ordering::SeqCst) {
            state.apply(outcome);
        }
    }

    /// `Ok(None)`: closed before it started.
    fn probe(&self) -> Result<Option<Vec<Device>>, &'static str> {
        let binary = (self.binary)().map_err(|_| "hardware_unavailable")?;
        let running = {
            let mut slot = self.child.lock().unwrap();
            if self.closed.load(Ordering::SeqCst) {
                return Ok(None);
            }
            let running = Running::start(devices_command(&binary), Keep::First(OUTPUT_LIMIT), Keep::Nothing).map_err(|_| "hardware_unavailable")?;
            // `close` ends it from another thread.
            *slot = Some(running.child().clone());
            running
        };
        let waited = running.wait(self.timeout, &|| false);
        *self.child.lock().unwrap() = None;
        match waited {
            Err(RunError::TimedOut) => Err("hardware_timeout"),
            Err(_) => Err("hardware_unavailable"),
            Ok(output) if !output.status.success() => Err("hardware_failed"),
            Ok(output) if output.stdout.truncated => Err("hardware_invalid"),
            Ok(output) => {
                let value: serde_json::Value = serde_json::from_slice(&output.stdout.bytes).map_err(|_| "hardware_invalid")?;
                parse_devices(&value).map(Some)
            }
        }
    }
}

/// `<binary> devices --json` without stdin or stderr, with the update check and colours
/// turned off.
pub(crate) fn devices_command(binary: &Path) -> Command {
    let mut command = Command::new(binary);
    // Under the AppImage, the host's environment rather than the GUI's (#924, item 22).
    astarot_app_identity::appimage::restore_host_environment(&mut command);
    command.args(["devices", "--json"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).env("SPEECH_NO_UPDATE_CHECK", "1").env("NO_COLOR", "1");
    command
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn observation_id() -> String {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_failed_thread_start_preserves_the_previous_probe_state() {
        let probe = HardwareProbe::new(Arc::new(|| Err("unused".into())), Duration::ZERO);
        let result = probe.refresh_with(|_, _| Err(std::io::ErrorKind::WouldBlock.into()));
        assert_eq!(result.unwrap_err(), "hardware_unavailable");
        assert_eq!(probe.shared.state.lock().unwrap().phase, "unknown");
        assert!(probe.shared.worker.lock().unwrap().is_none());
    }

    #[test]
    fn close_checks_when_the_probe_finished_even_if_the_last_poll_is_late() {
        let start = Instant::now() - Duration::from_millis(10);
        let deadline = start + Duration::from_millis(6);
        for (elapsed, expected) in [(Some(5), true), (Some(6), true), (Some(9), false), (None, false)] {
            let probe = HardwareProbe::new(Arc::new(|| Err("unused".into())), Duration::ZERO);
            probe
                .refresh_with(|_, finished| {
                    if let Some(ms) = elapsed {
                        finished.set(start + Duration::from_millis(ms)).unwrap();
                    }
                    thread::Builder::new().spawn(|| {})
                })
                .unwrap();
            assert_eq!(probe.close_until(deadline), expected, "finished after {elapsed:?} ms");
        }
    }

    fn devices() -> serde_json::Value {
        json!({"devices": [
            {"name": "CPU", "description": "host CPU", "kind": "cpu", "memory_total": 0, "memory_free": 0},
            {"name": "Vulkan0", "description": "test GPU", "kind": "gpu", "memory_total": 8u64 << 30, "memory_free": 3u64 << 30},
        ]})
    }

    #[test]
    fn cancelling_before_the_probe_starts_leaves_the_previous_state_intact() {
        let probe = HardwareProbe::new(Arc::new(|| Ok(PathBuf::new())), Duration::ZERO);
        assert!(probe.close(Duration::ZERO));
        let cancelled = probe.shared.probe();
        assert_eq!(cancelled, Ok(None));

        // The closed flag normally prevents run from applying this result at all.
        // Exercise cancellation independently of that guard.
        let rows = parse_devices(&devices()).unwrap();
        let mut state = ProbeState { phase: "probing", devices: rows.clone(), measured_at_ms: Some(7), error_code: Some("hardware_timeout") };
        state.apply(cancelled);
        assert_eq!(state.phase, "probing");
        assert_eq!(state.devices, rows);
        assert_eq!(state.measured_at_ms, Some(7));
        assert_eq!(state.error_code, Some("hardware_timeout"));
    }

    #[test]
    fn device_memory_preserves_zero_and_missing_without_summing_gpus() {
        let mut data = devices();
        data["devices"][1]["memory_free"] = json!(0);
        data["devices"].as_array_mut().unwrap().push(json!({"name": "Vulkan1", "description": "shared", "kind": "igpu", "memory_total": null}));
        let rows = parse_devices(&data).unwrap();
        assert_eq!(rows[1].memory_free, Some(0));
        assert_eq!((rows[2].memory_total, rows[2].memory_free), (None, None));
        assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["CPU", "Vulkan0", "Vulkan1"]);
        // A CPU row whose total is 0 reports neither number.
        assert_eq!((rows[0].memory_total, rows[0].memory_free), (None, None));
    }

    #[test]
    fn bad_device_values_do_not_create_optimistic_capacity() {
        for (key, value) in [
            ("memory_free", json!(-1)),
            ("memory_free", json!(true)),
            ("memory_free", json!(9u64 << 30)),
            ("memory_total", json!("8 GB")),
            ("memory_total", json!(8.0)),
            ("name", json!("bad\nname")),
            ("name", json!("")),
            ("description", json!("x".repeat(257))),
            ("kind", json!("mystery")),
        ] {
            let mut data = devices();
            data["devices"][1][key] = value.clone();
            assert_eq!(parse_devices(&data), Err("hardware_invalid"), "{key}={value}");
        }
        assert_eq!(parse_devices(&json!({"devices": vec![json!(1); 1]})), Err("hardware_invalid"));
        assert_eq!(parse_devices(&json!([])), Err("hardware_invalid"));
        let too_many: Vec<_> = (0..33).map(|i| json!({"name": format!("D{i}"), "description": "d", "kind": "gpu"})).collect();
        assert_eq!(parse_devices(&json!({ "devices": too_many })), Err("hardware_invalid"));
    }

    #[test]
    fn duplicate_device_names_are_rejected() {
        let mut data = devices();
        let copy = data["devices"][1].clone();
        data["devices"].as_array_mut().unwrap().push(copy);
        assert_eq!(parse_devices(&data), Err("hardware_invalid"));
    }

    #[test]
    fn parse_devices_enforces_character_count_memory_limits_and_unknown_totals() {
        for n in [0, MAX_DEVICES] {
            let rows: Vec<_> = (0..n).map(|i| json!({"name": format!("D{i}"), "description": "d", "kind": "gpu"})).collect();
            assert_eq!(parse_devices(&json!({"devices": rows})).unwrap().len(), n);
        }
        let mut data = devices();
        data["devices"][1]["name"] = json!("猫".repeat(MAX_TEXT));
        data["devices"][1]["memory_total"] = json!(MAX_MEMORY);
        data["devices"][1]["memory_free"] = json!(MAX_MEMORY);
        let rows = parse_devices(&data).unwrap();
        assert_eq!(rows[1].memory_total, Some(MAX_MEMORY));
        assert_eq!(rows[1].memory_free, Some(MAX_MEMORY));

        data["devices"][1]["memory_total"] = json!(MAX_MEMORY + 1);
        assert_eq!(parse_devices(&data), Err("hardware_invalid"));

        // Zero total rejects non-zero free; null total drops non-zero free to (None, None).
        let mut unknown = devices();
        unknown["devices"][0]["memory_free"] = json!(1);
        assert_eq!(parse_devices(&unknown), Err("hardware_invalid"));
        unknown["devices"][0]["memory_total"] = json!(null);
        let rows = parse_devices(&unknown).unwrap();
        assert_eq!((rows[0].memory_total, rows[0].memory_free), (None, None));
        unknown["devices"][0]["memory_total"] = json!(42);
        unknown["devices"][0]["memory_free"] = json!(null);
        let rows = parse_devices(&unknown).unwrap();
        assert_eq!((rows[0].memory_total, rows[0].memory_free), (Some(42), None));
    }

    #[test]
    fn refresh_clears_previous_error_state() {
        let probe = HardwareProbe::new(Arc::new(|| Err("unused".into())), Duration::ZERO);
        probe.shared.state.lock().unwrap().apply(Err("hardware_timeout"));
        assert_eq!(probe.state().get("error_code").and_then(Json::as_str), Some("hardware_timeout"));

        let state = probe.refresh_with(|_, _| thread::Builder::new().spawn(|| {})).unwrap();
        assert_eq!(state.get("phase").and_then(Json::as_str), Some("probing"));
        assert_eq!(state.get("error_code"), Some(&Json::Null));
        assert_eq!(state.get("measured_at_ms"), Some(&Json::Null));
    }
}
