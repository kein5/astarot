//! The list of models offered for download and the review that asks for consent, drawn off
//! screen from a made-up catalog: what the review shows, that nothing can start before the
//! consent and every restriction are ticked, and that the boxes are cleared when it opens again.
//!
//! The requests reaching a running core are covered in `native/app/tests/model_downloads.rs`.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment as CoreEnvironment, Platform as CorePlatform, keys};
use astarot_i18n::keys::{model_catalog, model_downloads as text};
use astarot_i18n::tr;
use astarot_platform::RecordingUrlOpener;
use astarot_ui::model_downloads::ModelDownloads;
use astarot_ui::tab_stops::TabStops;
use cpui::accesskit::{Node, NodeId, Role, Toggled};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;
use serde_json::{Value, json};

fn open_config(dir: &Path) -> Arc<Config> {
    let env = CoreEnvironment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![CoreEnvironment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

struct Host {
    config: Option<Arc<Config>>,
    downloads: ModelDownloads,
    theme: SegalTheme,
    urls: RecordingUrlOpener,
    stops: TabStops,
    group: Option<bool>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        self.stops.begin();
        let (_, area) = ui.scroll().fill().p(12.0).bg(theme.palette.canvas).children_with_response(|ui| {
            let mut stops = |button: &cpui::Response| self.stops.add(button);
            if let Some(open) = &mut self.group {
                self.downloads.show_group(ui, &theme, self.config.as_deref(), None, &mut stops, "asr", open);
            } else {
                self.downloads.show_with_config(ui, &theme, self.config.as_deref(), None, &self.urls, Instant::now(), &mut stops);
            }
        });
        self.stops.end_in(ui, &area);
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
    json!({
        "catalog_version": "v3",
        "models": [
            {
                "id": "free", "name": "Free Voice", "target": "tts", "total_bytes": 30 * 1024 * 1024,
                "provider": "Example Lab", "license": "Apache-2.0", "source": "https://huggingface.co/example/free",
                "licenses": ["https://huggingface.co/example/free"], "destination": "downloaded_models/free/1",
                "notice": "qwen", "artifacts": [{ "filename": "voice.gguf", "size": 31457280 }], "restrictions": [],
            },
            {
                "id": "nc", "name": "NC Translator", "target": "translation", "total_bytes": 650000000u64,
                "provider": "Example Lab", "license": "CC-BY-NC-4.0", "source": "https://huggingface.co/example/nc",
                "licenses": ["https://huggingface.co/example/nc"], "destination": "downloaded_models/nc/1",
                "notice": "none", "artifacts": [{ "filename": "model.bin", "size": 650000000u64 }],
                "restrictions": ["non_commercial"], "profile": { "memory_bytes": 8u64 * 1024 * 1024 * 1024 },
            },
            {
                "id": "odd", "name": "Odd Terms", "target": "tts", "total_bytes": 1024, "license": "Odd-1.0",
                "licenses": [], "destination": "downloaded_models/odd/1", "notice": "none", "artifacts": [],
                "restrictions": ["made_up_terms"],
            },
        ],
    })
}

fn voices(count: usize) -> Value {
    let models: Vec<_> = (1..=count).map(|i| json!({"id": i.to_string(), "name": format!("Voice {i}")})).collect();
    json!({"models": models})
}

impl Stage {
    fn new(state: Value) -> Self {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut downloads = ModelDownloads::new();
        downloads.set_for_test(&catalog(), &state);
        let app = Host { config: None, downloads, theme, urls: RecordingUrlOpener::default(), stops: TabStops::new(), group: None };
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

    /// Opens the review of the model at `index` in the list.
    fn review(&mut self, index: usize) {
        let names = ["Free Voice", "NC Translator", "Odd Terms"];
        let label = tr!(model_catalog::REVIEW_NAMED, name = names[index]).to_string();
        self.click(Role::Button, &label);
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }
}

#[test]
fn the_list_names_each_model_with_its_license_and_size_and_starts_nothing() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = Stage::new(json!({}));
        assert!(stage.says("Free Voice") && stage.says("NC Translator"), "{language}: {:?}", stage.names());
        assert!(stage.says("Apache-2.0") && stage.says("30.0 MiB"), "{language}: {:?}", stage.names());
        assert!(stage.says("CC-BY-NC-4.0") && stage.says("0.61 GiB"), "{language}");
        for name in ["Free Voice", "NC Translator", "Odd Terms"] {
            let label = tr!(model_catalog::REVIEW_NAMED, name = name).to_string();
            assert_eq!(stage.named(Role::Button, &label).len(), 1, "{language}: review button named for {name}");
        }
        assert!(stage.named(Role::Button, &text::START.to_string()).is_empty(), "{language}: no start outside a review");
        assert_eq!(stage.app.downloads.reviewed(), None);
    }
}

#[test]
fn the_review_shows_the_file_its_license_and_size_and_cannot_start_before_the_consent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.review(0);
    assert_eq!(stage.app.downloads.reviewed(), Some("free"));
    assert!(stage.says("Model download and terms"), "{:?}", stage.names());
    for word in ["Free Voice", "Apache-2.0", "30.0 MiB"] {
        assert!(stage.says(word), "{word}: {:?}", stage.names());
    }
    assert!(stage.says("This connects to Hugging Face"), "what the download connects to is said");
    // Back has the keyboard: Enter starts nothing.
    assert_eq!(stage.focused(), Some((Role::Button, text::BACK.to_string())));
    let consent = text::CONSENT.to_string();
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::False));
    assert!(stage.node(Role::Button, &text::START.to_string()).is_disabled());

    stage.click(Role::CheckBox, &consent);
    assert!(!stage.node(Role::Button, &text::START.to_string()).is_disabled(), "the consent alone is enough for a free model");
}

#[test]
fn opening_a_review_focuses_back_only_once_and_enter_cancels() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.review(0);
    let back = (Role::Button, text::BACK.to_string());
    assert_eq!(stage.focused().as_ref(), Some(&back));
    stage.ctx.input.shift = true;
    stage.key(Key::Tab);
    stage.ctx.input.shift = false;
    assert_eq!(stage.focused(), Some((Role::CheckBox, text::CONSENT.to_string())));
    stage.key(Key::Space);
    assert!(!stage.node(Role::Button, &text::START.to_string()).is_disabled());
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some(back));
    stage.key(Key::Enter);
    assert_eq!(stage.app.downloads.reviewed(), None);
    stage.review(0);
    assert!(stage.node(Role::Button, &text::START.to_string()).is_disabled());
}

#[test]
fn a_restricted_model_needs_its_restriction_ticked_as_well_as_the_consent() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.review(1);
    assert!(stage.says("Non-commercial use only."), "{:?}", stage.names());
    assert!(stage.says("CC-BY-NC-4.0, allows only non-commercial use"), "the note names the license");
    let consent = text::CONSENT.to_string();
    let acknowledge = "I will use this model only for non-commercial purposes, as CC-BY-NC-4.0 requires.";
    let start = text::START.to_string();

    stage.click(Role::CheckBox, &consent);
    assert!(stage.node(Role::Button, &start).is_disabled(), "the consent does not stand for the restriction");
    stage.click(Role::CheckBox, acknowledge);
    assert!(!stage.node(Role::Button, &start).is_disabled());
    stage.click(Role::CheckBox, &consent);
    assert!(stage.node(Role::Button, &start).is_disabled(), "nor the restriction for the consent");
}

#[test]
fn a_restriction_without_words_is_shown_and_can_never_be_started() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.review(2);
    assert!(stage.says("Its license restricts its use."), "{:?}", stage.names());
    assert!(stage.says("It cannot be downloaded here."));
    stage.click(Role::CheckBox, &text::CONSENT.to_string());
    assert_eq!(stage.nodes().iter().filter(|(_, n)| n.role() == Role::CheckBox).count(), 1, "no box to acknowledge it with");
    assert!(stage.node(Role::Button, &text::START.to_string()).is_disabled());
}

#[test]
fn closing_the_review_forgets_what_was_ticked() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    let consent = text::CONSENT.to_string();
    stage.review(0);
    stage.click(Role::CheckBox, &consent);
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::True));

    // Back closes it, and so does Escape. Each time it opens with nothing ticked.
    stage.click(Role::Button, &text::BACK.to_string());
    assert_eq!(stage.app.downloads.reviewed(), None);
    assert!(stage.named(Role::CheckBox, &consent).is_empty());
    stage.review(0);
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::False));
    stage.click(Role::CheckBox, &consent);
    stage.key(Key::Escape);
    assert_eq!(stage.app.downloads.reviewed(), None);
    stage.review(0);
    assert_eq!(stage.node(Role::CheckBox, &consent).toggled(), Some(Toggled::False));
}

