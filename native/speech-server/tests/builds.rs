//! Which bundled build a server starts, with two stand-in bundles as Linux ships them and one
//! as Windows does. Each bundle is a copy of `fake-speech` pinned by its own hash; no model,
//! GPU or Vulkan loader is used.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use astarot_speech_server::builds::{survey, Builds};
use astarot_error_codes::Detail;
use astarot_speech_server::bundle::{checked_bundle, file_sha256, origin, Build, EXECUTABLE, VERSION};
use astarot_speech_server::server::{Hooks, Launch, SpeechServer, State};
use astarot_speech_server::settings::{start_options, Profile};
use astarot_speech_server::{Code, SpeechServers};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-speech");

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("vrct-speech-builds-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        // Beside the stand-in, on its file system, so that it can be linked there.
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path.canonicalize().unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Puts the stand-in at `to`. On Unix as a hard link, never as a copy (#1073): a copy is open for
/// writing while it is written, a process another test of this process starts at that moment
/// holds that descriptor until it runs its own program, and running the copy then fails with
/// "Text file busy" (ETXTBSY). A layout made again in the same folder links it again. Windows has
/// no such failure (a child inherits no handle of the copy), and a file a running stand-in was
/// started from cannot be removed there under any of its names, so it is a copy there, as before.
fn place(to: &Path) {
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(to);
        std::fs::hard_link(FAKE, to).unwrap();
    }
    #[cfg(not(unix))]
    std::fs::copy(FAKE, to).unwrap();
}

/// How a stand-in Vulkan build behaves on the PC of the test.
#[derive(Clone, Copy)]
enum Pc {
    /// `speech devices` lists a separate GPU.
    Gpu,
    /// It runs and lists the CPU only (no GPU driver).
    NoGpu,
    /// It does not start: no `libvulkan.so.1`.
    NoLoader,
}


/// `root/name` with a copy of the stand-in and a `bundle.json` naming `variant`; returns its pin.
fn bundle(root: &Path, name: &str, variant: &str, pc: Pc) -> (String, String) {
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let binary = folder.join(EXECUTABLE);
    place(&binary);
    let meta = json!({"schema": 1, "version": astarot_speech_server::bundle::VERSION, "variant": variant});
    std::fs::write(folder.join("bundle.json"), meta.to_string()).unwrap();
    let cpu = json!({"name": "CPU", "description": "Fake CPU", "kind": "cpu", "memory_total": 1u64 << 34});
    let rows = match pc {
        Pc::Gpu => json!({"devices": [
            {"name": "Vulkan0", "description": "Fake GPU", "kind": "gpu", "memory_total": 1u64 << 33}, cpu]}),
        Pc::NoGpu => json!({"devices": [cpu]}),
        Pc::NoLoader => {
            std::fs::write(folder.join("no-loader"), b"").unwrap();
            json!({"devices": [cpu]})
        }
    };
    std::fs::write(folder.join("devices.json"), rows.to_string()).unwrap();
    (variant.to_owned(), file_sha256(&binary).unwrap())
}

/// The Linux layout: the Vulkan build in `speechcpp`, the CPU build in `speechcpp-cpu`.
fn linux(root: &Path, pc: Pc) -> Launch {
    let pins = vec![bundle(root, "speechcpp", "linux-x64-vulkan", pc), bundle(root, "speechcpp-cpu", "linux-x64-cpu", Pc::NoGpu)];
    let mut launch = Launch::bundles(vec![root.join("speechcpp"), root.join("speechcpp-cpu")]);
    launch.pins = pins.into();
    launch.start_timeout = Duration::from_secs(10);
    launch
}

/// The Windows layout: the one Vulkan build.
fn windows(root: &Path, pc: Pc) -> Launch {
    let pins = vec![bundle(root, "speechcpp", "windows-x64-vulkan", pc)];
    let mut launch = Launch::bundles(vec![root.join("speechcpp"), root.join("speechcpp-cpu")]);
    launch.pins = pins.into();
    launch.start_timeout = Duration::from_secs(10);
    launch
}

fn start(root: &Path, launch: Launch, device: &str) -> SpeechServer {
    start_with(root, launch, device, Hooks::default())
}

fn start_with(root: &Path, launch: Launch, device: &str, hooks: Hooks) -> SpeechServer {
    let model = root.join("tts.gguf");
    std::fs::write(&model, b"GGUF\0\0\0\0").unwrap();
    let settings = json!({"profiles": {"multilingual": {"model": model.to_str().unwrap(), "device": device}}});
    let options = start_options(&settings, Profile::Multilingual).unwrap();
    let server = SpeechServer::new(Profile::Multilingual, options, launch, hooks);
    server.start().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !matches!(server.health().state, State::Ready | State::Failed) {
        assert!(Instant::now() < deadline, "the server did not settle");
        std::thread::sleep(Duration::from_millis(10));
    }
    server
}

/// (state, build, device, notice, error) once the start settled; the server is closed.
fn outcome(root: &Path, launch: Launch, device: &str) -> (State, Option<Build>, String, Option<Code>, Option<Code>) {
    let server = start(root, launch, device);
    let health = server.health();
    let result = (health.state, server.build(), server.device(), health.notice, health.error_code);
    assert!(server.close(Duration::from_secs(3)));
    result
}

#[test]
fn linux_runs_the_cpu_build_for_the_cpu_and_the_vulkan_build_for_a_gpu() {
    let root = Folder::new();
    let ready = |build, device: &str| (State::Ready, Some(build), device.to_owned(), None, None);
    assert_eq!(outcome(&root.0, linux(&root.0, Pc::Gpu), "cpu"), ready(Build::Cpu, "cpu"));
    assert_eq!(outcome(&root.0, linux(&root.0, Pc::Gpu), "gpu"), ready(Build::Vulkan, "Vulkan0"));
    assert_eq!(outcome(&root.0, linux(&root.0, Pc::Gpu), "Vulkan0"), ready(Build::Vulkan, "Vulkan0"));
    assert_eq!(outcome(&root.0, linux(&root.0, Pc::Gpu), "auto"), ready(Build::Vulkan, "Vulkan0"));
    // A Vulkan build that runs but shows no GPU: auto is the CPU build, without a notice.
    assert_eq!(outcome(&root.0, linux(&root.0, Pc::NoGpu), "auto"), ready(Build::Cpu, "cpu"));
}

#[test]
fn linux_auto_falls_back_to_the_cpu_build_with_a_notice_when_vulkan_does_not_start() {
    let root = Folder::new();
    assert_eq!(
        outcome(&root.0, linux(&root.0, Pc::NoLoader), "auto"),
        (State::Ready, Some(Build::Cpu), "cpu".to_owned(), Some(Code::SpeechServerCpuFallback), None)
    );
    // A GPU the user chose is not moved to the CPU: the start fails and names the loader.
    let failed = outcome(&root.0, linux(&root.0, Pc::NoLoader), "gpu");
    assert_eq!(failed, (State::Failed, Some(Build::Vulkan), "gpu".to_owned(), None, Some(Code::SpeechServerVulkanMissing)));
    // The CPU choice never needs the loader.
    assert_eq!(outcome(&root.0, linux(&root.0, Pc::NoLoader), "cpu").0, State::Ready);
}

#[test]
fn the_owner_hears_of_the_device_only_when_the_start_resolved_another() {
    let root = Folder::new();
    for (asked, told) in [("auto", vec!["Vulkan0".to_owned()]), ("cpu", vec![])] {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hearing = heard.clone();
        let hooks = Hooks { on_device: Some(Box::new(move |device| hearing.lock().unwrap().push(device))), ..Hooks::default() };
        let server = start_with(&root.0, linux(&root.0, Pc::Gpu), asked, hooks);
        assert_eq!(server.health().state, State::Ready, "{asked}");
        assert!(server.close(Duration::from_secs(3)));
        assert_eq!(*heard.lock().unwrap(), told, "{asked}");
    }
}

#[test]
fn windows_runs_every_choice_on_its_one_vulkan_build() {
    let root = Folder::new();
    let ready = |device: &str| (State::Ready, Some(Build::Vulkan), device.to_owned(), None, None);
    assert_eq!(outcome(&root.0, windows(&root.0, Pc::Gpu), "cpu"), ready("cpu"));
    assert_eq!(outcome(&root.0, windows(&root.0, Pc::Gpu), "auto"), ready("Vulkan0"));
    // speech.cpp picks the CPU itself for "auto" when it shows no GPU.
    assert_eq!(outcome(&root.0, windows(&root.0, Pc::NoGpu), "auto"), ready("auto"));
}

/// Where an `auto` start computes, which the resource budget reads for a start not made yet
/// (#1971): the CPU when the Vulkan build does not start or lists no GPU. A start that asked for
/// another device tells nothing of it.
#[test]
fn an_auto_start_tells_whether_it_computes_on_the_cpu() {
    let root = Folder::new();
    let told = |launch, device| {
        let server = start(&root.0, launch, device);
        let placed = server.placed();
        assert!(server.close(Duration::from_secs(3)));
        (placed.on_cpu(), placed.auto_on_cpu)
    };
    assert_eq!(told(linux(&root.0, Pc::Gpu), "auto"), (false, Some(false)));
    assert_eq!(told(linux(&root.0, Pc::NoGpu), "auto"), (true, Some(true)));
    assert_eq!(told(linux(&root.0, Pc::NoLoader), "auto"), (true, Some(true)));
    assert_eq!(told(linux(&root.0, Pc::Gpu), "cpu"), (true, None));
    assert_eq!(told(linux(&root.0, Pc::Gpu), "Vulkan0"), (false, None));
    assert_eq!(told(windows(&root.0, Pc::Gpu), "cpu"), (true, None), "the CPU on the Vulkan build");
    // speech.cpp picks the device itself: the GPU wherever it lists one.
    assert_eq!(told(windows(&root.0, Pc::NoGpu), "auto"), (false, Some(false)));
}

/// The hub tells what a profile's server that runs loads and where, and whether the latest `auto`
/// start of the run went to the CPU, also after that server has stopped (#1971).
#[test]
fn the_hub_tells_where_its_servers_run_and_where_auto_went_last() {
    let root = Folder::new();
    let hub = SpeechServers::new(linux(&root.0, Pc::NoLoader), None);
    let model = root.0.join("tts.gguf");
    std::fs::write(&model, b"GGUF\0\0\0\0").unwrap();
    let start = |profile: Profile, device: &str| {
        let settings = json!({"profiles": {profile.name(): {"model": model.to_str().unwrap(), "device": device}}});
        // A server that has stopped tells its end after its state says so: a start in its slot
        // meanwhile is refused as stale or busy, and is made again on the generation read again.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match hub.start(profile, start_options(&settings, profile).unwrap(), hub.profile_state(profile).generation) {
                Ok(()) => break,
                Err(Code::SpeechServerStaleStart | Code::SpeechServerBusy) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                Err(code) => panic!("the start of {profile:?} was refused: {code:?}"),
            }
        }
        while !matches!(hub.profile_state(profile).health.state, State::Ready | State::Failed) {
            assert!(Instant::now() < deadline, "the server did not settle");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let stop = |profile: Profile| {
        assert!(hub.stop(profile, None, None));
        let deadline = Instant::now() + Duration::from_secs(10);
        while hub.profile_state(profile).health.state != State::Stopped {
            assert!(Instant::now() < deadline, "the server did not stop");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    assert_eq!((hub.placed(Profile::Japanese), hub.auto_on_cpu()), (None, false), "nothing started");

    start(Profile::Japanese, "auto");
    let placed = hub.placed(Profile::Japanese).expect("it runs");
    assert_eq!((placed.model.as_str(), placed.build, placed.device.as_str()), (model.to_str().unwrap(), Some(Build::Cpu), "cpu"));
    assert!(hub.auto_on_cpu());
    stop(Profile::Japanese);
    assert_eq!(hub.placed(Profile::Japanese), None, "a server that has stopped runs nowhere");
    assert!(hub.auto_on_cpu(), "the run that has ended still tells where `auto` goes");

    // A start that asked for the CPU tells nothing of `auto`, also when it takes the place of the
    // `auto` start's server.
    start(Profile::Japanese, "cpu");
    assert!(hub.auto_on_cpu(), "the start that took the `auto` start's place lost where it went");
    stop(Profile::Japanese);
    start(Profile::Multilingual, "cpu");
    assert!(hub.auto_on_cpu());
    stop(Profile::Multilingual);

    // The Vulkan loader is installed: the next `auto` start runs on the GPU, and tells so.
    std::fs::remove_file(root.0.join("speechcpp").join("no-loader")).unwrap();
    let gpu = json!({"devices": [{"name": "Vulkan0", "description": "Fake GPU", "kind": "gpu", "memory_total": 1u64 << 33}]});
    std::fs::write(root.0.join("speechcpp").join("devices.json"), gpu.to_string()).unwrap();
    start(Profile::Multilingual, "auto");
    assert_eq!(hub.placed(Profile::Multilingual).map(|placed| placed.on_cpu()), Some(false));
    assert!(!hub.auto_on_cpu(), "the latest `auto` start went to the GPU");
    assert!(hub.close(Duration::from_secs(3)));
}

#[test]
fn a_bundle_of_another_hash_is_passed_over_and_none_is_named() {
    let root = Folder::new();
    let mut launch = linux(&root.0, Pc::Gpu);
    // The CPU build's pin no longer matches: only the Vulkan build is left.
    launch.pins = launch.pins.iter().map(|(variant, hash)| {
        (variant.clone(), if variant.ends_with("-cpu") { "0".repeat(64) } else { hash.clone() })
    }).collect::<Vec<_>>().into();
    assert_eq!(launch.builds().cpu, None);
    assert_eq!(outcome(&root.0, launch.clone(), "cpu").1, Some(Build::Vulkan));
    launch.pins = Vec::new().into();
    assert_eq!(outcome(&root.0, launch, "cpu").4, Some(Code::SpeechBundleMissingOrInvalid));
}

#[test]
fn the_survey_names_each_build_and_lists_the_gpus_of_the_vulkan_build() {
    let root = Folder::new();
    let launch = linux(&root.0, Pc::Gpu);
    let builds = launch.builds();
    assert_eq!(checked_bundle(&root.0.join("speechcpp-cpu"), &launch.pins).unwrap().1, Build::Cpu);
    let listed = survey(&builds, &None);
    assert_eq!((listed.gpu_build, listed.cpu_build), ("ready", "separate"));
    assert_eq!(listed.gpus.iter().map(|gpu| gpu.name.as_str()).collect::<Vec<_>>(), ["Vulkan0"]);

    let root = Folder::new();
    let listed = survey(&linux(&root.0, Pc::NoLoader).builds(), &None);
    assert_eq!((listed.gpu_build, listed.cpu_build, listed.gpus.len()), ("unavailable", "separate", 0));

    let root = Folder::new();
    let listed = survey(&windows(&root.0, Pc::Gpu).builds(), &None);
    assert_eq!((listed.gpu_build, listed.cpu_build, listed.gpus.len()), ("ready", "shared", 1));

    let listed = survey(&Builds::default(), &None);
    assert_eq!((listed.gpu_build, listed.cpu_build), ("missing", "missing"));
}

/// The origin and reason of why `folder` fails its check against `pins`.
fn refused(folder: &Path, pins: &[(String, String)]) -> (&'static str, &'static str) {
    let cause = checked_bundle(folder, pins).unwrap_err();
    (cause.origin(), cause.reason())
}

#[test]
fn a_cause_names_the_app_s_bundle_folders_by_name() {
    assert_eq!(origin(Path::new("/app/build/speechcpp")), "speech_server.bundle.speechcpp");
    assert_eq!(origin(Path::new("/app/build/speechcpp-cpu")), "speech_server.bundle.speechcpp-cpu");
    // Another folder is named by no part of its path.
    assert_eq!(origin(Path::new("/home/someone/speechcpp-old")), "speech_server.bundle");
    assert_eq!(origin(Path::new("/")), "speech_server.bundle");
}

#[test]
fn a_folder_that_fails_its_check_says_why() {
    let root = Folder::new();
    let pins = vec![bundle(&root.0, "speechcpp", "linux-x64-vulkan", Pc::Gpu)];
    let folder = root.0.join("speechcpp");
    let (meta, binary) = (folder.join("bundle.json"), folder.join(EXECUTABLE));
    let good = json!({"schema": 1, "version": VERSION, "variant": "linux-x64-vulkan"});
    let at = "speech_server.bundle.speechcpp";
    // `good` with spaces after it, `length` bytes in all.
    let padded = |length: usize| format!("{good}{}", " ".repeat(length - good.to_string().len()));
    assert!(checked_bundle(&folder, &pins).is_ok());

    // The folder. ENOENT, and ERROR_FILE_NOT_FOUND on Windows, are both 2.
    let missing = checked_bundle(&root.0.join("speechcpp-cpu"), &pins).unwrap_err();
    assert_eq!((missing.origin(), missing.reason()), ("speech_server.bundle.speechcpp-cpu", "folder_missing"));
    assert_eq!(missing.detail(), Some(Detail::OsError(2)));

    // bundle.json: there, a file, at most 64 KiB, JSON of schema 1 with a version and a variant of a
    // build this app knows and has a pin for.
    std::fs::remove_file(&meta).unwrap();
    let missing = checked_bundle(&folder, &pins).unwrap_err();
    assert_eq!(
        (missing.origin(), missing.reason(), missing.detail()),
        (at, "bundle_json_missing", Some(Detail::OsError(2)))
    );
    std::fs::create_dir(&meta).unwrap();
    assert_eq!(refused(&folder, &pins), (at, "bundle_json_not_file"));
    std::fs::remove_dir(&meta).unwrap();
    for (written, reason) in [
        ("{".to_owned(), "bundle_json_invalid"),
        // Valid JSON, one byte over 64 KiB.
        (padded(65537), "bundle_json_invalid"),
        (json!([]).to_string(), "bundle_json_invalid"),
        (json!({"schema": 2, "version": VERSION, "variant": "linux-x64-vulkan"}).to_string(), "bundle_json_invalid"),
        (json!({"schema": true, "version": VERSION, "variant": "linux-x64-vulkan"}).to_string(), "bundle_json_invalid"),
        (json!({"schema": 1, "variant": "linux-x64-vulkan"}).to_string(), "bundle_json_invalid"),
        (json!({"schema": 1, "version": VERSION, "variant": 1}).to_string(), "bundle_json_invalid"),
        (json!({"schema": 1, "version": "0.11.2", "variant": "linux-x64-vulkan"}).to_string(), "version_mismatch"),
        (json!({"schema": 1, "version": VERSION, "variant": "linux-x64-metal"}).to_string(), "variant_unknown"),
        // A build this app knows, but no pin for it.
        (json!({"schema": 1, "version": VERSION, "variant": "linux-x64-cpu"}).to_string(), "variant_unknown"),
    ] {
        std::fs::write(&meta, &written).unwrap();
        assert_eq!(refused(&folder, &pins), (at, reason), "{written:.80}");
    }
    // 64 KiB is still a bundle.json.
    std::fs::write(&meta, padded(65536)).unwrap();
    assert!(checked_bundle(&folder, &pins).is_ok());
    std::fs::write(&meta, good.to_string()).unwrap();

    // The executable: there, a file that may run, of the pinned hash. On Unix it is a hard link of
    // the stand-in, so it is removed before anything is written in its place.
    std::fs::remove_file(&binary).unwrap();
    let missing = checked_bundle(&folder, &pins).unwrap_err();
    assert_eq!(
        (missing.origin(), missing.reason(), missing.detail()),
        (at, "executable_missing", Some(Detail::OsError(2)))
    );
    std::fs::create_dir(&binary).unwrap();
    assert_eq!(refused(&folder, &pins), (at, "executable_not_file"));
    std::fs::remove_dir(&binary).unwrap();
    std::fs::write(&binary, b"not the pinned executable").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |mode| std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o644);
        assert_eq!(refused(&folder, &pins), (at, "executable_not_runnable"));
        // May run, cannot be read: EACCES. Root reads it all the same, so the case is not made then.
        mode(0o311);
        if std::fs::File::open(&binary).is_err() {
            let unreadable = checked_bundle(&folder, &pins).unwrap_err();
            assert_eq!(
                (unreadable.origin(), unreadable.reason(), unreadable.detail()),
                (at, "executable_unreadable", Some(Detail::OsError(13)))
            );
        }
        mode(0o755);
    }
    assert_eq!(refused(&folder, &pins), (at, "hash_mismatch"));
    std::fs::remove_file(&binary).unwrap();
    place(&binary);
    assert!(checked_bundle(&folder, &pins).is_ok());
}

/// Links are refused wherever they are, even to the right files. Windows needs a right to make one,
/// so this runs on Unix.
#[cfg(unix)]
#[test]
fn a_link_in_or_as_a_bundle_folder_says_which_it_is() {
    use std::os::unix::fs::symlink;
    let root = Folder::new();
    let pins = vec![bundle(&root.0, "speechcpp", "linux-x64-vulkan", Pc::Gpu)];
    let folder = root.0.join("speechcpp");
    let at = "speech_server.bundle.speechcpp";

    let elsewhere = root.0.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    symlink(&folder, elsewhere.join("speechcpp")).unwrap();
    assert_eq!(refused(&elsewhere.join("speechcpp"), &pins), (at, "folder_is_link"));

    let binary = folder.join(EXECUTABLE);
    std::fs::rename(&binary, elsewhere.join(EXECUTABLE)).unwrap();
    symlink(elsewhere.join(EXECUTABLE), &binary).unwrap();
    assert_eq!(refused(&folder, &pins), (at, "executable_is_link"));

    // bundle.json is checked first.
    let meta = folder.join("bundle.json");
    std::fs::rename(&meta, elsewhere.join("bundle.json")).unwrap();
    symlink(elsewhere.join("bundle.json"), &meta).unwrap();
    assert_eq!(refused(&folder, &pins), (at, "bundle_json_is_link"));
}

#[test]
fn builds_say_why_each_folder_they_passed_over_failed() {
    let root = Folder::new();
    let launch = windows(&root.0, Pc::Gpu);
    let mut folders = vec![root.0.join("speechcpp"), root.0.join("speechcpp-cpu")];
    let (builds, refused) = Builds::check(&folders, &launch.pins);
    assert_eq!(builds, launch.builds());
    let named: Vec<_> = refused.iter().map(|cause| (cause.origin(), cause.reason())).collect();
    assert_eq!(named, [("speech_server.bundle.speechcpp-cpu", "folder_missing")]);

    // In the order of the folders, whatever passed.
    folders.reverse();
    let (builds, refused) = Builds::check(&folders, &[]);
    assert!(builds.is_empty());
    let named: Vec<_> = refused.iter().map(|cause| (cause.origin(), cause.reason())).collect();
    assert_eq!(
        named,
        [("speech_server.bundle.speechcpp-cpu", "folder_missing"), ("speech_server.bundle.speechcpp", "variant_unknown")]
    );
}
