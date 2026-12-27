//! Device-local enrollment. Only the opt-in bit goes through settings.
//! A separate Focus process checks the same VAD interval as the speaker network.
//! Neither process changes the shared listening server.
use super::*;
use astarot_transcription::realtime::session::{RATE, Verification};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};
use uuid::Uuid;

mod record;
use astarot_transcription::terms::Dictionary;
pub use record::VoiceEnrollment;

const THRESHOLD: f32 = 0.72;

/// A speaker match cannot override the user's volume threshold.
pub(super) fn requires_review(below_threshold: bool, verified: impl FnOnce() -> bool) -> bool {
    below_threshold || !verified()
}

struct Print {
    seconds: f32,
    values: [f32; 192],
}

impl Print {
    // speech.cpp 0.20.3 single-recording FastConformer GGUF v3, F32 tensor at 384.
    fn parse(b: &[u8]) -> Option<Self> {
        if b.len() != 1152
            || &b[..8] != b"GGUF\x03\0\0\0"
            || b[8..16] != 1u64.to_le_bytes()
            || b[16..24] != 5u64.to_le_bytes()
            || &b[64..83] != b"fastconformer-voice"
            || &b[207..271] != b"07edcabde40dfd73590de1ea1d0dd4fc0daa93f1433ad13baa1de4f18c037b97"
            || &b[345..355] != b"voiceprint"
            || b[355..359] != 1u32.to_le_bytes()
            || b[359..367] != 192u64.to_le_bytes()
            || b[367..379] != [0; 12]
        {
            return None;
        }
        let seconds = f32::from_le_bytes(b[333..337].try_into().ok()?);
        let mut values = [0.; 192];
        for (v, bytes) in values.iter_mut().zip(b[384..].chunks_exact(4)) {
            *v = f32::from_le_bytes(bytes.try_into().ok()?);
        }
        ((values.iter().map(|v| v * v).sum::<f32>().sqrt() - 1.).abs() < 0.0001 && (0.5..=60.).contains(&seconds))
            .then_some(Self { seconds, values })
    }

    fn read(path: &Path) -> Option<Self> {
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() != 1152 {
            return None;
        }
        Self::parse(&fs::read(path).ok()?)
    }

    fn accepts(&self, sample: &Self) -> bool {
        self.seconds >= 5.
            && sample.seconds >= 2.
            && self.values.iter().zip(sample.values).map(|(a, b)| a * b).sum::<f32>() >= THRESHOLD
    }
}

struct Work(PathBuf);
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[derive(Clone)]
struct Tools {
    binary: PathBuf,
    model: PathBuf,
    folder: PathBuf,
}

// Do not leave a hung worker behind. No child diagnostics or recognized text in logs.
#[cfg(target_os = "linux")]
fn run(command: &mut Command, until: Instant, cancelled: &std::sync::atomic::AtomicBool) -> Option<Vec<u8>> {
    run_with_input(command, until, cancelled, |_| true)
}