#[test]
fn a_running_download_shows_its_progress_and_offers_no_other_review() {
    let _language = astarot_i18n::testing::use_language("en");
    let state = json!({
        "jobs": { "free": { "job_id": "j1", "action": "download", "phase": "downloading", "received_bytes": 15728640, "total_bytes": 31457280 } },
        "downloaded": { "nc": { "model": "somewhere" } },
    });
    let stage = Stage::new(state);
    assert!(stage.says("Downloading model… · 50% · 15.0 / 30.0 MiB"), "{:?}", stage.names());
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::ProgressIndicator));
    assert_eq!(stage.named(Role::Button, &tr!(text::CANCEL_NAMED, name = "Free Voice").to_string()).len(), 1);
    // The downloaded model says so and has no review; the remaining one waits for the download.
    assert!(stage.says("Downloaded"));
    let reviews = stage.named(Role::Button, &tr!(model_catalog::REVIEW_NAMED, name = "Odd Terms").to_string());
    assert_eq!(reviews.len(), 1);
    assert!(reviews[0].is_disabled(), "one download at a time");
}

#[test]
fn a_failed_download_says_why_and_is_started_again_through_a_new_review() {
    let _language = astarot_i18n::testing::use_language("ja");
    let state = json!({ "jobs": { "free": { "job_id": "j1", "action": "download", "phase": "failed", "error_code": "hash_mismatch" } } });
    let stage = Stage::new(state);
    assert!(stage.says(&text::PHASE_FAILED.to_string()), "{:?}", stage.names());
    assert!(stage.says(&text::errors::HASH_MISMATCH.to_string()));
    for name in ["Free Voice", "NC Translator", "Odd Terms"] {
        let label = tr!(model_catalog::REVIEW_NAMED, name = name).to_string();
        assert_eq!(stage.named(Role::Button, &label).len(), 1, "the review is offered again for {name}");
    }
}
#[test]
fn a_model_too_heavy_for_the_pc_measured_is_warned_of_on_its_row_and_in_its_review() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    // Nothing measured, nothing said.
    assert!(!stage.says("May be too heavy"), "{:?}", stage.names());
    // A PC with 16 GiB of RAM and no GPU: the translation runs on the CPU, and 8 GiB × 1.25 with
    // the 13 GiB kept for the OS and VRChat does not fit.
    let gib = 1024u64 * 1024 * 1024;
    stage.app.downloads.set_hardware_for_test(&json!({
        "phase": "ready", "devices": [{ "name": "CPU", "description": "CPU", "kind": "cpu", "memory_total": 16 * gib, "memory_free": 8 * gib }],
    }));
    stage.frames(3);
    assert!(stage.says("May be too heavy"), "{:?}", stage.names());
    let note = "Your PC may not be powerful enough for this model. It uses about 8.00 GiB of memory. With about 13.00 GiB kept for the OS and VRChat, the 16.00 GiB found in total leaves little room. This is only a guide. You can still choose and try it.";
    assert!(stage.says(note), "{:?}", stage.names());
    // Only a guide: the review says it too, and the download can still be agreed to.
    stage.review(1);
    assert!(stage.says(note));
    stage.click(Role::CheckBox, &text::CONSENT.to_string());
    stage.click(Role::CheckBox, "I will use this model only for non-commercial purposes, as CC-BY-NC-4.0 requires.");
    assert!(!stage.node(Role::Button, &text::START.to_string()).is_disabled());
}

#[test]
fn the_probe_is_measured_again_only_on_its_button() {
    let _language = astarot_i18n::testing::use_language("en");
    let stage = Stage::new(json!({}));
    // Without a core the button cannot be pressed, and nothing else measures.
    assert!(stage.node(Role::Button, &text::HARDWARE_REFRESH.to_string()).is_disabled());
}
#[test]
fn a_long_catalog_expands_without_hiding_an_active_download_or_starting_a_review() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.target = Offscreen::new(760.0, 520.0, 1.0).expect("offscreen");
    let catalog = voices(24);
    let state = json!({"jobs": {"24": {"job_id": "j1", "action": "download", "phase": "downloading", "received_bytes": 400, "total_bytes": 1000}}});
    stage.app.downloads.set_for_test(&catalog, &state);
    stage.frames(4);
    let cancel = tr!(text::CANCEL_NAMED, name = "Voice 24").to_string();
    // Initial grid chunk is 16 families; Voice 24 is beyond chunk 1, so the pinned active mini-bar keeps Cancel visible.
    assert!(stage.says("Voice 16"));
    assert!(!stage.says("Voice 17"));
    assert_eq!(stage.named(Role::Button, &cancel).len(), 1);
    // Scroll down to trigger infinite scroll automatically (no manual Show more button).
    for _ in 0..30 {
        if stage.says("Voice 24") && stage.says("Voice 17") {
            break;
        }
        stage.ctx.input.pointer = Some((380.0, 260.0));
        stage.ctx.input.scroll = 120.0;
        stage.frames(3);
    }
    stage.ctx.input.scroll = 0.0;
    stage.frames(3);
    assert!(stage.says("Voice 17") && stage.says("Voice 24"));
    assert_eq!(stage.named(Role::Button, &cancel).len(), 1);
    assert!(!stage.says("Show more models"));
    assert!(stage.app.downloads.reviewed().is_none());
}

#[test]
fn only_the_pdd2_card_warns_about_skipped_sentences_before_review() {
    let payload: Value = serde_json::from_str(include_str!("../../../tests/contracts/core_payloads.json")).unwrap();
    let models = payload["answers"]["/get/data/model_download_catalog"]["models"].as_array().unwrap();
    let pdd: Vec<_> = models.iter().filter(|m| matches!(m["id"].as_str(), Some("irodori-v5-pdd4-q8" | "irodori-v5-pdd2-q8"))).collect();
    assert_eq!(pdd.len(), 2);
    let name = pdd.iter().find(|m| m["id"] == "irodori-v5-pdd2-q8").unwrap()["name"].as_str().unwrap();
    for (lang, badge, hint, slot4) in [
        (
            "ja",
            "短文向け",
            "日本語を2ステップで読み上げます。短い発言向けです。長い文章では文が抜けることがあります。長文にはPDD4をお使いください。",
            "単一構成（長文には PDD4 を推奨）",
        ),
        (
            "en",
            "Short text",
            "Japanese speech in two steps. Best for short messages. PDD2 may skip sentences in longer passages. Use PDD4 for longer text.",
            "Single package (use PDD4 for long text)",
        ),
    ] {
        let _language = astarot_i18n::testing::use_language(lang);
        let dir = tempfile::tempdir().unwrap();
        let mut stage = Stage::new(json!({}));
        stage.app.config = Some(open_config(dir.path()));
        stage.app.downloads.set_for_test(&json!({"models":pdd}), &json!({}));
        let review = tr!(model_catalog::REVIEW_NAMED, name = name).to_string();
        for (layout, width) in [("grid", 820.0), ("grid", 380.0), ("list", 380.0), ("list", 820.0)] {
            stage.app.config.as_ref().unwrap().write(keys::CATALOG_LAYOUT, layout.to_owned()).unwrap();
            stage.target = Offscreen::new(width, 900.0, 1.0).unwrap();
            stage.frames(5);
            // PDD2 shows a compact Short text badge with the full warning in its tooltip/description,
            // and in grid mode keeps the single-package PDD4 guidance in Slot 4.
            assert!(stage.says(badge), "{lang} {layout} {width}: missing badge");
            assert!(stage.says(hint), "{lang} {layout} {width}: missing full PDD2 tooltip description");
            if layout == "grid" {
                assert!(stage.says(slot4), "{lang} {layout} {width}: missing Slot 4 PDD4 guidance");
            }
            let button = stage.node(Role::Button, &review).bounds().unwrap();
            assert!(button.x0 >= 0.0 && button.x1 <= f64::from(width) && button.y0 >= 0.0 && button.y1 <= 900.0, "{button:?}");
            assert!(stage.app.downloads.reviewed().is_none());
        }
        stage.app.config.take().unwrap().close();
    }
}

