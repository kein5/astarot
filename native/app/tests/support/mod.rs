//! What the tests of the settings' pages share: a core started in-process with stand-ins, in a
//! folder of its own, and the waits. Nothing a test sends leaves the process.

#![allow(dead_code)]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_audio_routing::graph::OutputOption;
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::manager::{DeviceBackend, Topology};
use astarot_audio_routing::platform::AudioPlatform;
use astarot_audio_routing::report::Reporter;
use astarot_audio_routing::snapshot::{DefaultMic, RawLists};
use astarot_audio_routing::tracker::{Flow, MeterFactory, MeterSource};
use astarot_audio_routing::router::Output;
use astarot_audio_routing::virtual_mic::{CableDevices, CablePair, LevelInput};
use astarot_core::Options;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::Services;
use astarot_core::controller::ocr::OcrPlatform;
use astarot_ocr_runtime::failure::{Clock, Log, MonotonicClock};
use astarot_ocr_runtime::pipeline::{CaptureFactory, CaptureStatus, Detector, ReaderFactory};
use astarot_ui::core_link::{CoreLink, Hooks};
use serde_json::{Value, json};

/// How long a wait may take on a busy machine before the test says what it saw.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// Whether the Resources screen says what the workflow uses. That comes from off the UI thread, and
/// its card goes in over the buttons of the screen: they lose a press and the keyboard as it does.
pub fn resources_are_in(ctx: &cpui::Context) -> bool {
    let words = astarot_i18n::tr!(astarot_i18n::keys::node_graph::resources::BREAKDOWN, name = "|").to_string();
    let (before, after) = words.split_once('|').expect("the name of the workflow in the words");
    ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.role() == cpui::accesskit::Role::Heading && n.label().is_some_and(|l| l.starts_with(before) && l.ends_with(after))
    })
}

// ------------------------------------------------------------------------- stand-ins

struct NoMeters;
impl MeterFactory for NoMeters {
    fn available(&self) -> bool {
        false
    }
    fn open(&self, _: Flow) -> Option<Box<dyn MeterSource>> {
        None
    }
}

struct NoWatch;

/// A PC with no audio device.
#[derive(Clone)]
pub struct NoAudio;

impl DeviceBackend for NoAudio {
    fn enumerate(&self) -> RawLists {
        RawLists {
            default_mic_device: DefaultMic::none(),
            default_speaker_device: Device::no_device(),
            mic_devices: Vec::new(),
            speaker_devices: Vec::new(),
        }
    }
    fn endpoint_ids(&self) -> std::collections::HashMap<String, Vec<String>> {
        std::collections::HashMap::new()
    }
    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn std::any::Any>> {
        Some(Box::new(NoWatch))
    }
    fn meters(&self) -> Arc<dyn MeterFactory> {
        Arc::new(NoMeters)
    }
}

impl AudioPlatform for NoAudio {
    fn default_playback(&self) -> Option<String> { Some("Speakers".into()) }
    fn local_playback(&self) -> Vec<String> { vec!["Speakers".into()] }

    fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
        Arc::new(self.clone())
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
        Ok(Vec::new())
    }
    fn cables(&self) -> Option<Arc<dyn CableDevices>> {
        None
    }
}

/// Listed devices only. None can be opened.
#[derive(Clone)]
pub enum TestAudio {
    TwoOfEach,
    /// [`TwoOfEach`] where the virtual microphone can be looked for, and no cable is installed.
    TwoOfEachWithoutCable,
    PipeWireSpeaker,
}
#[allow(unused_imports)]
pub use TestAudio::TwoOfEach;

/// The audio system the microphones of [`TwoOfEach`] are listed under.
pub const AUDIO_SYSTEM: &str = "Windows WASAPI";

impl TestAudio {
    fn device(index: i64, name: &str) -> Device {
        Device { index, name: name.to_owned(), host_api: Some("0".to_owned()), endpoint_id: Some(format!("endpoint-{name}")), ..Device::default() }
    }
}

impl DeviceBackend for TestAudio {
    fn enumerate(&self) -> RawLists {
        if matches!(self, Self::PipeWireSpeaker) {
            let speaker = Device {
                name: "Headset".into(), host_api: Some("PipeWire".into()), node_name: Some("usb".into()),
                endpoint_id: Some("7:12:usb".into()), object_serial: Some(12), is_loopback: Some(true),
                ..Device::default()
            };
            return RawLists { speaker_devices: vec![speaker.clone()], default_speaker_device: speaker, ..RawLists::none() };
        }
        let mics = vec![Self::device(0, "Mic A"), Self::device(1, "Mic B")];
        let speakers = vec![Self::device(2, "Speaker A"), Self::device(3, "Speaker B")];
        RawLists {
            default_mic_device: DefaultMic { host: astarot_audio_routing::snapshot::Host { index: 0, name: AUDIO_SYSTEM.to_owned() }, device: mics[0].clone() },
            default_speaker_device: speakers[0].clone(),
            mic_devices: vec![(AUDIO_SYSTEM.to_owned(), mics)],
            speaker_devices: speakers,
        }
    }
    fn endpoint_ids(&self) -> std::collections::HashMap<String, Vec<String>> {
        std::collections::HashMap::new()
    }
    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn std::any::Any>> {
        Some(Box::new(NoWatch))
    }
    fn meters(&self) -> Arc<dyn MeterFactory> {
        Arc::new(NoMeters)
    }
}

