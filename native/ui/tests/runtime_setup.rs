//! The list of runtimes offered for setup and the review that asks for consent, drawn off
//! screen from a made-up catalog: what the review shows, that nothing can start before the
//! consent is ticked, and that the box is cleared when it opens again.
//!
//! The requests reaching a running core are covered in `native/app/tests/model_downloads.rs`.

use std::time::{Duration, Instant};

use astarot_i18n::keys::model_downloads as model_text;
use astarot_i18n::keys::vc_runtime as text;
use astarot_platform::RecordingUrlOpener;
use astarot_ui::runtime_setup::RuntimeSetup;
use cpui::accesskit::{Node, NodeId, Role, Toggled};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;
use serde_json::{Value, json};

struct Host {
    downloads: RuntimeSetup,
    theme: SegalTheme,
    urls: RecordingUrlOpener,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        ui.scroll().fill().p(12.0).bg(theme.palette.canvas).children(|ui| {
            self.downloads.show(ui, &theme, None, &self.urls, Instant::now(), &mut |_| {});
        });
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
}

fn catalog() -> Value {
    json!({ "runtimes": [
        {
            "id": "onnxruntime-directml", "name": "ONNX Runtime (DirectML)", "version": "v1", "license": "MIT",
            "licenses": ["https://example.test/onnx-license"], "notice": "onnx_directml",
            "download_bytes": 30 * 1024 * 1024, "disk_bytes": 80 * 1024 * 1024, "destination": "vc_runtimes/onnxruntime-directml",
        },
        {
            "id": "voicevox", "name": "VOICEVOX", "version": "v7", "license": "MIT", "licenses": [], "notice": "voicevox",
            "download_bytes": 30 * 1024 * 1024, "disk_bytes": 120 * 1024 * 1024, "destination": "vc_runtimes/voicevox",
        },
    ] })
}

impl Stage {
    fn new(state: Value) -> Self {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut downloads = RuntimeSetup::new();
        downloads.set_for_test(&catalog(), &state);
        let app = Host { downloads, theme, urls: RecordingUrlOpener::default() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(640.0, 900.0, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0 };
        stage.frames(3);
        stage
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let _ = self.ctx.frame(&mut self.target, &mut self.app);
        }
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn named(&self, role: Role, label: &str) -> Vec<Node> {
        self.nodes().into_iter().filter(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n).collect()
    }

    fn node(&self, role: Role, label: &str) -> Node {
        self.named(role, label).into_iter().next().unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.names()))
    }

    fn names(&self) -> Vec<(Role, String)> {
        self.nodes().into_iter().filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned()))).collect()
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    fn press(&mut self, node: &Node) {
        let b = node.bounds().expect("bounds");
        let r = Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
        self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    fn click(&mut self, role: Role, label: &str) {
        let node = self.node(role, label);
        self.press(&node);
    }

    /// Opens the review of the runtime named `name`.
    fn review(&mut self, name: &str) {
        self.click(Role::Button, &review_name(name));
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }
}

/// The name of the button that opens a runtime's review: what it does and for which runtime.
fn review_name(name: &str) -> String {
    [text::REVIEW.to_string(), format!("{name} runtime")].join(" · ")
}

const DIRECTML: &str = "ONNX Runtime (DirectML)";

#[test]
fn the_list_names_each_runtime_with_its_license_and_sizes_and_starts_nothing() {
    let _language = astarot_i18n::testing::use_language("en");
    let stage = Stage::new(json!({}));
    assert!(stage.says("ONNX Runtime (DirectML)") && stage.says("VOICEVOX runtime"), "{:?}", stage.names());
    assert!(stage.says("MIT") && stage.says("Download about 30.0 MiB") && stage.says("Free space needed about 0.08 GiB"), "{:?}", stage.names());
    // One review for each runtime, each named for its runtime.
    assert!(stage.named(Role::Button, &review_name(DIRECTML)).len() == 1 && stage.named(Role::Button, &review_name("VOICEVOX")).len() == 1);
    assert!(stage.named(Role::Button, &text::START.to_string()).is_empty(), "no start outside a review");
    assert_eq!(stage.app.downloads.reviewed(), None);
}