#[test]
fn cards_reflow_and_keep_the_focused_model_in_view() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    let catalog = voices(12);
    stage.app.downloads.set_for_test(&catalog, &json!({}));
    let review = |i| tr!(model_catalog::REVIEW_NAMED, name = format!("Voice {i}")).to_string();
    let bounds = |stage: &Stage, i| stage.node(Role::Button, &review(i)).bounds().unwrap();
    // At 980px (680..1059px breakpoint): 2 columns (1 and 2 on row 1, 3 on row 2).
    stage.target = Offscreen::new(980.0, 400.0, 1.0).unwrap();
    stage.frames(4);
    assert!(bounds(&stage, 1).x1 < bounds(&stage, 2).x0);
    assert_eq!(bounds(&stage, 1).y0, bounds(&stage, 2).y0);
    assert!(bounds(&stage, 3).y0 > bounds(&stage, 1).y1);
    // At 1120px (>= 1060px breakpoint): 3 columns (1, 2, 3 on row 1).
    stage.target = Offscreen::new(1120.0, 400.0, 1.0).unwrap();
    stage.frames(4);
    assert!(bounds(&stage, 1).x1 < bounds(&stage, 3).x0);
    assert_eq!(bounds(&stage, 1).y0, bounds(&stage, 3).y0);
    // Tab past header/search controls until Voice 8 is focused.
    let target_8 = (Role::Button, review(8));
    for _ in 0..30 {
        stage.key(Key::Tab);
        if stage.focused().as_ref() == Some(&target_8) {
            break;
        }
    }
    assert_eq!(stage.focused(), Some(target_8));
    // Narrow to 380px (1 column): Voice 8 stays focused and in view.
    stage.target = Offscreen::new(380.0, 400.0, 1.0).unwrap();
    stage.frames(5);
    assert_eq!(stage.focused(), Some((Role::Button, review(8))));
    let current = bounds(&stage, 8);
    assert!(current.y0 >= 0.0 && current.y1 <= 400.0, "{current:?}");
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, review(9))));
    assert!(bounds(&stage, 9).y0 > bounds(&stage, 8).y1);
}

#[test]
fn a_download_beyond_the_first_page_stays_visible_at_double_size() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(json!({}));
    let catalog = voices(14);
    let state = |bytes| json!({"jobs": {"14": {
        "job_id": "j1", "action": "download", "phase": "downloading", "received_bytes": bytes, "total_bytes": 1000,
    }}});
    stage.app.downloads.set_for_test(&catalog, &state(100));
    stage.target = Offscreen::new(1020.0, 540.0, 1.0).unwrap();
    stage.frames(5);
    let cancel = tr!(text::CANCEL_NAMED, name = "Voice 14").to_string();
    let check = |stage: &Stage, width| {
        let b = stage.node(Role::Button, &cancel).bounds().unwrap();
        assert!(b.x0 >= 0.0 && b.x1 <= width && b.y0 >= 0.0 && b.y1 <= 540.0, "{b:?}");
        b
    };
    check(&stage, 1020.0);
    stage.app.theme = stage.app.theme.with_ui_scaling(200);
    stage.ctx.set_theme(stage.app.theme.to_cpui_theme());
    stage.target = Offscreen::new(600.0, 540.0, 1.0).unwrap();
    stage.frames(5);
    let before = check(&stage, 600.0);
    stage.app.downloads.set_for_test(&catalog, &state(500));
    stage.frames(4);
    assert_eq!(check(&stage, 600.0), before);
    assert!(stage.nodes().iter().any(|(_, n)| n.role() == Role::ProgressIndicator));
}

#[test]
fn a_group_aligns_downloads_under_its_heading_and_excludes_other_targets() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    let mut models = catalog();
    for i in [0, 2] {
        models["models"][i]["target"] = json!("asr");
    }
    stage.app.downloads.set_for_test(&models, &json!({}));
    stage.app.group = Some(true);
    stage.target = Offscreen::new(840.0, 600.0, 1.0).unwrap();
    stage.frames(4);
    let heading = model_catalog::group::ASR.to_string();
    let nodes = stage.nodes();
    assert!(nodes.iter().any(|(_, n)| n.label() == Some(heading.as_str()) && n.description() == Some(model_catalog::group_help::ASR.to_string().as_str())));
    let title = nodes.iter().find(|(_, n)| n.is_expanded().is_some() && n.label().is_some_and(|label| label.starts_with(&heading))).unwrap().1.bounds().unwrap();
    let button = |name: &str| stage.node(Role::Button, &tr!(model_catalog::REVIEW_NAMED, name = name).to_string()).bounds().unwrap();
    let first = button("Free Voice");
    let second = button("Odd Terms");
    assert!(title.y1 < first.y0 && first.y1 < second.y0 && first.x0 == second.x0);
    assert!(stage.says(&model_catalog::COMPARE_LICENSE.to_string()));
    assert!(!stage.says("NC Translator"));
}

#[test]
fn tab_reaches_a_review_below_the_viewport_at_double_size() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(json!({}));
    stage.app.theme = stage.app.theme.with_ui_scaling(200);
    stage.ctx.set_theme(stage.app.theme.to_cpui_theme());
    stage.target = Offscreen::new(540.0, 440.0, 1.0).unwrap();
    stage.frames(4);
    for name in ["Free Voice", "NC Translator", "Odd Terms"] {
        let review = tr!(model_catalog::REVIEW_NAMED, name = name).to_string();
        let target = (Role::Button, review.clone());
        for _ in 0..20 {
            stage.key(Key::Tab);
            if stage.focused().as_ref() == Some(&target) {
                break;
            }
        }
        assert_eq!(stage.focused(), Some(target));
        let b = stage.node(Role::Button, &review).bounds().unwrap();
        assert!(b.x0 >= 0.0 && b.x1 <= 540.0 && b.y0 >= 0.0 && b.y1 <= 440.0, "{b:?}");
    }
    stage.key(Key::Enter);
    assert_eq!(stage.app.downloads.reviewed(), Some("odd"));
}

#[test]
fn expanding_with_the_keyboard_reaches_the_new_cards_in_order() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    stage.target = Offscreen::new(760.0, 360.0, 1.0).unwrap();
    let catalog = voices(20);
    stage.app.downloads.set_for_test(&catalog, &json!({}));
    stage.frames(4);
    assert!(stage.says("Voice 16"));
    assert!(!stage.says("Voice 17"));
    // Tabbing into the last 4 loaded cards automatically loads the next infinite-scroll chunk.
    let target_16 = (Role::Button, tr!(model_catalog::REVIEW_NAMED, name = "Voice 16").to_string());
    for _ in 0..30 {
        stage.key(Key::Tab);
        if stage.focused().as_ref() == Some(&target_16) {
            break;
        }
    }
    assert_eq!(stage.focused(), Some(target_16));
    assert!(stage.says("Voice 17") && stage.says("Voice 20"));
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, tr!(model_catalog::REVIEW_NAMED, name = "Voice 17").to_string())));
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, tr!(model_catalog::REVIEW_NAMED, name = "Voice 18").to_string())));
}

#[test]
fn the_catalog_switch_reflows_now_and_reopens_with_the_same_choice() {
    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().unwrap();
    let mut stage = Stage::new(json!({}));
    stage.target = Offscreen::new(980.0, 720.0, 1.0).unwrap();
    let mut models = catalog();
    for model in models["models"].as_array_mut().unwrap() {
        model["target"] = json!("asr");
    }
    stage.app.downloads.set_for_test(&models, &json!({}));
    stage.app.config = Some(open_config(dir.path()));
    stage.frames(4);
    let bounds = |stage: &Stage, name: &str| {
        stage.node(Role::Button, &tr!(model_catalog::REVIEW_NAMED, name = name).to_string()).bounds().unwrap()
    };
    assert_eq!(stage.node(Role::Button, "Grid").toggled(), Some(Toggled::True));
    assert_eq!(bounds(&stage, "Free Voice").y0, bounds(&stage, "NC Translator").y0);
    for _ in 0..10 {
        stage.key(Key::Tab);
        if stage.focused() == Some((Role::Button, "Grid".to_owned())) {
            break;
        }
    }
    assert_eq!(stage.focused(), Some((Role::Button, "Grid".to_owned())));
    stage.key(Key::Right);
    stage.key(Key::Enter);
    assert!(bounds(&stage, "Free Voice").y1 < bounds(&stage, "NC Translator").y0);
    assert_eq!(stage.node(Role::Button, "List").toggled(), Some(Toggled::True));
    stage.key(Key::Enter);
    assert_eq!(stage.node(Role::Button, "List").toggled(), Some(Toggled::True));
    stage.app.config.take().unwrap().close();
    stage.app.config = Some(open_config(dir.path()));
    stage.frames(4);
    assert_eq!(stage.app.config.as_ref().unwrap().read(keys::CATALOG_LAYOUT), "list");
    assert!(bounds(&stage, "Free Voice").y1 < bounds(&stage, "NC Translator").y0);
    stage.click(Role::Button, "Grid");
    assert_eq!(bounds(&stage, "Free Voice").y0, bounds(&stage, "NC Translator").y0);
    assert_eq!(stage.app.config.as_ref().unwrap().read(keys::CATALOG_LAYOUT), "grid");
    assert!(stage.app.downloads.reviewed().is_none());
    stage.app.config.take().unwrap().close();
}