impl AudioPlatform for TestAudio {
    fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
        Arc::new(self.clone())
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
        Ok(Vec::new())
    }
    fn cables(&self) -> Option<Arc<dyn CableDevices>> {
        matches!(self, Self::TwoOfEachWithoutCable).then(|| Arc::new(NoCable) as Arc<dyn CableDevices>)
    }
}

struct NoCable;

impl CableDevices for NoCable {
    fn find_cables(&self) -> astarot_audio_routing::Result<Vec<CablePair>> {
        Ok(Vec::new())
    }
    fn open_output(&self, _: &str) -> astarot_audio_routing::Result<Box<dyn Output>> {
        unreachable!("no cable is listed to open")
    }
    fn open_input(&self, _: &str) -> astarot_audio_routing::Result<Box<dyn LevelInput>> {
        unreachable!("no cable is listed to open")
    }
}

/// Chat reading on a PC with neither ONNX Runtime nor VRChat. The real one looks through the
/// windows of this PC and loads the libraries of ONNX Runtime and OpenVR, however long that takes.
struct NoChatReading;

impl OcrPlatform for NoChatReading {
    fn engine_available(&self) -> bool {
        false
    }
    fn probe_capture(&self, _: &str, _: Arc<dyn Log>) -> CaptureStatus {
        CaptureStatus::WindowNotFound
    }
    fn available_sources(&self, _: Arc<dyn Log>) -> Vec<&'static str> {
        vec!["window"]
    }
    fn capture_factory(&self, _: Arc<dyn Log>) -> CaptureFactory {
        unreachable!("chat reading does not start without its engine")
    }
    fn readers(&self, _: &Path) -> Arc<dyn ReaderFactory> {
        unreachable!("chat reading does not start without its engine")
    }
    fn detector(&self, _: &Path, _: &Arc<dyn Log>) -> Option<Box<dyn Detector>> {
        None
    }
    fn clock(&self) -> Arc<dyn Clock> {
        Arc::new(MonotonicClock::default())
    }
}

pub fn services() -> Services {
    let mut services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(NoAudio),
        ..Services::default()
    };
    services.translation.transport = astarot_translation::http::loopback_only();
    services.transcription.transport = astarot_translation::http::loopback_only();
    services.translation.endpoints = astarot_translation::providers::Endpoints::all_at("http://provider.invalid");
    services.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at("http://provider.invalid");
    services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
    services.ocr.platform = Arc::new(NoChatReading);
    services.ops.telemetry_forced_off = Arc::new(|| true);
    // A busy computer passes the stand-in inputs' sound on later than the app accepts, which ends
    // the recognition under a test of something else.
    let limits = &mut services.transcription.realtime_limits.session;
    (limits.audio_age, limits.audio_queue) = (TIMEOUT, TIMEOUT);
    // SteamVR cannot start this app, whatever stands beside the test's executable: the tests
    // that expect no such setting do not depend on where they are built.
    services.vr.steamvr_install = None;
    services
}

/// A core started through a link, with its settings in a folder of its own.
pub struct Run {
    pub link: Arc<CoreLink>,
    dir: Option<tempfile::TempDir>,
}

impl Run {
    pub fn start() -> Self {
        Self::start_with(|_, _| {})
    }

    /// A core whose saved settings and services a test changed before it started: `change` is
    /// given the settings as `config.json` holds them, and the stand-in services.
    pub fn start_with(change: impl FnOnce(&mut Value, &mut Services)) -> Self {
        Self::start_on(CorePlatform::Windows, change)
    }

    pub fn start_with_hooks(change: impl FnOnce(&mut Value, &mut Services), hooks: Hooks) -> Self {
        Self::start_on_with_hooks(CorePlatform::Windows, change, hooks)
    }

    pub fn start_on(platform: CorePlatform, change: impl FnOnce(&mut Value, &mut Services)) -> Self {
        Self::start_on_with_hooks(platform, change, Hooks::default())
    }