#[test]
fn the_review_says_what_is_fetched_and_cannot_start_before_the_consent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.review(DIRECTML);
    assert_eq!(stage.app.downloads.reviewed(), Some("onnxruntime-directml"));
    for words in [
        "Get ONNX Runtime (DirectML)",
        "ONNX Runtime 1.24.4",
        "DirectML 1.15.4",
        "About 30.0 MiB",
        "About 0.08 GiB",
        "Windows only",
        "directly from NuGet",
        "send it to Microsoft",
        "only integrated graphics",
        "Fetching does not change the processing device translation uses.",
        "https://example.test/onnx-license",
        "vc_runtimes/onnxruntime-directml",
    ] {
        assert!(stage.says(words), "{words}: {:?}", stage.names());
    }
    // Back has the keyboard: Enter starts nothing.
    assert_eq!(stage.focused(), Some((Role::Button, model_text::BACK.to_string())));
    let consent = text::CONSENT.to_string();
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::False));
    assert!(stage.node(Role::Button, &text::START.to_string()).is_disabled());
    stage.key(Key::Enter);
    assert_eq!(stage.app.downloads.reviewed(), None, "Enter went back");

    stage.review(DIRECTML);
    stage.click(Role::CheckBox, &consent);
    assert!(!stage.node(Role::Button, &text::START.to_string()).is_disabled());
    // Ticking it starts nothing by itself.
    assert!(!stage.app.downloads.is_busy());
    assert!(stage.app.urls.opened().is_empty(), "no page is opened without a press on its link");
}

#[test]
fn closing_the_review_forgets_the_consent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    let consent = text::CONSENT.to_string();
    stage.review("VOICEVOX");
    assert!(stage.says("Fetching does not start VOICEVOX or read anything aloud."), "{:?}", stage.names());
    stage.click(Role::CheckBox, &consent);
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::True));
    stage.key(Key::Escape);
    assert_eq!(stage.app.downloads.reviewed(), None);
    // Opened again, also for another runtime, it asks again.
    stage.review(DIRECTML);
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::False));
    assert!(stage.node(Role::Button, &text::START.to_string()).is_disabled());
}

#[test]
fn a_running_setup_shows_its_step_and_offers_no_other_review() {
    let _language = astarot_i18n::testing::use_language("en");
    let running = json!({ "observation_id": "2", "installed": {}, "jobs": {
        "onnxruntime-directml": { "job_id": "j1", "phase": "libraries", "step": 2, "steps": 4 },
    } });
    let stage = Stage::new(running);
    assert!(stage.says("Fetching ONNX Runtime and DirectML"), "{:?}", stage.names());
    assert!(stage.says("Runtime setup progress"), "{:?}", stage.names());
    let stop = [text::CANCEL.to_string(), format!("{DIRECTML} runtime")].join(" · ");
    assert_eq!(stage.named(Role::Button, &stop).len(), 1);
    assert!(stage.named(Role::Button, &review_name(DIRECTML)).is_empty());
    assert!(stage.node(Role::Button, &review_name("VOICEVOX")).is_disabled(), "one setup at a time");
}

#[test]
fn a_setup_that_ended_says_how_and_goes_on_through_a_new_review() {
    let _language = astarot_i18n::testing::use_language("en");
    let ended = json!({ "observation_id": "3", "installed": { "voicevox": "vc_runtimes/voicevox" }, "jobs": {
        "onnxruntime-directml": { "job_id": "j1", "phase": "failed", "step": 2, "steps": 4, "error_code": "vc_runtime_space" },
        "voicevox": { "job_id": "j2", "phase": "ready", "step": 4, "steps": 4, "warning_code": "voicevox_gpu_unusable" },
    } });
    let mut stage = Stage::new(ended);
    for key in [text::STATUS_SPACE, text::SPACE_ACTION, text::STATUS_READY, text::STATUS_GPU, text::GPU_ACTION] {
        assert!(stage.says(&key.to_string()), "{key:?}: {:?}", stage.names());
    }
    assert!(stage.named(Role::Button, &review_name("VOICEVOX")).is_empty(), "nothing to fetch for a runtime that is ready");
    // The failed one goes on through a review, which asks for the consent again.
    let resume = [text::RESUME.to_string(), format!("{DIRECTML} runtime")].join(" · ");
    stage.click(Role::Button, &resume);
    assert_eq!(stage.app.downloads.reviewed(), Some("onnxruntime-directml"));
    assert_eq!(stage.node(Role::CheckBox, &text::CONSENT.to_string()).toggled(), Some(Toggled::False));
}


#[test]
fn a_runtime_that_waits_for_a_restart_offers_no_other_download() {
    let _language = astarot_i18n::testing::use_language("en");
    let waiting = json!({ "observation_id": "4", "installed": {}, "jobs": {
        "onnxruntime-directml": { "job_id": "j1", "phase": "restart_required", "step": 4, "steps": 4 },
    } });
    let stage = Stage::new(waiting);
    assert!(stage.says("Restart ASTAROT."), "{:?}", stage.names());
    assert!(stage.named(Role::Button, &review_name(DIRECTML)).is_empty(), "fetching again in this run would change nothing");
    assert!(!stage.node(Role::Button, &review_name("VOICEVOX")).is_disabled(), "another runtime can still be reviewed");
}

#[test]
fn voicevox_review_formats_notice_as_structured_bullets() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(json!({}));
    stage.click(Role::Button, &format!("{} · VOICEVOXの実行環境", text::REVIEW));
    assert!(stage.says("・取得物："), "{:?}", stage.names());
    assert!(stage.says("・規約と禁止事項："), "{:?}", stage.names());
}