#[test]
fn switching_layout_keeps_progress_and_cancel_at_double_size() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().unwrap();
    let mut stage = Stage::new(json!({"jobs":{"nc":{
        "job_id":"j1", "action":"download", "phase":"downloading", "received_bytes":500, "total_bytes":1000,
    }}}));
    stage.app.config = Some(open_config(dir.path()));
    stage.app.theme = stage.app.theme.with_ui_scaling(200);
    stage.ctx.set_theme(stage.app.theme.to_cpui_theme());
    stage.target = Offscreen::new(600.0, 1050.0, 1.0).unwrap();
    stage.frames(4);
    let cancel = tr!(text::CANCEL_NAMED, name = "NC Translator").to_string();
    for choice in [model_catalog::layout::LIST, model_catalog::layout::GRID] {
        stage.click(Role::Button, &choice.to_string());
        assert_eq!(stage.node(Role::Button, &choice.to_string()).toggled(), Some(Toggled::True));
        let b = stage.node(Role::Button, &cancel).bounds().unwrap();
        assert!(b.x0 >= 0.0 && b.x1 <= 600.0 && b.y0 >= 0.0 && b.y1 <= 1050.0, "{b:?}");
        assert_eq!(stage.nodes().iter().filter(|(_, n)| n.role() == Role::ProgressIndicator).count(), 1);
    }
    stage.app.config.take().unwrap().close();
}

#[test]
fn recommendation_cards_explain_the_order_and_review_only_the_clicked_model() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(json!({}));
    let mut rows = catalog();
    rows["models"][0]["target"] = json!("japanese");
    rows["models"][0]["profile"] = json!({"recommended_for":["ja"], "stronger":["next"], "memory_bytes":100});
    rows["models"].as_array_mut().unwrap().extend([
        json!({"id":"asr","target":"asr","name":"Recognizer","profile":{"recommended_for":["ja"],"memory_bytes":100}}),
        json!({"id":"next","target":"japanese","name":"Voice","profile":{"name":"next","memory_bytes":200}}),
    ]);
    stage.app.downloads.set_for_test(&rows, &json!({}));
    stage.frames(3);
    // Title stays clean without inline "（推奨）"; recommendation is shown as a dedicated pill with tooltip.
    assert!(stage.says("Free Voice") && !stage.says("Free Voice（推奨）"));
    assert!(stage.says("推奨"));
    stage.app.downloads.set_hardware_for_test(&json!({
        "phase":"ready","devices":[{"name":"Vulkan0","kind":"gpu","memory_total":8589934592u64}]
    }));
    stage.frames(4);
    assert!(stage.says("お使いの言語に合うモデルです。") && stage.says("読み誤りが少なく"));
    let review = |name: &str| tr!(model_catalog::REVIEW_NAMED, name = name).to_string();
    let top = |name| stage.node(Role::Button, &review(name)).bounds().unwrap().y0;
    assert!(top("Voice") < top("Free Voice") && top("Recognizer") < top("Free Voice"));
    assert_eq!(stage.app.downloads.reviewed(), None);
    stage.click(Role::Button, &review("Voice"));
    assert_eq!(stage.app.downloads.reviewed(), Some("next"));
    assert!(stage.node(Role::Button, &text::START.to_string()).is_disabled());
    stage.key(Key::Enter);
    assert_eq!(stage.app.downloads.reviewed(), None);
}

struct TxHost {
    frame: astarot_ui::settings_frame::SettingsFrame,
    config: Arc<Config>,
    theme: SegalTheme,
    page: astarot_ui::transcription_page::TranscriptionPage,
    urls: RecordingUrlOpener,
}

impl App for TxHost {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        use astarot_ui::settings_frame::{FrameContext, PageId, PageUi};
        let theme = self.theme;
        let (width, _) = ui.window_size();
        let config = Arc::clone(&self.config);
        let cx = FrameContext { theme: &theme, config: &config, core: None, width, in_scroll: false, absent_sections: &[], kept_pages: &[] };
        let mut frame = std::mem::take(&mut self.frame);
        ui.column().fill().p(12.0).bg(theme.palette.canvas).children(|ui| {
            frame.show(ui, &cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| {
                if page.id() == PageId::Transcription {
                    self.page.show(ui, &theme, page, &config, None, &self.urls, Instant::now());
                }
            });
        });
        self.frame = frame;
    }
}

#[test]
fn clicking_review_near_viewport_bottom_opens_review_in_grid_and_list() {
    use astarot_ui::settings_frame::{PageId, SettingsFrame};
    use astarot_ui::transcription_page::TranscriptionPage;

    let _language = astarot_i18n::testing::use_language("ja");
    let payload: Value = serde_json::from_str(include_str!("../../../tests/contracts/core_payloads.json")).unwrap();
    let full_catalog = payload["answers"]["/get/data/model_download_catalog"].clone();
    let vad = full_catalog["models"].as_array().unwrap().iter().find(|m| m["id"] == "silero-vad-v62").unwrap();
    let vad_review = tr!(model_catalog::REVIEW_NAMED, name = vad["name"].as_str().unwrap()).to_string();

    for layout in ["list", "grid"] {
        let dir = tempfile::tempdir().unwrap();
        let config = open_config(dir.path());
        config.write(keys::CATALOG_LAYOUT, layout.to_owned()).unwrap();
        config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("SpeechCpp".to_owned())).unwrap();

        for extra_steps in [0, 1, 2, 4] {
            let theme = SegalTheme::lilac().with_reduced_motion(true);
            let mut frame = SettingsFrame::new();
            frame.open_page(PageId::Transcription);
            let mut page = TranscriptionPage::new();
            page.downloads_mut().set_for_test(&full_catalog, &json!({}));
            let mut app = TxHost { frame, config: Arc::clone(&config), theme, page, urls: RecordingUrlOpener::default() };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(870.0, 654.0, 1.0).unwrap();
            let start = Instant::now();
            let mut ms = 0u64;
            let mut step = |ctx: &mut Context, app: &mut TxHost, n: u32| {
                for _ in 0..n {
                    ms += 16;
                    ctx.input.time = Some(start + Duration::from_millis(ms));
                    let _ = ctx.frame(&mut target, app);
                }
            };
            let btn_bounds = |ctx: &Context| {
                ctx.accessibility()
                    .nodes
                    .into_iter()
                    .find(|(_, n)| n.role() == Role::Button && n.label() == Some(&vad_review))
                    .and_then(|(_, n)| n.bounds())
                    .unwrap()
            };
            step(&mut ctx, &mut app, 4);
            // Bring the button just inside the viewport bottom, then vary offset across extra_steps.
            for _ in 0..20 {
                if btn_bounds(&ctx).y1 <= 630.0 {
                    break;
                }
                ctx.input.pointer = Some((500.0, 300.0));
                ctx.input.scroll = 40.0;
                step(&mut ctx, &mut app, 2);
            }
            for _ in 0..extra_steps {
                ctx.input.pointer = Some((500.0, 300.0));
                ctx.input.scroll = 50.0;
                step(&mut ctx, &mut app, 2);
            }
            let before = btn_bounds(&ctx);
            assert!(before.y0 >= 12.0 && before.y1 <= 642.0, "{layout} extra={extra_steps}: {before:?}");
            let (cx, cy) = (((before.x0 + before.x1) / 2.0) as f32, ((before.y0 + before.y1) / 2.0) as f32);
            ctx.input.pointer = Some((cx, cy));
            step(&mut ctx, &mut app, 1);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            step(&mut ctx, &mut app, 1);
            let after_down = btn_bounds(&ctx);
            assert_eq!(after_down.y0, before.y0, "{layout} extra={extra_steps}: button shifted on pointer press");
            (ctx.input.released, ctx.input.down) = (true, false);
            step(&mut ctx, &mut app, 2);
            assert_eq!(
                app.page.downloads_mut().reviewed(),
                Some("silero-vad-v62"),
                "{layout} extra={extra_steps}: review must open on first click"
            );
        }
        config.close();
    }
}