    fn start_on_with_hooks(platform: CorePlatform, change: impl FnOnce(&mut Value, &mut Services), hooks: Hooks) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        // Nothing a test sends leaves the process: no message goes to a VRChat that may run here.
        let mut settings = json!({
            "OSC_QUERY": false,
            "SELECTED_TRANSCRIPTION_ENGINE": null,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
        });
        let mut services = services();
        change(&mut settings, &mut services);
        std::fs::write(dir.path().join("config.json"), settings.to_string()).expect("write config.json");
        Self::open_with_hooks(dir, services, platform, hooks)
    }

    fn open(dir: tempfile::TempDir, services: Services, platform: CorePlatform) -> Self {
        Self::open_with_hooks(dir, services, platform, Hooks::default())
    }

    fn open_with_hooks(dir: tempfile::TempDir, services: Services, platform: CorePlatform, hooks: Hooks) -> Self {
        let mut options = Options::new(Environment {
            version: "0.8.0-cpui-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.services = services;
        let link = CoreLink::start(options, hooks);
        Self { link, dir: Some(dir) }
    }

    pub fn restart(mut self) -> Self {
        assert!(self.link.shutdown(TIMEOUT));
        let dir = self.dir.take().unwrap();
        let platform = self.link.backend().core().config().environment().platform;
        drop(self);
        let reopened = Self::open(dir, services(), platform);
        reopened.ready();
        reopened
    }

    pub fn ready(&self) {
        assert!(self.link.backend().wait_ready(Duration::from_secs(60)), "the core did not finish its start-up");
        eventually("the link hears that the core is ready", || self.link.is_ready());
        assert!(self.link.backend().dispatcher().wait_idle(TIMEOUT));
    }

    /// The endpoints received by the core, including requests that were refused.
    pub fn received(&self) -> Vec<String> {
        assert!(self.link.backend().dispatcher().wait_idle(TIMEOUT));
        assert!(self.link.backend().core().log().flush(TIMEOUT));
        let log = std::fs::read_to_string(self.dir.as_ref().unwrap().path().join("logs/process.log")).unwrap();
        log.lines()
            .filter_map(|line| serde_json::from_str::<Value>(&line[line.find('{')?..]).ok())
            .filter(|record| record["data"].get("receive_data").is_some())
            .map(|record| record["log"].as_str().expect("a received endpoint").to_owned())
            .collect()
    }

    /// The answer to a read of `name`, waited for.
    pub fn read(&self, name: &str) -> Value {
        use astarot_core::config::keys;
        use astarot_core::dispatch::{CoreCommand, TalkAiKeySlot};
        let command = match name {
            "first_run_setup_auto_open" => CoreCommand::GetFirstRunSetupAutoOpen,
            "first_run_setup" => CoreCommand::GetFirstRunSetup,
            "voice_status" => CoreCommand::GetVoiceStatus,
            "voice_route" => CoreCommand::GetVoiceRoute,
            "direct_voice_state" => CoreCommand::GetDirectVoiceState,
            "selected_tab_no" => CoreCommand::GetSelectedTabNo,
            "selected_your_languages" => CoreCommand::GetSelectedYourLanguages,
            "selected_target_languages" => CoreCommand::GetSelectedTargetLanguages,
            "selected_translation_engines" => CoreCommand::GetSelectedTranslationEngines,
            "gpu_check_state" => CoreCommand::GetGpuCheckState,
            "model_download_state" => CoreCommand::GetModelDownloadState,
            "model_download_catalog" => CoreCommand::GetModelDownloadCatalog,
            "vc_runtime_catalog" => CoreCommand::GetVcRuntimeCatalog,
            "realtime_asr_state" => CoreCommand::GetRealtimeAsrState,
            "talk_ai_auth_key" => CoreCommand::GetTalkAiAuthKey(TalkAiKeySlot::OpenAi),
            "talk_ai_gemini_auth_key" => CoreCommand::GetTalkAiAuthKey(TalkAiKeySlot::Gemini),
            "talk_ai_local_url" => return self.link.backend().core().config().read_json(keys::TALK_AI_LOCAL_URL),
            "talk_ai_voice" => return self.link.backend().core().config().read_json(keys::TALK_AI_VOICE),
            "talk_ai_instructions" => return self.link.backend().core().config().read_json(keys::TALK_AI_INSTRUCTIONS),
            "realtime_asr_settings" => return self.link.backend().core().config().read_json(keys::REALTIME_ASR_SETTINGS),
            other => panic!("unmapped test read: {other}"),
        };
        let id = self.link.request_command(command);
        let mut reply = None;
        eventually("the read is answered", || {
            reply = self.link.take_reply(id);
            reply.is_some()
        });
        reply.expect("answered").outcome.expect("a read is not refused")
    }
}

impl Drop for Run {
    /// A test that failed before its own stop still stops its core: the core's workers wait
    /// until they are told to, and would go on beside the tests that run after it. A core that
    /// was stopped already is left alone, and nothing here fails a test.
    fn drop(&mut self) {
        if self.link.exit_code().is_none() {
            let _ = self.link.shutdown(Duration::from_secs(5));
        }
    }
}

/// Applies a copy of the built-in workflow in which the user's own voice leads to the captions too.
/// Sending to the chatbox is confirmed in it.
pub fn caption_own_voice(core: &astarot_core::controller::Core) {
    let mut own = core.default_project().duplicate("Own captions".into());
    own.graph.nodes.iter_mut().find(|node| node.id == "out.chatbox").unwrap().confirm_consent();
    own.graph.set_node_enabled("out.chatbox", true).unwrap();
    lead_own_voice_to_captions(&mut own.graph);
    own.sync_runtime_from_graph();
    let own = core.save_project(own).unwrap();
    assert!(core.select_project(own, core.delivery_epoch()));
}

/// Adds a caption card to `graph`, with what the microphone hears and its translation led to it.
pub fn lead_own_voice_to_captions(graph: &mut astarot_core::controller::messages::plan::free_graph::FreeGraph) {
    let captions = graph.add_node("core.caption", [0, 0]).unwrap();
    graph.connect_ports("asr.mic", "text", &captions, "text").unwrap();
    graph.connect_ports("tx.send", "text", &captions, "translated").unwrap();
}

pub fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "{what} did not happen within {TIMEOUT:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ------------------------------------------------------------------------- a screen drawn off screen

/// A screen drawn off screen, pressed and typed into as a user would.
pub struct Stage<A: cpui::App> {
    pub ctx: cpui::Context,
    pub target: cpui::Offscreen,
    pub app: A,
    /// What the last press put on the clipboard.
    pub clipboard: Option<String>,
    /// Whether a frame ended the app.
    pub quit: bool,
    start: Instant,
    ms: u64,
}

impl<A: cpui::App> Stage<A> {
    pub fn new(app: A, theme: cpui::Theme, width: f32, height: f32) -> Self {
        let mut ctx = cpui::Context::new(theme);
        ctx.set_window_focused(true);
        let target = cpui::Offscreen::new(width, height, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, clipboard: None, quit: false, start: Instant::now(), ms: 0 };
        stage.frames(3);
        stage
    }

    /// Draws `count` frames, 16 ms apart.
    pub fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let output = self.ctx.frame(&mut self.target, &mut self.app);
            if output.clipboard.is_some() {
                self.clipboard = output.clipboard;
            }
            self.quit |= output.quit;
        }
    }

    /// Draws frames until `condition` holds, as a screen woken by the core's answers does.
    pub fn frames_until(&mut self, what: &str, mut condition: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.frames(1);
            if condition(self) {
                return;
            }
            assert!(Instant::now() < deadline, "{what} did not happen within {TIMEOUT:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn key(&mut self, key: cpui::Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    pub fn type_text(&mut self, text: &str) {
        self.ctx.input.text.push_str(text);
        self.frames(3);
    }

    /// Presses and releases in the middle of a widget, then takes the pointer away.
    pub fn click(&mut self, role: cpui::accesskit::Role, label: &str) {
        self.press_at(self.node(role, label).bounds().expect("bounds"));
    }

    /// As [`Self::click`], where the accessibility tree does not name the widget any more: a dialog
    /// leaves only its own there.
    pub fn press_at(&mut self, b: cpui::accesskit::Rect) {
        self.ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    pub fn find(&self, role: cpui::accesskit::Role, label: &str) -> Option<cpui::accesskit::Node> {
        self.ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n)
    }

    pub fn node(&self, role: cpui::accesskit::Role, label: &str) -> cpui::accesskit::Node {
        self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.labels(role)))
    }

    /// The names of the widgets of a role, in the order they are declared.
    pub fn labels(&self, role: cpui::accesskit::Role) -> Vec<String> {
        self.ctx.accessibility().nodes.into_iter().filter(|(_, n)| n.role() == role).map(|(_, n)| n.label().unwrap_or_default().to_owned()).collect()
    }

    pub fn says(&self, words: &str) -> bool {
        self.ctx.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    /// The role and the name of the widget that has the keyboard.
    pub fn focused(&self) -> Option<(cpui::accesskit::Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != cpui::accesskit::Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    /// Presses Tab until the widget has the keyboard.
    pub fn tab_to(&mut self, role: cpui::accesskit::Role, label: &str) {
        for _ in 0..80 {
            if self.focused().is_some_and(|(r, l)| r == role && l == label) {
                return;
            }
            self.key(cpui::Key::Tab);
        }
        panic!("Tab never reached {role:?} {label}: {:?}", self.focused());
    }
}