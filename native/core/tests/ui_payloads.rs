//! What the core answers the reads whose answers the UI checks at its boundary
//! (`src-ui/logics/ipc/codecs/`, #1334), for the UI's contract tests.
//!
//! The UI checks the shape of these answers by hand-written decoders (decided as ★7 (a)). This
//! test writes the core's own answers, on a fresh configuration, to
//! `src-ui/logics/ipc/codecs/core_payloads.json`, and fails when the committed file differs, so a
//! change to one of these answers shows up in the UI's contract test as well:
//!
//! ```sh
//! VRCT_UI_PAYLOADS_WRITE=1 cargo test --manifest-path native/core/Cargo.toml --test ui_payloads
//! ```
//!
//! The answers are those of a fixed environment, so that the file is the same on every PC: the
//! paths begin with placeholders, and the platform is Windows, where most users are.

mod common;

use std::path::Path;
use std::sync::Arc;

use astarot_core::config::{Config, Platform};
use astarot_core::controller::{Core, Services};
use serde_json::{Map, Value, json};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src-ui/logics/ipc/codecs/core_payloads.json");

/// The reads, and the writes whose answers have the same shape, that the UI decodes.
pub const ENDPOINTS: &[&str] = &[
    "/get/data/model_download_catalog",
    "/get/data/vc_runtime_catalog",
    "/get/data/voice_settings",
    "/get/data/speech_server_settings",
    "/get/data/direct_voice_state",
    "/get/data/realtime_asr_settings",
    "/get/data/feature_readiness",
    "/get/data/io_flow",
    "/get/data/selected_tab_no",
    "/get/data/selected_your_languages",
    "/get/data/selected_target_languages",
    "/get/data/selected_translation_engines",
    "/get/data/selectable_translation_engines",
    "/get/data/selectable_language_list",
    "/get/data/vr_panel_layout",
];

/// The requests the UI decodes the answer of, with what the UI sends them.
pub const REQUESTS: &[(&str, &str)] = &[
    // A typed message without text: the core answers at once, in the shape of every message it
    // sends for the conversation log.
    ("/run/send_message_box", r#"{ "id": "<id>", "message": "" }"#),
    // It changes the languages, so it comes after every read of them.
    ("/run/swap_your_language_and_target_language", "null"),
];

/// The answer as it is on every PC: a path under the test's folder has the folder as `<state>`
/// and `/` between its parts, an observation number (a count of the core's reads, so it depends on
/// what was read before) is `<observation>`, and the VR panel's tooltip epoch (a random number
/// drawn when its engine is made) is 0.
fn portable(value: Value, dir: &str) -> Value {
    match value {
        Value::String(text) if text.contains(dir) => json!(text.replace(dir, "<state>").replace('\\', "/")),
        Value::Array(items) => Value::Array(items.into_iter().map(|item| portable(item, dir)).collect()),
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, item)| {
                    let item = match key.as_str() {
                        "observation_id" => json!("<observation>"),
                        "tooltip_epoch" => json!(0),
                        _ => portable(item, dir),
                    };
                    (key, item)
                })
                .collect(),
        ),
        other => other,
    }
}

fn payloads() -> Value {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::open_with(common::environment(dir.path(), Platform::Windows), astarot_core::config::secrets::MemoryStore::new());
    struct Quiet;
    impl astarot_core::dispatch::Output for Quiet {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }
    // Offer one build so the fixture exercises both an offered role and roles without a row.
    let voice = common::fake_voice::FakeVoice::new();
    voice.set_runtime(astarot_voice_conversion::runtime::llamacpp_runtime(astarot_voice_conversion::runtime::Target::Windows));
    let services = Services::default().with(|s| s.voice = voice.platform());
    let core = Core::new(config, Arc::new(astarot_core::log::Log::disabled()), Arc::new(Quiet), services);
    let routes = astarot_core::controller::routes(&core);
    let folder = dir.path().to_string_lossy().into_owned();
    let mut answers = Map::new();
    let asked = ENDPOINTS.iter().map(|endpoint| (*endpoint, Value::Null))
        .chain(REQUESTS.iter().map(|(endpoint, data)| (*endpoint, serde_json::from_str(data).unwrap())));
    for (endpoint, data) in asked {
        let route = routes.get(endpoint).unwrap_or_else(|| panic!("the core has no route {endpoint}"));
        let reply = (route.handler)(&data);
        assert_eq!(reply.status, 200, "{endpoint} answers 200 on a fresh configuration");
        answers.insert(endpoint.to_string(), portable(reply.result, &folder));
    }
    json!({
        "_comment": "Written by native/core/tests/ui_payloads.rs from the core; the UI's codecs are tested against it (contract.test.ts). Do not edit by hand.",
        "answers": answers,
    })
}

#[test]
fn the_committed_answers_are_the_core_s() {
    let text = serde_json::to_string_pretty(&payloads()).unwrap() + "\n";
    let path = Path::new(FILE);
    if std::env::var_os("VRCT_UI_PAYLOADS_WRITE").is_some() {
        std::fs::write(path, &text).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
    assert!(
        committed == text,
        "src-ui/logics/ipc/codecs/core_payloads.json is not the core's; run \
         `VRCT_UI_PAYLOADS_WRITE=1 cargo test --test ui_payloads` in native/core"
    );
}