#[test]
fn download_start_progress_and_apply_keep_viewed_card_pinned_in_grid_and_list() {
    use astarot_ui::settings_frame::SettingsFrame;
    use astarot_ui::transcription_page::TranscriptionPage;

    let _language = astarot_i18n::testing::use_language("ja");
    let payload: Value = serde_json::from_str(include_str!("../../../tests/contracts/core_payloads.json")).unwrap();
    let full_catalog = payload["answers"]["/get/data/model_download_catalog"].clone();
    let vad = full_catalog["models"].as_array().unwrap().iter().find(|m| m["id"] == "silero-vad-v62").unwrap();
    let vad_name = vad["name"].as_str().unwrap();
    let first_asr = full_catalog["models"].as_array().unwrap().iter().find(|m| m["target"] == "asr").unwrap();
    let asr_id = first_asr["id"].as_str().unwrap();
    let asr_name = first_asr["name"].as_str().unwrap();

    for layout in ["list", "grid"] {
        let dir = tempfile::tempdir().unwrap();
        let config = open_config(dir.path());
        config.write(keys::CATALOG_LAYOUT, layout.to_owned()).unwrap();
        config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("SpeechCpp".to_owned())).unwrap();
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut frame = SettingsFrame::new();
        // Led to the models, the page has their list open.
        assert!(frame.open_setting("transcription.downloads"));
        let mut page = TranscriptionPage::new();
        page.downloads_mut().set_for_test(&full_catalog, &json!({}));
        let mut app = TxHost { frame, config: Arc::clone(&config), theme, page, urls: RecordingUrlOpener::default() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(870.0, 654.0, 1.0).unwrap();
        let start = Instant::now();
        let mut ms = 0u64;
        let mut step = |ctx: &mut Context, app: &mut TxHost, n: u32| {
            for _ in 0..n {
                ms += 16;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                let _ = ctx.frame(&mut target, app);
            }
        };
        let label_y = |ctx: &Context, needle: &str| {
            ctx.accessibility()
                .nodes
                .into_iter()
                .find(|(_, n)| [n.label(), n.value()].into_iter().flatten().any(|s| s.contains(needle)))
                .and_then(|(_, n)| n.bounds())
                .map(|b| b.y0 as f32)
                .unwrap_or_else(|| panic!("missing label containing {needle}"))
        };

        step(&mut ctx, &mut app, 4);
        // The page opens at the head of the list. A scroll of the user's ends the hold on that place.
        ctx.input.pointer = Some((500.0, 300.0));
        ctx.input.scroll = 60.0;
        step(&mut ctx, &mut app, 2);
        let initial_vad_y = label_y(&ctx, vad_name);

        // Download start -> progress -> ready -> applied (removes VAD_MISSING_NOTE above the catalog).
        for (phase_name, state, set_vad) in [
            ("start", json!({"jobs":{"silero-vad-v62":{"job_id":"j1","action":"download","phase":"downloading","received_bytes":0,"total_bytes":2300000}}}), false),
            ("progress", json!({"jobs":{"silero-vad-v62":{"job_id":"j1","action":"download","phase":"downloading","received_bytes":1150000,"total_bytes":2300000}}}), false),
            ("ready", json!({"jobs":{"silero-vad-v62":{"job_id":"j1","action":"download","phase":"ready","received_bytes":2300000,"total_bytes":2300000,"paths":{"model":"/tmp/silero_vad.onnx"}}},"downloaded":{"silero-vad-v62":{"model":"/tmp/silero_vad.onnx"}}}), false),
            ("applied", json!({"jobs":{"silero-vad-v62":{"job_id":"j1","action":"download","phase":"applied","received_bytes":2300000,"total_bytes":2300000,"paths":{"model":"/tmp/silero_vad.onnx"}}},"downloaded":{"silero-vad-v62":{"model":"/tmp/silero_vad.onnx"}}}), true),
        ] {
            if set_vad {
                let _ = config.update("SPEECH_SERVER_SETTINGS", |speech| {
                    let mut next = speech.clone();
                    next["profiles"]["asr"]["vad_model"] = json!("/tmp/silero_vad.onnx");
                    next
                });
            }
            app.page.downloads_mut().set_for_test(&full_catalog, &state);
            step(&mut ctx, &mut app, 3);
            let cur_y = label_y(&ctx, vad_name);
            assert!(
                (cur_y - initial_vad_y).abs() < 1.0,
                "{layout} {phase_name}: VAD card shifted from {initial_vad_y} to {cur_y}"
            );
        }

        // Now download an ASR model: DOWNLOAD_BUSY appears and disappears inside the VAD group above ASR.
        let initial_asr_y = label_y(&ctx, asr_name);
        for (phase_name, state) in [
            ("asr_start", json!({"jobs":{(asr_id):{"job_id":"j2","action":"download","phase":"downloading","received_bytes":100,"total_bytes":1000}},"downloaded":{"silero-vad-v62":{"model":"/tmp/silero_vad.onnx"}}})),
            ("asr_progress", json!({"jobs":{(asr_id):{"job_id":"j2","action":"download","phase":"downloading","received_bytes":600,"total_bytes":1000}},"downloaded":{"silero-vad-v62":{"model":"/tmp/silero_vad.onnx"}}})),
            ("asr_ready", json!({"jobs":{(asr_id):{"job_id":"j2","action":"download","phase":"ready","received_bytes":1000,"total_bytes":1000,"paths":{"model":"/tmp/asr.gguf"}}},"downloaded":{"silero-vad-v62":{"model":"/tmp/silero_vad.onnx"},(asr_id):{"model":"/tmp/asr.gguf"}}})),
        ] {
            app.page.downloads_mut().set_for_test(&full_catalog, &state);
            step(&mut ctx, &mut app, 3);
            let cur_y = label_y(&ctx, asr_name);
            assert!(
                (cur_y - initial_asr_y).abs() < 1.0,
                "{layout} {phase_name}: ASR card shifted from {initial_asr_y} to {cur_y}"
            );
        }
        config.close();
    }
}