fn run_with_input(
    command: &mut Command,
    until: Instant,
    cancelled: &std::sync::atomic::AtomicBool,
    supply: impl FnOnce(u32) -> bool,
) -> Option<Vec<u8>> {
    if cancelled.load(Ordering::Acquire) || Instant::now() >= until {
        return None;
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x08000000);
    astarot_app_identity::appimage::restore_host_environment(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if !supply(child.id()) {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Some(child.wait_with_output().ok()?.stdout),
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < until && !cancelled.load(Ordering::Acquire) => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn anonymous() -> Option<(fs::File, PathBuf)> {
    use std::os::fd::FromRawFd;
    // SAFETY: the name is NUL-terminated. The kernel returns a new descriptor.
    let fd = unsafe { libc::memfd_create(c"speech".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    // SAFETY: ownership of the successful descriptor passes to this file exactly once.
    let file = unsafe { fs::File::from_raw_fd(fd) };
    Some((file, PathBuf::from(format!("/proc/{}/fd/{fd}", std::process::id()))))
}

impl Tools {
    #[cfg(not(any(windows, target_os = "linux")))]
    fn extract(&self, _: &[i16], _: Instant, _: &std::sync::atomic::AtomicBool) -> Option<(Work, Print)> {
        None
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn extract(&self, audio: &[i16], until: Instant, cancel: &std::sync::atomic::AtomicBool) -> Option<(Work, Print)> {
        let work = Work(self.folder.join(format!("{}.work.gguf", Uuid::new_v4())));
        let bytes = astarot_transcription::pcm::wav(audio, RATE, 1);
        let mut voice = Command::new(&self.binary);
        voice.arg("voice").arg(&self.model);
        #[cfg(target_os = "linux")]
        {
            use std::io::Write;
            let (mut file, path) = anonymous()?;
            file.write_all(&bytes).ok()?;
            run(voice.arg(path).arg(&work.0).args(["--threads", "4"]), until, cancel)?;
        }
        #[cfg(windows)]
        {
            let pipe = windows::Wave::new(&bytes)?;
            voice.arg(&pipe.path).arg(&work.0).args(["--threads", "4"]);
            run_with_input(&mut voice, until, cancel, |pid| pipe.send(pid, until, cancel))?;
        }
        let print = Print::read(&work.0)?;
        Some((work, print))
    }

    #[cfg(target_os = "linux")]
    fn verify(&self, owner: &Path, audio: Vec<i16>, until: Instant, cancel: &std::sync::atomic::AtomicBool) -> Option<String> {
        use std::io::Write;
        let (mut file, path) = anonymous()?;
        file.write_all(&astarot_transcription::pcm::wav(&audio, RATE, 1)).ok()?;
        let (_embedding, output) = anonymous()?;
        run(
            Command::new(&self.binary)
                .arg("voice")
                .arg(&self.model)
                .arg(&path)
                .arg(&output)
                .args(["--threads", "4"]),
            until,
            cancel,
        )?;
        let sample = Print::parse(&fs::read(output).ok()?)?;
        if !Print::read(owner)?.accepts(&sample) {
            return None;
        }
        let mut name = std::ffi::OsString::from("owner=");
        name.push(owner);
        let output = run(
            Command::new(&self.binary)
                .arg("asr")
                .arg(&self.model)
                .args(["--device", "cpu", "--threads", "4", "--add-voice"])
                .arg(name)
                .args(["--voice", "owner"])
                .arg(path),
            until,
            cancel,
        )?;
        String::from_utf8(output).ok()
    }

    // Never substitute a temporary recording on a platform without an anonymous WAV.
    #[cfg(windows)]
    fn verify(&self, owner: &Path, audio: Vec<i16>, until: Instant, cancel: &std::sync::atomic::AtomicBool) -> Option<String> {
        let bytes = astarot_transcription::pcm::wav(&audio, RATE, 1);
        let work = Work(self.folder.join(format!("{}.work.gguf", Uuid::new_v4())));
        let mut voice = Command::new(&self.binary);
        voice.arg("voice").arg(&self.model);
        let pipe = windows::Wave::new(&bytes)?;
        voice.arg(&pipe.path).arg(&work.0).args(["--threads", "4"]);
        run_with_input(&mut voice, until, cancel, |pid| pipe.send(pid, until, cancel))?;
        if !Print::read(owner)?.accepts(&Print::read(&work.0)?) {
            return None;
        }
        let mut name = std::ffi::OsString::from("owner=");
        name.push(owner);
        let pipe = windows::Wave::new(&bytes)?;
        let mut focus = Command::new(&self.binary);
        focus
            .arg("asr")
            .arg(&self.model)
            .args(["--device", "cpu", "--threads", "4", "--add-voice"])
            .arg(name)
            .args(["--voice", "owner"])
            .arg(&pipe.path);
        String::from_utf8(run_with_input(&mut focus, until, cancel, |pid| {
            pipe.send(pid, until, cancel)
        })?)
        .ok()
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn verify(&self, _: &Path, _: Vec<i16>, _: Instant, _: &std::sync::atomic::AtomicBool) -> Option<String> {
        None
    }
}

#[cfg(windows)]
mod windows;

type ReplyChannel = mpsc::Receiver<Option<String>>;
struct Job {
    namespace: String,
    item: String,
    single: bool,
    result: Option<ReplyChannel>,
    worker: thread::JoinHandle<()>,
}
#[derive(Default)]
pub(super) struct Private {
    jobs: Mutex<Vec<Job>>,
    cancel: std::sync::atomic::AtomicBool,
}

impl Private {
    pub(super) fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
        for job in self.jobs.lock().unwrap().drain(..) {
            let _ = job.worker.join();
        }
    }
}

struct Matcher {
    terms: Dictionary,
    tools: Tools,
    owner: PathBuf,
    state: Arc<Private>,
}

impl Verification for Matcher {
    fn start(&self, namespace: &str, item: &str, audio: Vec<i16>) {
        let mut jobs = self.state.jobs.lock().unwrap();
        if self.state.cancel.load(Ordering::Acquire) || audio.len() < 2 * RATE as usize {
            return;
        }
        if jobs.len() >= 4 {
            let Some(i) = jobs.iter().position(|j| j.worker.is_finished()) else {
                return;
            };
            jobs.remove(i);
        }
        let (tx, result) = mpsc::channel();
        let (tools, owner, state) = (self.tools.clone(), self.owner.clone(), self.state.clone());
        if let Ok(worker) = thread::Builder::new().spawn(move || {
            let _ = tx.send(tools.verify(&owner, audio, Instant::now() + Duration::from_secs(2), &state.cancel));
        }) {
            jobs.push(Job {
                namespace: namespace.into(),
                item: item.into(),
                single: false,
                result: Some(result),
                worker,
            });
        }
    }

    fn single_speaker(&self, namespace: &str, item: &str) {
        if let Some(job) = self
            .state
            .jobs
            .lock()
            .unwrap()
            .iter_mut()
            .find(|j| j.namespace == namespace && j.item == item)
        {
            job.single = true;
        }
    }

    fn matches(&self, namespace: &str, item: &str, text: &str) -> bool {
        let result = self
            .state
            .jobs
            .lock()
            .unwrap()
            .iter_mut()
            .find(|j| j.single && j.namespace == namespace && j.item == item)
            .and_then(|job| job.result.take());
        let Some(result) = result else { return false };
        matches!(result.recv_timeout(Duration::from_millis(900)), Ok(Some(focus))
            if !self.state.cancel.load(Ordering::Acquire) && !text.is_empty() && self.terms.corrected(focus.trim()) == text)
    }
}

fn files(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).ok()? {
        let p = entry.ok()?.path();
        if let Some(name) = p.file_name()?.to_str()
            && let Some(stem) = name.strip_suffix(".work.gguf").or_else(|| name.strip_suffix(".gguf"))
            && Uuid::try_parse(stem).is_ok()
        {
            paths.push(p);
        }
    }
    Some(paths)
}

const DELETING: &str = ".deleting";

fn deleting(dir: &Path) -> bool {
    !matches!(dir.join(DELETING).symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn mark_deleting(dir: &Path) -> bool {
    let marker = dir.join(DELETING);
    match fs::File::create_new(&marker) {
        Ok(file) => file.sync_all().is_ok(),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => marker.symlink_metadata().is_ok_and(|m| m.is_file()),
        Err(_) => false,
    }
}

// Remove the marker last. A failed or interrupted deletion must never reactivate a print.
fn finish_deletion(dir: &Path) -> bool {
    files(dir).is_some_and(|paths| paths.iter().all(|p| fs::remove_file(p).is_ok()))
        && fs::remove_file(dir.join(DELETING)).is_ok()
}

fn registered(dir: &Path) -> Option<PathBuf> {
    if deleting(dir) {
        return None;
    }
    let mut paths = files(dir)?;
    paths.retain(|p| p.file_stem().is_some_and(|s| Uuid::try_parse(&s.to_string_lossy()).is_ok()));
    if paths.len() != 1 {
        return None;
    }
    let path = paths.pop()?;
    (Print::read(&path)?.seconds >= 5.).then_some(path)
}

fn folder(env: &crate::config::Environment) -> Option<PathBuf> {
    #[cfg(windows)]
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("ASTAROT-Private");
    #[cfg(not(windows))]
    let root = env.data_dir.join("private");
    let dir = root.join("asr-voices");
    if !dir.is_absolute() || dir.is_symlink() || root.is_symlink() {
        return None;
    }
    #[cfg(windows)]
    if dir.starts_with(&env.app_dir) {
        return None;
    }
    Some(dir)
}

pub(super) fn cleanup(env: &crate::config::Environment) {
    let Some(dir) = folder(env) else { return };
    if dir.join(DELETING).symlink_metadata().is_ok_and(|m| m.is_file()) {
        finish_deletion(&dir);
        return;
    }
    if let Some(paths) = files(&dir) {
        for path in paths {
            if path.file_name().is_some_and(|s| s.to_string_lossy().ends_with(".work.gguf")) {
                let _ = fs::remove_file(path);
            }
        }
    }
}

impl Core {
    pub(crate) fn own_voice_on(&self) -> bool {
        self.config().read(keys::EXPERIMENTAL_FEATURES).is_on("own_voice")
    }

    fn voice_folder(&self) -> Option<PathBuf> {
        folder(self.config().environment())
    }

    fn voice_tools(&self, model: &str) -> Option<Tools> {
        let model = super::super::speech::expand_model_path(model).canonicalize().ok()?;
        if !model.is_file() || !model.file_name()?.to_str()?.starts_with("Haas-629M-ja-v1.5-") {
            return None;
        }
        let builds = self.speech_servers().check_builds().0;
        Some(Tools {
            binary: builds.cpu.or(builds.vulkan)?,
            model,
            folder: self.voice_folder()?,
        })
    }

    pub fn has_own_voice_data(&self) -> bool {
        self.voice_folder()
            .is_some_and(|dir| deleting(&dir) || files(&dir).is_some_and(|paths| !paths.is_empty()))
    }

    pub(crate) fn stop_for_own_voice_change(self: &Arc<Self>) {
        self.set_disable_transcription(
            Source::Mic,
            crate::protocol::input::TranscriptionOff { settings_pause: false },
        );
        let old = self.realtime().private.lock().unwrap().replace(Arc::default());
        if let Some(old) = old {
            old.stop();
        }
    }

    pub fn own_voice_registered(&self) -> bool {
        self.voice_folder().and_then(|dir| registered(&dir)).is_some()
    }

    fn save_enrollment(&self, tools: Tools, audio: &[i16], enrollment: &VoiceEnrollment, current: &dyn Fn() -> bool) -> bool {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        if builder.recursive(true).create(&tools.folder).is_err() || registered(&tools.folder).is_some() {
            return false;
        }
        #[cfg(windows)]
        if crate::controller::live::transport::protect_directory(&tools.folder).is_err() {
            return false;
        }
        #[cfg(unix)]
        if fs::set_permissions(&tools.folder, std::os::unix::fs::PermissionsExt::from_mode(0o700)).is_err() {
            return false;
        }
        let Some((work, print)) = tools.extract(audio, Instant::now() + Duration::from_secs(30), &enrollment.cancelled) else {
            return false;
        };
        let saved = print.seconds >= 5.
            && enrollment
                .commit(|| current() && fs::rename(&work.0, tools.folder.join(format!("{}.gguf", Uuid::new_v4()))).is_ok());
        if saved {
            *self.realtime().private.lock().unwrap() = Some(Arc::default());
        }
        saved
    }

    pub fn delete_own_voice(self: &Arc<Self>) -> bool {
        self.transcription().revoke(Source::Mic);
        let _guard = self.realtime().voice_edit.lock().unwrap();
        let Some(dir) = self.voice_folder() else { return false };
        let _pause = self.microphone.pause_recognition();
        let marked = mark_deleting(&dir);
        let old = {
            let mut state = self.realtime().state();
            let old = self.realtime().private.lock().unwrap().take();
            self.invalidate_locked(&mut state, Source::Mic);
            old
        };
        self.set_disable_transcription(
            Source::Mic,
            crate::protocol::input::TranscriptionOff { settings_pause: false },
        );
        if let Some(old) = old {
            old.stop();
        }
        if !self.drain_realtime(Source::Mic) {
            return false;
        }
        marked && finish_deletion(&dir)
    }

    pub(super) fn verifier(&self, choice: &AsrSelection, vocabulary: &[String]) -> Option<Arc<dyn Verification>> {
        if !cfg!(any(windows, target_os = "linux")) {
            return None;
        }
        let slot = self.realtime().private.lock().unwrap();
        let tools = self.voice_tools(&choice.model)?;
        let owner = registered(&tools.folder)?;
        let state = slot.as_ref()?.clone();
        Some(Arc::new(Matcher {
            tools,
            owner,
            state,
            terms: Dictionary::new(vocabulary),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(seconds: f32, score: f32) -> Print {
        let mut values = [0.; 192];
        values[0] = score;
        values[1] = (1. - score * score).sqrt();
        Print { seconds, values }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires local speech.cpp and Haas-ja v1.5 files"]
    fn synthetic_pcm_through_voice_and_focus_without_a_microphone() {
        let dir = tempfile::tempdir().unwrap();
        let tools = Tools {
            binary: std::env::var_os("SPEECH_BINARY").unwrap().into(),
            model: std::env::var_os("HAAS_MODEL").unwrap().into(),
            folder: dir.path().into(),
        };
        let audio: Vec<_> = (0..10 * RATE).map(|i| (2000. * (i as f64 / 30.).sin()) as i16).collect();
        let cancel = Default::default();
        let (work, print) = tools
            .extract(&audio, Instant::now() + Duration::from_secs(30), &cancel)
            .unwrap();
        assert_eq!(print.seconds, 10.);
        // Check the expired path separately. The CLI format test must not depend on CPU load.
        assert!(tools.verify(&work.0, audio.clone(), Instant::now(), &cancel).is_none());
        assert!(
            tools
                .verify(&work.0, audio, Instant::now() + Duration::from_secs(30), &cancel)
                .is_some()
        );
        drop(work);
        assert!(files(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn quiet_speech_requires_review_even_with_a_match() {
        assert!(requires_review(true, || true));
        assert!(requires_review(false, || false));
        assert!(!requires_review(false, || true));
    }

    #[test]
    fn threshold_and_duration_are_independent() {
        let owner = sample(10., 1.);
        assert!(owner.accepts(&sample(2., 0.72)));
        assert!(!owner.accepts(&sample(2., 0.719)));
        assert!(!owner.accepts(&sample(1., 1.)));
        assert!(!sample(4., 1.).accepts(&sample(3., 1.)));
        assert!(Print::parse(&[0; 1152]).is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn startup_retries_interrupted_deletion_before_allowing_a_new_registration() {
        use crate::controller::{Services, test_support::core};
        let tmp = tempfile::tempdir().unwrap();
        let core = core(tmp.path(), Services::default());
        let dir = core.voice_folder().unwrap();
        fs::create_dir_all(&dir).unwrap();
        let voice = dir.join(format!("{}.gguf", Uuid::new_v4()));
        fs::create_dir(&voice).unwrap();
        assert!(mark_deleting(&dir));
        cleanup(core.config().environment());
        assert!(deleting(&dir) && core.has_own_voice_data());
        fs::remove_dir(&voice).unwrap();
        fs::write(&voice, []).unwrap();
        cleanup(core.config().environment());
        assert!(!voice.exists() && !core.has_own_voice_data());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn crash_cleanup_keeps_registration_and_deletion_revokes_waiters_without_disabling_review() {
        use crate::controller::{Services, test_support::core};
        let tmp = tempfile::tempdir().unwrap();
        let core = core(tmp.path(), Services::default());
        assert!(!core.own_voice_on());
        core.config().set("EXPERIMENTAL_FEATURES", json!({"own_voice":true})).unwrap();
        let dir = core.voice_folder().unwrap();
        fs::create_dir_all(&dir).unwrap();
        let work = dir.join(format!("{}.work.gguf", Uuid::new_v4()));
        let voice = dir.join(format!("{}.gguf", Uuid::new_v4()));
        let unrelated = dir.join("unrelated.gguf");
        for p in [&voice, &work, &unrelated] {
            fs::write(p, []).unwrap();
        }
        cleanup(core.config().environment());
        assert!(voice.exists() && !work.exists() && unrelated.exists());
        assert!(!core.own_voice_registered());
        let state = core.realtime().private.lock().unwrap().clone().unwrap();
        let worker_state = state.clone();
        let path = work.clone();
        let worker = thread::spawn(move || {
            while !worker_state.cancel.load(Ordering::Acquire) {
                thread::yield_now();
            }
            fs::write(path, []).unwrap();
        });
        state.jobs.lock().unwrap().push(Job {
            namespace: "n".into(),
            item: "i".into(),
            single: false,
            result: None,
            worker,
        });
        assert!(core.delete_own_voice());
        assert!(state.jobs.lock().unwrap().is_empty());
        assert!(!voice.exists() && !work.exists() && unrelated.exists());
        assert!(core.own_voice_on());
        assert!(core.realtime().private.lock().unwrap().is_none());
    }

    #[test]
    fn a_match_is_single_use_and_scoped_to_one_utterance() {
        let state = Arc::new(Private::default());
        let matcher = Matcher {
            terms: Dictionary::new(&["猫=ねこ".into()]),
            state: state.clone(),
            owner: PathBuf::new(),
            tools: Tools {
                folder: PathBuf::new(),
                binary: PathBuf::new(),
                model: PathBuf::new(),
            },
        };
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || tx.send(Some("ねこが鳴く".into())).unwrap());
        state.jobs.lock().unwrap().push(Job {
            namespace: "one".into(),
            item: "a".into(),
            single: false,
            result: Some(rx),
            worker,
        });
        assert!(!matcher.matches("one", "a", "猫が鳴く"));
        matcher.single_speaker("one", "a");
        assert!(!matcher.matches("two", "a", "猫が鳴く"));
        assert!(!matcher.matches("one", "b", "猫が鳴く"));
        assert!(matcher.matches("one", "a", "猫が鳴く"));
        assert!(!matcher.matches("one", "a", "猫が鳴く"));
        state.stop();
    }
}
