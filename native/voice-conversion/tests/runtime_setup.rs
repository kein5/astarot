//! The consent-gated setup of a runtime (`RuntimeSetup`), from its request to its receipt: small
//! runtimes of the pinned kind served from memory (astarot-test-fakes), archives made here, and
//! the stand-in worker's check.

mod common;

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use astarot_ops::downloads::staging::RootLease;
use astarot_ops::downloads::transport::Transport;
use astarot_test_fakes::archive::zip;
use astarot_test_fakes::transport::Served;
use astarot_voice_conversion::runtime::{self, Asset, Library, Runtime, RuntimeSetup, SetupOptions, SetupRequest, Target, ONNX_CUDA, ONNX_DIRECTML};
use astarot_voice_conversion::Code;
use common::{eventually, TIMEOUT};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

const LIBRARY: &str = "https://api.nuget.org/v3-flatcontainer/ort/1/ort.zip";
const MEMBER: &str = "runtimes/linux-x64/native/libonnxruntime.so";
const ASSET: &str = "https://huggingface.co/rmvpe.onnx";
const NETWORK: &[u8] = b"the network";
/// A job's phases while it runs.
const ACTIVE: [&str; 5] = ["queued", "libraries", "assets", "verifying", "cancelling"];

fn library(url: &str, archive: &[u8], members: &[(&str, &str)]) -> Library {
    Library { url: url.into(), size: archive.len() as u64, sha256: sha256_hex(archive), members: members.iter().map(|(member, name)| (member.to_string(), name.to_string())).collect() }
}

/// The archive of [`small`]'s libraries: ONNX Runtime's library and a file the setup leaves out.
fn pinned_archive() -> Vec<u8> {
    zip(&[(MEMBER, b"onnx runtime"), ("LICENSE", b"license")])
}

/// A small runtime of the pinned kind, served: one archive holding ONNX Runtime's library, and
/// one network.
fn small(served: &Served, id: &'static str, device: &'static str) -> Runtime {
    let archive = pinned_archive();
    served.serve(LIBRARY, archive.clone());
    served.serve(ASSET, NETWORK.to_vec());
    Runtime {
        id,
        name: "A runtime",
        assets: vec![Asset { url: ASSET.into(), path: "rmvpe/rmvpe.onnx".into(), size: NETWORK.len() as u64, sha256: sha256_hex(NETWORK) }],
        license: "MIT",
        licenses: vec!["https://example.invalid/LICENSE".into()],
        notice: "rvc_cpu",
        download_bytes: archive.len() as u64 + NETWORK.len() as u64,
        disk_bytes: 1000,
        libraries: vec![library(LIBRARY, &archive, &[(MEMBER, "libonnxruntime.so")])],
        device,
    }
}

fn options(root: &Path, served: &Served, runtime: &Runtime) -> SetupOptions {
    SetupOptions {
        root: root.to_owned(),
        target: Some(Target::Linux),
        transport: Arc::new(served.clone()),
        gpu_check: Arc::new(|| false),
        worker: common::worker(),
        voicevox_worker: None,
        free_space: Arc::new(|_| None),
        entries: Some(vec![runtime.clone()]),
        loaded: Arc::new(Vec::new),
    }
}

fn request(runtime: &Runtime) -> SetupRequest {
    SetupRequest::consented(runtime)
}

/// The job of `id` once it has ended.
fn finished(setup: &RuntimeSetup, id: &str) -> Value {
    let mut job = Value::Null;
    eventually("the setup's end", || {
        job = setup.state()["jobs"][id].clone();
        !ACTIVE.contains(&job["phase"].as_str().unwrap_or(""))
    });
    job
}

/// A whole setup of `runtime` with `options`, to its end.
fn set_up(options: SetupOptions, runtime: &Runtime) -> (RuntimeSetup, Value) {
    let setup = RuntimeSetup::new(options);
    setup.start(&request(runtime)).unwrap();
    let job = finished(&setup, runtime.id);
    (setup, job)
}