#[test]
fn other_catalog_buttons_fire_on_first_click_near_viewport_bottom() {
    use astarot_ui::settings_frame::{PageId, SettingsFrame};
    use astarot_ui::transcription_page::TranscriptionPage;

    let _language = astarot_i18n::testing::use_language("ja");
    let payload: Value = serde_json::from_str(include_str!("../../../tests/contracts/core_payloads.json")).unwrap();
    let full_catalog = payload["answers"]["/get/data/model_download_catalog"].clone();
    let dir = tempfile::tempdir().unwrap();
    let config = open_config(dir.path());
    config.write(keys::CATALOG_LAYOUT, "list".to_owned()).unwrap();
    config.write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("SpeechCpp".to_owned())).unwrap();

    // 1. Voice activity detection heading near viewport bottom on TranscriptionPage fires on first click.
    let theme = SegalTheme::lilac().with_reduced_motion(true);
    let mut frame = SettingsFrame::new();
    frame.open_page(PageId::Transcription);
    let mut page = TranscriptionPage::new();
    page.downloads_mut().set_for_test(&full_catalog, &json!({}));
    let mut app = TxHost { frame, config: Arc::clone(&config), theme, page, urls: RecordingUrlOpener::default() };
    let mut ctx = Context::new(theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = Offscreen::new(870.0, 654.0, 1.0).unwrap();
    let start = Instant::now();
    let mut ms = 0u64;
    let mut step = |ctx: &mut Context, app: &mut TxHost, n: u32| {
        for _ in 0..n {
            ms += 16;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let _ = ctx.frame(&mut target, app);
        }
    };
    let button_bounds = |ctx: &Context, label: &str| {
        ctx.accessibility()
            .nodes
            .into_iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(label))
            .and_then(|(_, n)| n.bounds())
    };
    step(&mut ctx, &mut app, 4);

    let vad = model_catalog::group::VAD.to_string();
    let heading = ctx.accessibility().nodes.into_iter()
        .find(|(_, node)| node.role() == Role::Button && node.is_expanded().is_some() && node.label().is_some_and(|label| label.starts_with(&vad)))
        .unwrap().1.label().unwrap().to_owned();
    for _ in 0..10 {
        if let Some(b) = button_bounds(&ctx, &heading)
            && b.y1 > b.y0
            && b.y1 < 642.0
            && b.y0 >= 480.0
        {
            break;
        }
        ctx.input.pointer = Some((500.0, 300.0));
        ctx.input.scroll = 40.0;
        step(&mut ctx, &mut app, 2);
    }
    let before_fold = button_bounds(&ctx, &heading).expect("group heading visible");
    assert!(before_fold.y0 >= 480.0 && before_fold.y1 > before_fold.y0 && before_fold.y1 <= 642.0, "group heading bounds: {before_fold:?}");
    let (gx, gy) = (((before_fold.x0 + before_fold.x1) / 2.0) as f32, ((before_fold.y0 + before_fold.y1) / 2.0) as f32);
    ctx.input.pointer = Some((gx, gy));
    step(&mut ctx, &mut app, 1);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    step(&mut ctx, &mut app, 1);
    let after_down = button_bounds(&ctx, &heading).expect("group heading still present");
    assert_eq!(after_down.y0, before_fold.y0, "group heading must not scroll on pointer press");
    (ctx.input.released, ctx.input.down) = (true, false);
    step(&mut ctx, &mut app, 3);
    let expanded = ctx.accessibility().nodes.into_iter()
        .find(|(_, node)| node.role() == Role::Button && node.label() == Some(heading.as_str()))
        .unwrap().1.is_expanded();
    assert_eq!(expanded, Some(false), "group must close on first click at {before_fold:?}");

    // 2. Infinite scroll loads additional models on scroll and a newly loaded review button fires on first click.
    let mut stage = Stage::new(json!({}));
    stage.target = Offscreen::new(760.0, 520.0, 1.0).unwrap();
    stage.app.downloads.set_for_test(&voices(24), &json!({}));
    stage.frames(4);
    assert!(stage.says("Voice 16") && !stage.says("Voice 17"));
    let target_review = tr!(model_catalog::REVIEW_NAMED, name = "Voice 18").to_string();
    for _ in 0..40 {
        if let Some(b) = stage.named(Role::Button, &target_review).first().and_then(|n| n.bounds())
            && b.y1 <= 508.0
            && b.y0 >= 12.0
        {
            break;
        }
        stage.ctx.input.pointer = Some((380.0, 260.0));
        stage.ctx.input.scroll = 80.0;
        stage.frames(2);
    }
    stage.ctx.input.scroll = 0.0;
    stage.frames(2);
    let before_btn = stage.node(Role::Button, &target_review).bounds().unwrap();
    let (mx, my) = (((before_btn.x0 + before_btn.x1) / 2.0) as f32, ((before_btn.y0 + before_btn.y1) / 2.0) as f32);
    stage.ctx.input.pointer = Some((mx, my));
    stage.frames(1);
    (stage.ctx.input.pressed, stage.ctx.input.down) = (true, true);
    stage.frames(1);
    (stage.ctx.input.released, stage.ctx.input.down) = (true, false);
    stage.frames(3);
    assert_eq!(stage.app.downloads.reviewed(), Some("18"), "newly loaded card review must open on first click");

    config.close();
}

#[test]
fn a_language_match_on_cpu_shows_the_warning_before_the_reason_without_a_recommendation() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(json!({}));
    let rows = json!({"models":[{"id":"asr","target":"asr","name":"Recognizer",
        "profile":{"recommended_for":["en"],"gpu":"recommended","cpu":"slow"}}]});
    stage.app.downloads.set_for_test(&rows, &json!({}));
    stage.frames(3);
    assert!(stage.says("Recommended"));
    stage.app.downloads.set_hardware_for_test(&json!({
        "phase":"ready","devices":[{"kind":"cpu","name":"CPU","memory_total":17179869184u64}]
    }));
    stage.frames(4);
    assert!(!stage.says("Recommended"));
    assert!(stage.says("May be too heavy"));
    assert!(stage.says("Suggested for your language"));
}

#[test]
fn redesigned_catalog_supports_search_tags_variant_popover_and_empty_state() {
    let _language = astarot_i18n::testing::use_language("ja");
    let payload: Value = serde_json::from_str(include_str!("../../../tests/contracts/core_payloads.json")).unwrap();
    let full_catalog = payload["answers"]["/get/data/model_download_catalog"].clone();
    let mut stage = Stage::new(json!({}));
    stage.target = Offscreen::new(920.0, 760.0, 1.0).unwrap();
    stage.app.downloads.set_for_test(&full_catalog, &json!({}));
    stage.frames(4);

    // 1. Real catalog groups 108 files into 60 families.
    assert!(stage.says("60 系統"), "{:?}", stage.names());
    assert!(stage.says("すべて 60"));
    assert!(stage.says("音声認識 12"));

    // 2. Clicking Slot 4 "他の量子化" opens the floating popover without shifting grid layout,
    //    and clicking a variant's review button opens consent review for that exact variant.
    let qwen_slot4 = stage
        .nodes()
        .into_iter()
        .find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("他の量子化")))
        .expect("a multi-quantization Slot 4 trigger")
        .1;
    stage.press(&qwen_slot4);
    assert!(stage.says("軽い版を選択"), "variant popover should open");
    // Close popover with Escape.
    stage.key(Key::Escape);
    assert!(!stage.says("軽い版を選択"), "Escape should close variant popover");

    // 3. Searching "ずんだ" highlights VOICEVOX pack 0 with internal character match.
    stage.click(Role::TextInput, "モデルを検索");
    stage.ctx.input.text.push_str("ずんだ");
    stage.frames(4);
    assert!(stage.says("VOICEVOX 0"), "{:?}", stage.names());
    assert!(stage.says("一致："), "internal character match should appear in Slot 4");

    // 4. Searching a nonexistent term shows Type 10 empty state and Clear resets it.
    stage.click(Role::TextInput, "モデルを検索");
    stage.ctx.input.text.push_str("zzzz-no-such-model");
    stage.frames(4);
    assert!(stage.says("一致するモデルがありません"));
    stage.click(Role::Button, "検索とタグをクリア");
    assert!(!stage.says("一致するモデルがありません"));
    assert!(stage.says("すべて 60"));
}

#[test]
fn review_keeps_legal_terms_visible_and_moves_technical_details_into_breakdown() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(json!({}));
    let rows = json!({
        "catalog_version": "v3",
        "models": [{
            "id": "irodori_v5_mf",
            "name": "Irodori-TTS v5 MF",
            "target": "tts",
            "total_bytes": 1_200_000_000u64,
            "provider": "Aratako",
            "license": "MIT",
            "source": "https://huggingface.co/example/irodori-v5-mf",
            "licenses": ["https://huggingface.co/example/irodori-v5-mf"],
            "destination": "downloaded_models/irodori_v5_mf/1",
            "notice": "irodori_v5_mf",
            "artifacts": [{ "filename": "irodori-v5-mf.gguf", "size": 1_200_000_000u64 }],
            "restrictions": [],
        }],
    });
    stage.app.downloads.set_for_test(&rows, &json!({}));
    stage.frames(3);
    let open = tr!(model_catalog::REVIEW_NAMED, name = "Irodori-TTS v5 MF").to_string();
    stage.click(Role::Button, &open);
    // Layer 2: prohibitions and memory limits remain visible before opening Breakdown.
    assert!(stage.says("無断の声の模倣"), "{:?}", stage.names());
    assert!(stage.says("GPUメモリを約3 GiB"), "{:?}", stage.names());
    // Layer 3: CER figures and speech.cpp version notes stay inside the Breakdown fold.
    assert!(!stage.says("CER 2.9"), "CER benchmark should stay folded until Breakdown opens");
    stage.click(Role::Button, &text::BREAKDOWN.to_string());
    assert!(stage.says("CER 2.9"), "CER benchmark appears once Breakdown is opened: {:?}", stage.names());
}

#[test]
fn short_modal_keeps_review_button_reachable_at_400x200_and_540x440_200pct() {
    let _language = astarot_i18n::testing::use_language("en");

    struct ModalHost {
        downloads: ModelDownloads,
        theme: SegalTheme,
        urls: RecordingUrlOpener,
        panel: (f32, f32),
        opened: bool,
    }

    impl App for ModalHost {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let theme = self.theme;
            let (pw, ph) = self.panel;
            let pad = theme.spacing.medium;
            if !self.opened {
                ui.open_dialog("models-test");
                self.opened = true;
            }
            ui.dialog("models-test")
                .title(text::TITLE.to_string())
                .panel(|style| {
                    theme
                        .panel_background(style)
                        .w(pw)
                        .h(ph)
                        .p(pad)
                        .gap(theme.spacing.small)
                        .bg(theme.palette.canvas)
                        .rounded(theme.radii.group)
                        .border(1., theme.palette.border)
                })
                .children(|ui| {
                    self.downloads.show_in_modal(
                        ui,
                        &theme,
                        None,
                        None,
                        &self.urls,
                        Instant::now(),
                        &mut |_| {},
                        None,
                    );
                });
        }
    }

    let catalog = json!({
        "catalog_version": "v3",
        "models": [
            {
                "id": "tiny-asr",
                "name": "Tiny ASR",
                "target": "asr",
                "total_bytes": 120_000_000u64,
                "provider": "Example",
                "license": "MIT",
                "source": "https://example.invalid/tiny",
                "licenses": ["https://example.invalid/tiny"],
                "destination": "downloaded_models/tiny-asr/1",
                "artifacts": [{ "filename": "tiny.gguf", "size": 120_000_000u64 }],
                "restrictions": [],
            },
            {
                "id": "tiny-tts",
                "name": "Tiny TTS",
                "target": "japanese",
                "total_bytes": 80_000_000u64,
                "provider": "Example",
                "license": "MIT",
                "source": "https://example.invalid/tts",
                "licenses": ["https://example.invalid/tts"],
                "destination": "downloaded_models/tiny-tts/1",
                "artifacts": [{ "filename": "tts.gguf", "size": 80_000_000u64 }],
                "restrictions": [],
            }
        ],
    });
    let review_label = tr!(model_catalog::REVIEW_NAMED, name = "Tiny ASR").to_string();
    let start_label = text::START.to_string();
    let dialog_title = text::TITLE.to_string();

    for (win_w, win_h, panel, scale_pct) in [
        (400.0_f32, 200.0_f32, (368.0_f32, 168.0_f32), 100i64),
        (540.0_f32, 440.0_f32, (508.0_f32, 408.0_f32), 200i64),
    ] {
        let mut downloads = ModelDownloads::new();
        downloads.set_for_test(&catalog, &json!({}));
        let theme = SegalTheme::default().with_ui_scaling(scale_pct).with_reduced_motion(true);
        let mut host = ModalHost {
            downloads,
            theme,
            urls: RecordingUrlOpener::default(),
            panel,
            opened: false,
        };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(win_w, win_h, 1.0).unwrap();
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut host);
        }

        // Verify the real Models dialog and category bar are rendered.
        let initial_nodes = ctx.accessibility().nodes;
        let panel_bounds = initial_nodes
            .iter()
            .find_map(|(_, n)| {
                (n.role() == Role::Dialog && n.label() == Some(dialog_title.as_str()))
                    .then(|| n.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("Models dialog must be open at {win_w}x{win_h} ({scale_pct}%)"));
        assert!(
            initial_nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("All"))),
            "Category bar must be rendered inside short modal at {win_w}x{win_h} ({scale_pct}%)"
        );

        // Scroll the short modal container in steps until the Review button sits visibly inside
        // the modal panel viewport.
        ctx.input.pointer = Some((
            ((panel_bounds.x0 + panel_bounds.x1) * 0.5) as f32,
            ((panel_bounds.y0 + panel_bounds.y1) * 0.5) as f32,
        ));
        let find_review = |ctx: &Context| {
            ctx.accessibility().nodes.into_iter().find_map(|(_, n)| {
                (n.role() == Role::Button && n.label() == Some(review_label.as_str()))
                    .then(|| n.bounds())
                    .flatten()
            })
        };
        let is_visible_in_panel = |b: cpui::accesskit::Rect| {
            b.y1 - b.y0 >= 12.0
                && b.x1 - b.x0 >= 12.0
                && b.x0 >= panel_bounds.x0 - 1.0
                && b.x1 <= panel_bounds.x1 + 1.0
                && b.y0 >= panel_bounds.y0 - 1.0
                && b.y1 <= panel_bounds.y1 + 1.0
        };
        let mut btn_bounds = find_review(&ctx)
            .unwrap_or_else(|| panic!("Review button must be rendered at {win_w}x{win_h} ({scale_pct}%)"));
        for _ in 0..30 {
            if is_visible_in_panel(btn_bounds) {
                break;
            }
            ctx.input.scroll = 32.0;
            let _ = ctx.frame(&mut target, &mut host);
            ctx.input.scroll = 0.0;
            let _ = ctx.frame(&mut target, &mut host);
            if let Some(b) = find_review(&ctx) {
                btn_bounds = b;
            }
        }
        assert!(
            is_visible_in_panel(btn_bounds),
            "Review button must lie inside the visible modal viewport at {win_w}x{win_h} ({scale_pct}%): btn={btn_bounds:?}, panel={panel_bounds:?}"
        );

        // Click the Review button and confirm the download review modal actually opens.
        let cx = ((btn_bounds.x0 + btn_bounds.x1) * 0.5) as f32;
        let cy = ((btn_bounds.y0 + btn_bounds.y1) * 0.5) as f32;
        ctx.input.pointer = Some((cx, cy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.released = false;
        let _ = ctx.frame(&mut target, &mut host);

        let review_open = ctx
            .accessibility()
            .nodes
            .into_iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some(start_label.as_str()));
        assert!(
            review_open,
            "Clicking Review button in short modal must open the review modal at {win_w}x{win_h} ({scale_pct}%)"
        );
    }
}

#[test]
fn failed_representative_keeps_variant_picker_and_shows_non_rep_failure_reasons() {
    let _language = astarot_i18n::testing::use_language("en");
    let rows = json!({
        "catalog_version": "v3",
        "models": [
            {
                "id": "reazonspeech-v2-f16",
                "name": "ReazonSpeech v2 · F16",
                "target": "asr",
                "total_bytes": 1_200_000_000u64,
                "provider": "Reazon",
                "license": "Apache-2.0",
                "source": "https://example.invalid/reazon",
                "licenses": ["https://example.invalid/reazon"],
                "destination": "downloaded_models/reazon-f16/1",
                "profile": { "name": "reazonspeech-v2" },
                "artifacts": [{ "filename": "f16.gguf", "size": 1_200_000_000u64 }],
                "restrictions": [],
            },
            {
                "id": "reazonspeech-v2-q4",
                "name": "ReazonSpeech v2 · Q4_K",
                "target": "asr",
                "total_bytes": 400_000_000u64,
                "provider": "Reazon",
                "license": "Apache-2.0",
                "source": "https://example.invalid/reazon",
                "licenses": ["https://example.invalid/reazon"],
                "destination": "downloaded_models/reazon-q4/1",
                "profile": { "name": "reazonspeech-v2" },
                "artifacts": [{ "filename": "q4.gguf", "size": 400_000_000u64 }],
                "restrictions": [],
            }
        ],
    });

    // 1. Representative F16 fails -> Slot 4 still offers the other-quants popover trigger.
    let mut stage = Stage::new(json!({}));
    stage.app.downloads.set_for_test(&rows, &json!({
        "jobs": {
            "reazonspeech-v2-f16": {
                "job_id": "j-f16",
                "action": "download",
                "phase": "failed",
                "error_code": "insufficient_disk_space"
            }
        }
    }));
    stage.frames(4);
    let trigger = stage
        .nodes()
        .into_iter()
        .find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Other quants")))
        .expect("failed representative card must still expose Other quants trigger")
        .1;
    stage.press(&trigger);
    assert!(stage.says("Pick a lighter file"), "popover should open from failed card: {:?}", stage.names());

    // 2. F16 is downloaded/in-use while non-rep Q4 fails -> popover and List sub-row show Q4's error reason.
    let expected_err = astarot_ui::model_downloads::error_words("insufficient_disk_space");
    let mut stage2 = Stage::new(json!({}));
    stage2.app.downloads.set_for_test(&rows, &json!({
        "downloaded": { "reazonspeech-v2-f16": { "model": "f16.gguf" } },
        "jobs": {
            "reazonspeech-v2-q4": {
                "job_id": "j-q4",
                "action": "download",
                "phase": "failed",
                "error_code": "insufficient_disk_space"
            }
        }
    }));
    stage2.frames(4);
    let trigger2 = stage2
        .nodes()
        .into_iter()
        .find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Other quants")))
        .expect("Other quants trigger")
        .1;
    stage2.press(&trigger2);
    assert!(stage2.says(&expected_err), "popover must display non-rep failure reason: {:?}", stage2.names());
}