/// The names in `folder`, sorted.
fn listed(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder).map(|entries| entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

/// Connections that open only when the test lets them: each `open` says it has begun, then waits
/// for `release` (at most 30 s) before it answers as the inner transport does. What the test does
/// in between happens while the connection is opening, however late the test's thread runs.
#[derive(Default)]
struct Gate {
    opening: AtomicBool,
    released: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn transport(self: &Arc<Self>, inner: Arc<dyn Transport>) -> Arc<dyn Transport> {
        let gate = self.clone();
        Arc::new(move |url: &str| {
            gate.opening.store(true, Ordering::SeqCst);
            let released = gate.released.lock().unwrap();
            drop(gate.changed.wait_timeout_while(released, Duration::from_secs(30), |released| !*released).unwrap());
            inner.open(url)
        })
    }

    fn wait_for_opening(&self) {
        eventually("the connection opening", || self.opening.load(Ordering::SeqCst));
    }

    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

#[test]
fn nothing_is_fetched_without_consent_to_the_runtime_offered() {
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    let setup = RuntimeSetup::new(options(dir.path(), &served, &runtime));
    let version = runtime::version_of(&runtime);
    // The request's shape is the core's to read (`protocol::input`): here, its consent comes first,
    // then the runtime and the version the catalog lists.
    let asked = |id: Option<&str>, consent: bool, version: Option<&str>| SetupRequest { id: id.map(str::to_owned), consent, version: version.map(str::to_owned) };
    for (request, code) in [
        (asked(Some("rvc"), false, Some(&version)), Code::ConsentRequired),
        (asked(None, false, None), Code::ConsentRequired),
        (asked(Some("seed-vc"), true, Some(&version)), Code::VcRuntimeChanged),
        (asked(None, true, Some(&version)), Code::VcRuntimeChanged),
        (asked(Some("rvc"), true, Some("0000000000000000")), Code::VcRuntimeChanged),
        (asked(Some("rvc"), true, None), Code::VcRuntimeChanged),
    ] {
        assert_eq!(setup.start(&request).unwrap_err(), code, "{request:?}");
    }
    assert!(served.fetched().is_empty());
    assert_eq!((setup.state()["jobs"].clone(), setup.state()["installed"].clone()), (json!({}), json!({})));
    // The catalog offers what the setup was given, where it will be set up.
    let row = &setup.catalog()["runtimes"][0];
    assert_eq!((row["id"].as_str(), row["version"].as_str(), row["device"].as_str()), (Some("rvc"), Some(version.as_str()), Some("cpu")));
    assert_eq!(row["destination"], json!(dir.path().join("rvc").to_string_lossy()));
}

#[test]
fn a_setup_fetches_checks_and_puts_the_runtime_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("rvc");
    // What the earlier, PyTorch-based setup left in the same folder goes once this one is done.
    fs::create_dir_all(folder.join("venv")).unwrap();
    fs::write(folder.join("venv/pyvenv.cfg"), "x").unwrap();
    fs::create_dir_all(folder.join(".cache")).unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    // As a network gives them: a few bytes at a time.
    served.pieces(LIBRARY, 7);
    served.pieces(ASSET, 3);
    let setup = RuntimeSetup::new(options(dir.path(), &served, &runtime));
    let started = setup.start(&request(&runtime)).unwrap();
    let job_id = started["jobs"]["rvc"]["job_id"].as_str().unwrap().to_owned();
    assert!(job_id.len() == 32 && job_id.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(started["jobs"]["rvc"]["steps"], 3);
    let job = finished(&setup, "rvc");
    assert_eq!((job["phase"].as_str(), job["step"].as_u64(), job["job_id"].as_str()), (Some("ready"), Some(3), Some(job_id.as_str())));
    assert_eq!((job["error_code"].clone(), job["warning_code"].clone(), job["path"].clone()), (Value::Null, Value::Null, json!(folder.to_string_lossy())));
    assert_eq!(served.fetched(), [LIBRARY, ASSET]);
    assert_eq!(fs::read(folder.join("lib/libonnxruntime.so")).unwrap(), b"onnx runtime");
    assert_eq!(listed(&folder.join("lib")), ["libonnxruntime.so"], "only the named files are taken");
    assert_eq!(fs::read(folder.join("assets/rmvpe/rmvpe.onnx")).unwrap(), NETWORK);
    let receipt: Value = serde_json::from_str(&fs::read_to_string(folder.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt, json!({ "version": runtime::version_of(&runtime), "id": "rvc" }));
    // Only the runtime is left: no archive, no steps to resume, nothing of the earlier setup.
    assert_eq!(listed(&folder), ["assets", "lib", "receipt.json"]);
    assert_eq!(setup.state()["installed"]["rvc"], json!(folder.to_string_lossy()));
    assert!(setup.close(TIMEOUT));
}

#[test]
fn one_setup_runs_at_a_time_and_a_cancel_stops_it_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    // The archive's first 10 bytes come, then nothing.
    served.hold_after(LIBRARY, 10);
    let setup = RuntimeSetup::new(options(dir.path(), &served, &runtime));
    let job_id = setup.start(&request(&runtime)).unwrap()["jobs"]["rvc"]["job_id"].as_str().unwrap().to_owned();
    // The job tells how far its step has come.
    let size = runtime.libraries[0].size;
    eventually("the first bytes counted", || {
        let job = &setup.state()["jobs"]["rvc"];
        job["phase"] == "libraries" && job["step"] == 1 && job["received_bytes"] == 10 && job["total_bytes"] == size
    });
    assert_eq!(setup.start(&request(&runtime)).unwrap_err(), Code::VcRuntimeBusy);
    assert_eq!(setup.cancel("rvc", "another job").unwrap_err(), Code::StaleJob);
    assert_eq!(setup.cancel(ONNX_CUDA, &job_id).unwrap_err(), Code::StaleJob);
    // The cancel cuts the held download, which may end the job before the answer is read.
    let answer = setup.cancel("rvc", &job_id).unwrap();
    assert!(["cancelling", "cancelled"].contains(&answer["jobs"]["rvc"]["phase"].as_str().unwrap()), "{answer}");
    assert_eq!(finished(&setup, "rvc")["phase"], "cancelled");
    assert!(!dir.path().join("rvc/lib").exists());
    // Over, a job stays as it ended, and a new setup may start.
    assert_eq!(setup.cancel("rvc", &job_id).unwrap()["jobs"]["rvc"]["phase"], "cancelled");
    setup.start(&request(&runtime)).unwrap();
    assert_eq!(finished(&setup, "rvc")["phase"], "ready");
    assert!(setup.close(TIMEOUT));
}

#[test]
fn a_cancel_during_the_check_ends_the_workers_check() {
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    // The stand-in worker's probe waits while this file is there.
    fs::create_dir_all(dir.path().join("rvc")).unwrap();
    fs::write(dir.path().join("rvc/probe-hold"), "").unwrap();
    let setup = RuntimeSetup::new(options(dir.path(), &served, &runtime));
    let job_id = setup.start(&request(&runtime)).unwrap()["jobs"]["rvc"]["job_id"].as_str().unwrap().to_owned();
    eventually("the worker holding its check", || dir.path().join("rvc/probe-started").exists());
    let began = Instant::now();
    setup.cancel("rvc", &job_id).unwrap();
    assert_eq!(finished(&setup, "rvc")["phase"], "cancelled");
    assert!(began.elapsed() < Duration::from_secs(10), "the check ran to its end");
    assert!(!dir.path().join("rvc/receipt.json").exists());
}

#[test]
fn a_closed_setup_stops_its_work_and_takes_no_more() {
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    served.hold(LIBRARY);
    let setup = RuntimeSetup::new(options(dir.path(), &served, &runtime));
    setup.start(&request(&runtime)).unwrap();
    eventually("the archive's download", || served.fetched() == [LIBRARY]);
    assert!(setup.close(TIMEOUT));
    assert_eq!(setup.state()["jobs"]["rvc"]["phase"], "cancelled");
    assert_eq!(setup.start(&request(&runtime)).unwrap_err(), Code::VcRuntimeClosed);
    // Asked to close before anything ran: refused at once, and a close has nothing to wait for.
    let other = RuntimeSetup::new(options(dir.path(), &served, &runtime));
    other.request_close();
    assert_eq!(other.start(&request(&runtime)).unwrap_err(), Code::VcRuntimeClosed);
    assert!(other.close(Duration::ZERO));
}

#[test]
fn a_close_does_not_wait_past_its_time_for_a_download_that_cannot_be_stopped_yet() {
    // A connection still opening has nothing to abort: the close gives up at its time, and the
    // setup ends once the connection has opened.
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    let gate = Arc::new(Gate::default());
    let setup = RuntimeSetup::new(SetupOptions { transport: gate.transport(Arc::new(served.clone())), ..options(dir.path(), &served, &runtime) });
    setup.start(&request(&runtime)).unwrap();
    gate.wait_for_opening();
    let began = Instant::now();
    assert!(!setup.close(Duration::from_millis(50)));
    assert!(began.elapsed() < Duration::from_secs(5), "the close waited for the connection");
    gate.release();
    eventually("the setup's end", || setup.state()["jobs"]["rvc"]["phase"] == "cancelled");
    assert!(!dir.path().join("rvc/lib").exists());
}

#[test]
fn a_failed_setup_names_its_step_keeps_what_it_finished_and_goes_on_from_there() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("rvc");
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    // Longer than the pin, then as long but other bytes: neither is kept.
    for wrong in [b"not the network".as_slice(), b"the netw0rk"] {
        served.serve(ASSET, wrong.to_vec());
        let (_, job) = set_up(options(dir.path(), &served, &runtime), &runtime);
        assert_eq!((job["phase"].as_str(), job["error_code"].as_str()), (Some("failed"), Some("vc_runtime_assets_failed")));
        assert!(!folder.join("assets/rmvpe/rmvpe.onnx").exists());
    }
    assert!(folder.join("lib/libonnxruntime.so").is_file(), "the finished step is kept");
    let steps: Value = serde_json::from_str(&fs::read_to_string(folder.join(".steps.json")).unwrap()).unwrap();
    assert_eq!(steps, json!({ "version": runtime::version_of(&runtime), "steps": ["libraries"] }));
    // The pinned network: the setup goes on from the networks. A resumed setup asks for no room.
    served.serve(ASSET, NETWORK.to_vec());
    let little_room = SetupOptions { free_space: Arc::new(|_| Some(0)), ..options(dir.path(), &served, &runtime) };
    let (_, job) = set_up(little_room, &runtime);
    assert_eq!(job["phase"], "ready");
    assert_eq!(served.fetched(), [LIBRARY, ASSET, ASSET, ASSET], "the libraries were not fetched again");
}

#[test]
fn an_archive_that_is_not_the_pinned_one_fails_the_libraries() {
    type Spoil = fn(&Path, &Served, &mut Runtime);
    let cases: [(&str, Spoil); 6] = [
        ("nowhere to be found", |_, _, runtime| runtime.libraries[0].url = "https://api.nuget.org/elsewhere.zip".into()),
        ("longer than its pin", |_, served, _| served.serve(LIBRARY, [pinned_archive(), b"more".to_vec()].concat())),
        ("as long, other bytes", |_, served, _| {
            let mut other = pinned_archive();
            other[0] ^= 1;
            served.serve(LIBRARY, other);
        }),
        ("a dropped connection", |_, served, _| served.cut(LIBRARY, 10)),
        ("without the file named", |_, served, runtime| {
            let without = zip(&[("LICENSE", b"license")]);
            served.serve(LIBRARY, without.clone());
            runtime.libraries = vec![library(LIBRARY, &without, &[(MEMBER, "libonnxruntime.so")])];
        }),
        // The library cannot be written where it goes.
        ("a folder in the way", |root, _, _| fs::create_dir_all(root.join("rvc/lib.part/libonnxruntime.so")).unwrap()),
    ];
    for (case, spoil) in cases {
        let dir = tempfile::tempdir().unwrap();
        let served = Served::new();
        let mut runtime = small(&served, "rvc", "cpu");
        spoil(dir.path(), &served, &mut runtime);
        let (_, job) = set_up(options(dir.path(), &served, &runtime), &runtime);
        assert_eq!((job["phase"].as_str(), job["error_code"].as_str()), (Some("failed"), Some("vc_runtime_libraries_failed")), "{case}");
        assert!(!dir.path().join("rvc/lib").exists(), "{case}");
        // Only the pinned archive is kept, for the next run to take as it is.
        let pinned = ["without the file named", "a folder in the way"].contains(&case);
        assert_eq!(dir.path().join("rvc/downloads/ort.zip").exists(), pinned, "{case}");
    }
}

#[test]
fn new_libraries_that_cannot_take_their_place_fail_the_step_and_the_earlier_ones_stay() {
    // #517: the libraries in place are moved aside only once the new ones can take their place.
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("rvc");
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    assert_eq!(set_up(options(dir.path(), &served, &runtime), &runtime).1["phase"], "ready");
    fs::write(folder.join("lib/earlier-only"), "").unwrap();
    // Where the earlier libraries would be moved aside, something that is not a folder.
    fs::write(folder.join("lib.previous"), "").unwrap();
    let (_, job) = set_up(options(dir.path(), &served, &runtime), &runtime);
    assert_eq!((job["phase"].as_str(), job["error_code"].as_str()), (Some("failed"), Some("vc_runtime_libraries_failed")));
    assert_eq!(listed(&folder.join("lib")), ["earlier-only", "libonnxruntime.so"]);
    assert_eq!(fs::read(folder.join("lib/libonnxruntime.so")).unwrap(), b"onnx runtime");
}

#[test]
fn what_an_earlier_run_already_has_is_not_fetched_again() {
    // An archive and a network already there, of their pinned sizes and SHA-256, are taken as
    // they are.
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("rvc");
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    fs::create_dir_all(folder.join("downloads")).unwrap();
    fs::write(folder.join("downloads/ort.zip"), pinned_archive()).unwrap();
    fs::create_dir_all(folder.join("assets/rmvpe")).unwrap();
    fs::write(folder.join("assets/rmvpe/rmvpe.onnx"), NETWORK).unwrap();
    let (_, job) = set_up(options(dir.path(), &served, &runtime), &runtime);
    assert_eq!(job["phase"], "ready");
    assert!(served.fetched().is_empty(), "{:?}", served.fetched());
    // Ones of the same sizes but other bytes are fetched again.
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("rvc");
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    fs::create_dir_all(folder.join("downloads")).unwrap();
    fs::write(folder.join("downloads/ort.zip"), vec![0; runtime.libraries[0].size as usize]).unwrap();
    fs::create_dir_all(folder.join("assets/rmvpe")).unwrap();
    fs::write(folder.join("assets/rmvpe/rmvpe.onnx"), vec![0; NETWORK.len()]).unwrap();
    assert_eq!(set_up(options(dir.path(), &served, &runtime), &runtime).1["phase"], "ready");
    assert_eq!(served.fetched(), [LIBRARY, ASSET]);
    // Of two archives, the one unpacked before the second failed is not fetched again.
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let mut runtime = small(&served, "rvc", "cpu");
    let second = "https://files.pythonhosted.org/packages/cuda.zip";
    let archive = zip(&[("cuda/libcudart.so.13", b"cuda")]);
    runtime.libraries.push(library(second, &archive, &[("cuda/libcudart.so.13", "libcudart.so.13")]));
    served.cut(second, 2);
    served.serve(second, archive);
    let (_, job) = set_up(options(dir.path(), &served, &runtime), &runtime);
    assert_eq!(job["error_code"], "vc_runtime_libraries_failed");
    assert_eq!(set_up(options(dir.path(), &served, &runtime), &runtime).1["phase"], "ready");
    assert_eq!(served.fetched(), [LIBRARY, second, second, ASSET]);
    assert_eq!(listed(&dir.path().join("rvc/lib")), ["libcudart.so.13", "libonnxruntime.so"]);
}

#[test]
fn a_setup_needs_room_on_the_disk_and_its_folder_to_itself() {
    // Too little room for the runtime: nothing is fetched.
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    let room = |free: u64| SetupOptions { free_space: Arc::new(move |_| Some(free)), ..options(dir.path(), &served, &runtime) };
    let (_, job) = set_up(room(runtime.disk_bytes - 1), &runtime);
    assert_eq!(job["error_code"], "vc_runtime_space");
    assert!(served.fetched().is_empty());
    assert_eq!(set_up(room(runtime.disk_bytes), &runtime).1["phase"], "ready");
    // Another setup holds the folder.
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    let mut lease = RootLease::new(dir.path());
    lease.acquire().unwrap();
    assert_eq!(set_up(options(dir.path(), &served, &runtime), &runtime).1["error_code"], "vc_runtime_busy");
    lease.close();
    assert_eq!(set_up(options(dir.path(), &served, &runtime), &runtime).1["phase"], "ready");
    // A folder that cannot be made.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a file");
    fs::write(&file, "").unwrap();
    let (_, job) = set_up(options(&file, &served, &runtime), &runtime);
    assert_eq!((job["phase"].as_str(), job["error_code"].as_str()), (Some("failed"), Some("vc_runtime_libraries_failed")));
}

#[test]
fn the_workers_check_decides_whether_a_runtime_is_ready_and_warns_when_its_gpu_cannot_run_it() {
    // (runtime, device, the probe's exit, phase, warning): a GPU runtime still runs on the CPU
    // (exit 3), a CPU one has nothing to fall back to.
    for (id, device, exit, phase, warning) in [
        ("rvc", "cpu", None, "ready", None),
        ("rvc", "cpu", Some("3"), "failed", None),
        ("rvc", "cuda", Some("3"), "ready", Some("vc_runtime_gpu_unusable_cpu")),
        (ONNX_CUDA, "cuda", Some("3"), "ready", Some("onnx_runtime_gpu_unusable")),
        (ONNX_DIRECTML, "directml", Some("3"), "ready", Some("onnx_runtime_directml_unusable")),
        ("rvc", "cuda", Some("4"), "failed", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let served = Served::new();
        let runtime = small(&served, id, device);
        if let Some(exit) = exit {
            fs::create_dir_all(dir.path().join(id)).unwrap();
            fs::write(dir.path().join(id).join("probe-exit"), exit).unwrap();
        }
        let (_, job) = set_up(options(dir.path(), &served, &runtime), &runtime);
        assert_eq!((job["phase"].as_str(), job["warning_code"].as_str()), (Some(phase), warning), "{id} {device} {exit:?}");
        if phase == "failed" {
            assert_eq!(job["error_code"], "vc_runtime_check_failed");
            assert!(!dir.path().join(id).join("receipt.json").exists());
        }
    }
    // No worker to check with.
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    let (_, job) = set_up(SetupOptions { worker: dir.path().join("no-worker"), ..options(dir.path(), &served, &runtime) }, &runtime);
    assert_eq!(job["error_code"], "vc_runtime_check_failed");
}

#[test]
fn a_record_of_finished_steps_that_is_not_this_setups_is_started_over() {
    // Another version's steps, a record of the wrong shape, or a file that is not one at all:
    // nothing is taken as finished, and the setup runs every step.
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    let version = runtime::version_of(&runtime);
    for record in [json!({ "version": "0000000000000000", "steps": ["libraries", "assets"] }).to_string(), json!({ "version": version, "steps": "libraries" }).to_string(), "not json".into()] {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("rvc")).unwrap();
        fs::write(dir.path().join("rvc/.steps.json"), &record).unwrap();
        let before = served.fetched().len();
        assert_eq!(set_up(options(dir.path(), &served, &runtime), &runtime).1["phase"], "ready", "{record}");
        assert_eq!(served.fetched()[before..], [LIBRARY, ASSET], "{record}");
    }
}

#[test]
fn a_step_that_fails_while_it_is_cancelled_ends_as_cancelled() {
    // The archive's connection is slow to open and then refused; the cancel came meanwhile.
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    let refused: Arc<dyn Transport> =
        Arc::new(|_: &str| -> Result<Box<dyn astarot_ops::downloads::transport::Body>, astarot_ops::downloads::Error> { Err(astarot_ops::downloads::Error::Other("refused".into())) });
    let gate = Arc::new(Gate::default());
    let setup = RuntimeSetup::new(SetupOptions { transport: gate.transport(refused), ..options(dir.path(), &served, &runtime) });
    let job_id = setup.start(&request(&runtime)).unwrap()["jobs"]["rvc"]["job_id"].as_str().unwrap().to_owned();
    gate.wait_for_opening();
    assert_eq!(setup.cancel("rvc", &job_id).unwrap()["jobs"]["rvc"]["phase"], "cancelling");
    // Only now is the connection refused.
    gate.release();
    let job = finished(&setup, "rvc");
    assert_eq!((job["phase"].as_str(), job["error_code"].clone()), (Some("cancelled"), Value::Null));
}

#[test]
fn libraries_the_app_has_loaded_take_their_place_at_its_next_start() {
    // On Windows the app's own ONNX Runtime keeps its folder until the app ends (#900): a repair
    // leaves the new libraries for the next start, and does not check them where they cannot run.
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("rvc");
    let served = Served::new();
    let runtime = small(&served, "rvc", "cpu");
    let loaded = folder.join("lib").join("libonnxruntime.so");
    let windows = || SetupOptions {
        target: Some(Target::Windows),
        loaded: Arc::new({
            let loaded = loaded.clone();
            move || vec![loaded.clone()]
        }),
        ..options(dir.path(), &served, &runtime)
    };
    let (setup, job) = set_up(windows(), &runtime);
    assert_eq!(job["phase"], "ready", "the first setup has nothing loaded yet");
    fs::write(folder.join("lib/earlier-only"), "").unwrap();
    // A check now would fail: it must not run. The other steps still do.
    fs::write(folder.join("probe-exit"), "4").unwrap();
    fs::remove_file(folder.join("assets/rmvpe/rmvpe.onnx")).unwrap();
    setup.start(&request(&runtime)).unwrap();
    let job = finished(&setup, "rvc");
    assert_eq!((job["phase"].as_str(), job["path"].clone()), (Some("restart_required"), json!(folder.to_string_lossy())));
    assert_eq!(fs::read(folder.join("assets/rmvpe/rmvpe.onnx")).unwrap(), NETWORK);
    assert!(folder.join("lib/earlier-only").is_file(), "the libraries in use stay");
    assert!(folder.join("lib.part/libonnxruntime.so").is_file() && folder.join("lib.at-next-start.json").is_file());
    drop(setup);
    // The next start puts them in place before anything loads them.
    let next = RuntimeSetup::new(windows());
    assert_eq!(listed(&folder.join("lib")), ["libonnxruntime.so"]);
    assert!(!folder.join("lib.part").exists() && !folder.join("lib.at-next-start.json").exists());
    assert_eq!(next.state()["installed"]["rvc"], json!(folder.to_string_lossy()));
}

#[cfg(unix)]
#[test]
fn the_voicevox_runtime_is_checked_by_its_worker() {
    // The VOICEVOX worker's check (`--check`) runs on the GPU route where the runtime has one: a
    // runtime whose GPU route cannot start still runs on the CPU (exit 3).
    let worker = tempfile::tempdir().unwrap();
    let check = worker.path().join("astarot-voicevox-worker");
    common::script(&check, r#"echo "$5" > "$3/checked-device"; exit "$(cat "$3/check-exit" 2>/dev/null || echo 0)""#);
    for (device, exit, phase, asked, warning) in [
        ("directml", None, "ready", "gpu", None),
        ("directml", Some("3"), "ready", "gpu", Some("voicevox_gpu_unusable")),
        ("cpu", None, "ready", "cpu", None),
        ("cpu", Some("3"), "failed", "cpu", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(runtime::VOICEVOX);
        let served = Served::new();
        let runtime = small(&served, runtime::VOICEVOX, device);
        if let Some(exit) = exit {
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("check-exit"), exit).unwrap();
        }
        let (_, job) = set_up(SetupOptions { voicevox_worker: Some(check.clone()), ..options(dir.path(), &served, &runtime) }, &runtime);
        assert_eq!((job["phase"].as_str(), job["warning_code"].as_str()), (Some(phase), warning), "{device} {exit:?}");
        assert_eq!(fs::read_to_string(folder.join("checked-device")).unwrap().trim(), asked);
    }
    // A package without the VOICEVOX worker cannot check it.
    let dir = tempfile::tempdir().unwrap();
    let served = Served::new();
    let runtime = small(&served, runtime::VOICEVOX, "cpu");
    assert_eq!(set_up(options(dir.path(), &served, &runtime), &runtime).1["error_code"], "vc_runtime_check_failed");
}

#[cfg(unix)]
#[test]
fn llama_cpps_server_is_checked_by_listing_its_devices() {
    // The server from the archive lists its devices and ends. The archive keeps no file modes:
    // the setup makes the server executable itself. A Vulkan build that lists no Vulkan device
    // still runs on the CPU, with a warning.
    for (printed, phase, warning) in [
        (r#"test "$NO_COLOR" = 1 || exit 2; echo "Available devices:"; echo "  Vulkan0: A GPU""#, "ready", None),
        (r#"echo "Available devices:""#, "ready", Some("llamacpp_no_gpu")),
        // A long log before the device: all of it is read.
        (r#"i=0; while [ $i -lt 40 ]; do echo "load_backend: loaded a backend from a library of its own"; i=$((i+1)); done; echo "  Vulkan0: A GPU""#, "ready", None),
        (r#"echo "Vulkan0: A GPU"; exit 1"#, "failed", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let served = Served::new();
        let server = format!("#!/bin/sh\n{printed}\n");
        let archive = zip(&[("llama/llama-server", server.as_bytes())]);
        let url = "https://github.com/ggml-org/llama.cpp/releases/download/b1/llama.zip";
        served.serve(url, archive.clone());
        let runtime = Runtime {
            id: runtime::LLAMACPP_VULKAN,
            assets: Vec::new(),
            libraries: vec![library(url, &archive, &[("llama/llama-server", runtime::llama_server_name(Target::Linux))])],
            device: "vulkan",
            ..small(&served, runtime::LLAMACPP_VULKAN, "vulkan")
        };
        let (_, job) = set_up(options(dir.path(), &served, &runtime), &runtime);
        assert_eq!((job["phase"].as_str(), job["warning_code"].as_str()), (Some(phase), warning), "{printed}");
        use std::os::unix::fs::PermissionsExt;
        let server = fs::metadata(dir.path().join(runtime::LLAMACPP_VULKAN).join("lib/llama-server")).unwrap();
        assert_eq!(server.permissions().mode() & 0o777, 0o755, "{printed}");
    }
}