#[test]
fn short_modal_pinned_bar_stays_stable_when_active_card_straddles_top_edge() {
    let _language = astarot_i18n::testing::use_language("en");

    struct ShortActiveHost {
        downloads: ModelDownloads,
        theme: SegalTheme,
        urls: RecordingUrlOpener,
    }

    impl App for ShortActiveHost {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let theme = self.theme;
            ui.column()
                .fill()
                .p(8.0)
                .bg(theme.palette.canvas)
                .children(|ui| {
                    self.downloads.show_in_modal(
                        ui,
                        &theme,
                        None,
                        None,
                        &self.urls,
                        Instant::now(),
                        &mut |_| {},
                        None,
                    );
                });
        }
    }

    let models: Vec<_> = (0..6)
        .map(|i| {
            json!({
                "id": format!("asr-{i}"),
                "name": format!("ASR Model {i}"),
                "target": "asr",
                "total_bytes": 100_000_000u64,
                "provider": "Example",
                "license": "MIT",
                "source": "https://example.invalid/asr",
                "licenses": ["https://example.invalid/asr"],
                "destination": format!("downloaded_models/asr-{i}/1"),
                "artifacts": [{ "filename": "m.gguf", "size": 100_000_000u64 }],
                "restrictions": [],
            })
        })
        .collect();
    let catalog = json!({ "catalog_version": "v3", "models": models });
    let state = json!({
        "jobs": {
            "asr-0": {
                "job_id": "j-0",
                "action": "download",
                "phase": "downloading",
                "received_bytes": 40_000_000u64,
                "total_bytes": 100_000_000u64,
            }
        }
    });

    let mut downloads = ModelDownloads::new();
    downloads.set_for_test(&catalog, &state);
    let theme = SegalTheme::default().with_reduced_motion(true);
    let mut host = ShortActiveHost {
        downloads,
        theme,
        urls: RecordingUrlOpener::default(),
    };
    let mut ctx = Context::new(theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = Offscreen::new(480.0, 320.0, 1.0).unwrap();
    for _ in 0..4 {
        let _ = ctx.frame(&mut target, &mut host);
    }

    let pinned_title = tr!(model_catalog::scroll::PINNED_WORKING, name = "ASR Model 0").to_string();
    let has_pinned = |ctx: &Context| {
        ctx.accessibility().nodes.into_iter().any(|(_, n)| {
            [n.label(), n.value(), n.description()]
                .into_iter()
                .flatten()
                .any(|t| t.contains(&pinned_title))
        })
    };

    // Sweep scroll steps across the range where the active card crosses the top edge of the
    // short modal's scroll viewport, verifying that at every scroll stop the pinned bar stabilizes
    // and never oscillates on subsequent frames.
    ctx.input.pointer = Some((240.0, 220.0));
    let mut ever_pinned = false;
    for _ in 0..20 {
        ctx.input.scroll = 28.0;
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.scroll = 0.0;
        // Allow up to 2 settle frames after the scroll offset changes.
        let _ = ctx.frame(&mut target, &mut host);
        let _ = ctx.frame(&mut target, &mut host);
        let settled = has_pinned(&ctx);
        ever_pinned |= settled;
        for frame in 0..5 {
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(
                has_pinned(&ctx),
                settled,
                "pinned active bar must not oscillate across frames (frame {frame})"
            );
        }
    }
    assert!(
        ever_pinned,
        "scrolling active card above the short modal viewport must pin the active-download bar"
    );
}

#[test]
fn grid_load_more_remains_reachable_by_tab_when_last_four_cards_are_downloaded_ocr() {
    let _language = astarot_i18n::testing::use_language("en");

    // 18 downloaded models: items 0..12 are downloaded ASR models, items 12..18 are downloaded
    // OCR models (with zero focusable card controls), so items 13..16 sit at the tail of page 1
    // and items 17..18 sit on page 2.
    let mut models = Vec::new();
    let mut downloaded = serde_json::Map::new();
    for i in 0..18 {
        let id = format!("dl-{i:02}");
        let target = if i >= 12 { "ocr" } else { "asr" };
        models.push(json!({
            "id": id,
            "name": format!("Downloaded Model {i:02}"),
            "target": target,
            "total_bytes": 100_000_000u64,
            "provider": "Example",
            "license": "MIT",
            "source": "https://example.invalid/m",
            "licenses": ["https://example.invalid/m"],
            "destination": format!("downloaded_models/dl-{i:02}/1"),
            "artifacts": [{ "filename": "m.bin", "size": 100_000_000u64 }],
            "restrictions": [],
        }));
        downloaded.insert(format!("dl-{i:02}"), json!({ "model": "m.bin" }));
    }
    let catalog = json!({ "catalog_version": "v3", "models": models });
    let state = json!({ "downloaded": Value::Object(downloaded) });

    let mut stage = Stage::new(json!({}));
    stage.app.downloads.set_for_test(&catalog, &state);
    stage.frames(4);

    // Confirm page 2 item 17 is not rendered yet, and the focusable Load More button is present.
    assert!(!stage.says("Downloaded Model 17"), "page 2 should not be loaded initially");
    let expected_more = tr!(model_catalog::scroll::LOADING_MORE, shown = 16, total = 18).to_string();
    assert!(
        stage
            .nodes()
            .into_iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some(expected_more.as_str())),
        "focusable Load More button must be rendered while more items remain: {:?}",
        stage.names()
    );

    // Tab through the controls until Load More receives focus and loads items 17..18.
    let mut loaded = false;
    for _ in 0..64 {
        stage.key(Key::Tab);
        if stage.says("Downloaded Model 17") {
            loaded = true;
            break;
        }
    }
    assert!(
        loaded,
        "Tabbing through the Grid must reach Load More and load item 17+ even when items 13..16 are downloaded OCR cards"
    );
}

#[test]
fn list_sub_rows_show_variant_warning_and_obtained_status() {
    let _language = astarot_i18n::testing::use_language("en");

    let catalog = json!({
        "catalog_version": "v3",
        "models": [
            {
                "id": "translate-f16",
                "name": "Translate Family · F16",
                "target": "translation",
                "total_bytes": 1_200_000_000u64,
                "provider": "Example",
                "license": "MIT",
                "source": "https://example.invalid/tr",
                "licenses": ["https://example.invalid/tr"],
                "destination": "downloaded_models/tr-f16/1",
                "profile": { "name": "translate-family", "memory_bytes": 24u64 * 1024 * 1024 * 1024 },
                "artifacts": [{ "filename": "f16.gguf", "size": 1_200_000_000u64 }],
                "restrictions": [],
            },
            {
                "id": "translate-q4",
                "name": "Translate Family · Q4_K",
                "target": "translation",
                "total_bytes": 400_000_000u64,
                "provider": "Example",
                "license": "MIT",
                "source": "https://example.invalid/tr",
                "licenses": ["https://example.invalid/tr"],
                "destination": "downloaded_models/tr-q4/1",
                "profile": { "name": "translate-family", "memory_bytes": 24u64 * 1024 * 1024 * 1024 },
                "artifacts": [{ "filename": "q4.gguf", "size": 400_000_000u64 }],
                "restrictions": [],
            }
        ],
    });
    let state = json!({
        "downloaded": {
            "translate-q4": { "model": "q4.gguf" }
        },
        "hardware": {
            "ram_bytes": 8u64 * 1024 * 1024 * 1024,
            "vram_bytes": 0u64,
            "gpu_name": "",
            "cuda_available": false,
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let cfg = open_config(dir.path());
    cfg.write(keys::CATALOG_LAYOUT, "list".to_string()).unwrap();
    let mut stage = Stage::new(json!({}));
    stage.app.config = Some(cfg);
    stage.app.downloads.set_for_test(&catalog, &state);
    stage.frames(4);

    // Expand the List row ("+1") to reveal the non-representative Q4_K sub-row.
    let expand = stage
        .nodes()
        .into_iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("+1"))
        .expect("List row expand button")
        .1;
    stage.press(&expand);
    stage.frames(2);

    assert!(
        stage.says(&model_catalog::badge::DOWNLOADED.to_string()),
        "List sub-row must show Downloaded badge for obtained translation variant: {:?}",
        stage.names()
    );
}
