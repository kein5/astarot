//! The message pipeline through the IPC surface: `/run/send_message_box` end to end to the
//! chatbox (a UDP socket on 127.0.0.2), the WebSocket clients and the conversation log, with
//! translation off and on, a failing provider, readings, and the recognised text the other
//! areas hand over (`Core::deliver_transcription`). The behaviours are those of
//! [`src-python/test/test_controller_message_pipeline.py`] and [`test_message_snapshot_and_sinks.py`].
//!
//! [`src-python/test/test_controller_message_pipeline.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_controller_message_pipeline.py
//! [`test_message_snapshot_and_sinks.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_message_snapshot_and_sinks.py

mod common;

use common::net::{eventually, free_port, read_text, websocket};
use common::{error_code, Setup, Ui};
use serde_json::{json, Value};
use std::net::UdpSocket;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use astarot_adapters::osc::{decode_packet, OscArg};
use astarot_core::controller::messages::{OverlayLog, OverlayMessage, Recognized, Source, SpeechStage, SpokenMessage};
use astarot_core::controller::translation::{LocalError, LocalSetup, LocalTranslation};
use astarot_core::controller::Services;
use astarot_core::plugin::{Candidate, Refusal};
use astarot_translation::fake::FakeProviders;
use astarot_translation::http;
use astarot_translation::providers::Endpoints;
use astarot_translation::transliteration::{Morpheme, Tokenizer, Unavailable};

const VRCHAT: &str = "127.0.0.2";

/// Readings for the few texts the tests send.
struct Dictionary;

impl Tokenizer for Dictionary {
    fn tokenize(&self, text: &str) -> Result<Vec<Morpheme>, Unavailable> {
        let m = |s: &str, r: &str, p: &str| Morpheme { surface: s.into(), reading: r.into(), part_of_speech: p.into() };
        Ok(match text {
            "日本語です" => vec![m("日本語", "ニホンゴ", "名詞"), m("です", "デス", "助動詞")],
            other => vec![m(other, other, "名詞")],
        })
    }
}

/// A local model that is never there.
struct NoModel;

impl LocalTranslation for NoModel {
    fn load(&self, _setup: &LocalSetup) -> Result<(), LocalError> {
        Err(LocalError::Missing)
    }
    fn loaded(&self) -> Option<LocalSetup> {
        None
    }
    fn translate(&self, _: &str, _: &str, _: &str) -> Result<String, LocalError> {
        Err(LocalError::Failed)
    }
}

struct Run {
    ui: Ui,
    fake: FakeProviders,
    osc: common::fake_osc::Opened,
    chatbox: UdpSocket,
    websocket_port: u16,
    clipboard: Arc<Mutex<Vec<String>>>,
}

fn deepl_key() -> String {
    format!("{}:fx", "d".repeat(36))
}

fn start(saved: Value, tokenizer: Option<Arc<dyn Tokenizer>>) -> Run {
    start_in(saved, tokenizer, None)
}

/// `dir` holds the settings and the app's folder (`app/`); a fresh one when `None`.
fn start_in(saved: Value, tokenizer: Option<Arc<dyn Tokenizer>>, dir: Option<std::path::PathBuf>) -> Run {
    start_route(saved, tokenizer, dir, None)
}

/// The user has turned "Send message to VRChat" on, unless `saved` says otherwise: these tests are
/// about what is sent then. [`start_as_saved`] leaves the switch as a new install has it.
fn start_route(mut saved: Value, tokenizer: Option<Arc<dyn Tokenizer>>, dir: Option<std::path::PathBuf>, planned: Option<bool>) -> Run {
    saved.as_object_mut().unwrap().entry("SEND_MESSAGE_TO_VRC").or_insert(json!(true));
    start_as_saved(saved, tokenizer, dir, planned)
}

/// As [`start_route`], with nothing added to `saved` about sending to the chatbox.
fn start_as_saved(saved: Value, tokenizer: Option<Arc<dyn Tokenizer>>, dir: Option<std::path::PathBuf>, planned: Option<bool>) -> Run {
    let fake = FakeProviders::start();
    fake.key("/deepl-free", &deepl_key());
    let chatbox = UdpSocket::bind((VRCHAT, 0)).unwrap();
    let websocket_port = free_port();
    let mut saved = saved;
    let object = saved.as_object_mut().unwrap();
    object.insert("OSC_IP_ADDRESS".into(), json!(VRCHAT));
    object.insert("OSC_PORT".into(), json!(chatbox.local_addr().unwrap().port()));
    object.insert("WEBSOCKET_SERVER".into(), json!(true));
    object.insert("WEBSOCKET_PORT".into(), json!(websocket_port));
    object.entry("AUTH_KEYS").or_insert(json!({ "DeepL_API": deepl_key() }));
    let clipboard = Arc::new(Mutex::new(Vec::new()));
    let copied = Arc::clone(&clipboard);
    let (factory, osc) = common::fake_osc::factory(false);
    let mut services = Services::default().with(|s| {
        if let Some(planned) = planned { s.transcription.caption_plan = planned; }
        s.adapters.osc = factory;
        s.translation.transport = http::loopback_only();
        s.translation.endpoints = Endpoints::all_at(&fake.url());
        s.translation.local = Arc::new(|_| Arc::new(NoModel) as Arc<dyn LocalTranslation>);
        s.messages.clipboard = Arc::new(move |text| {
            copied.lock().unwrap().push(text.to_string());
            true
        });
        s.secret_store = common::shared_vault().system_source();
    });
    if let Some(tokenizer) = tokenizer {
        services.messages.transliteration = Arc::new(move |_| Arc::clone(&tokenizer));
    }
    let ui = Ui::with(Setup { saved: Some(saved), services, dir, ..Setup::default() });
    ui.ready();
    Run { ui, fake, osc, chatbox, websocket_port, clipboard }
}

impl Run {
    /// The next chatbox text VRChat receives.
    fn chatbox_text(&self, wait: Duration) -> Option<String> {
        self.chatbox.set_read_timeout(Some(wait)).unwrap();
        let mut buffer = [0u8; 4096];
        loop {
            let (size, _) = self.chatbox.recv_from(&mut buffer).ok()?;
            for message in decode_packet(&buffer[..size]).unwrap() {
                if let ("/chatbox/input", Some(OscArg::String(text))) = (message.address.as_str(), message.args.first()) {
                    return Some(text.clone());
                }
            }
        }
    }

    fn chat(&self, id: &str, text: &str) -> Value {
        self.ui.ok("/run/send_message_box", Some(json!({ "id": id, "message": text })))
    }

    /// Turns translation on through DeepL (the local model is not there).
    fn translate_with_deepl(&self) {
        let mut engines = self.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!("DeepL_API");
        self.ui.ok("/set/data/selected_translation_engines", Some(engines));
        assert_eq!(self.ui.ok("/set/enable/translation", None), true);
    }

    fn logs(&self) -> Vec<(String, String)> {
        self.ui.flush_log();
        let mut found = Vec::new();
        for entry in std::fs::read_dir(self.ui.dir.join("logs")).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            found.push((name, std::fs::read_to_string(entry.path()).unwrap_or_default()));
        }
        found
    }

    fn conversation_log(&self) -> String {
        self.logs().into_iter().filter(|(name, _)| name.starts_with("20")).map(|(_, text)| text).collect()
    }

    fn process_log(&self) -> String {
        self.logs().into_iter().filter(|(name, _)| name == "process.log").map(|(_, text)| text).collect()
    }
}

// CT-30 (docs/spec/contracts.md): the text goes to the conversation log and not to the diagnostic log.
#[test]
fn a_typed_message_reaches_the_chatbox_websocket_and_log_untranslated() {
    let run = start(json!({ "LOGGER_FEATURE": true }), None);
    let (status, stream) = websocket("127.0.0.1", run.websocket_port, Some("test-token"));
    assert_eq!(status, 101);
    let mut stream = stream.unwrap();

    let result = run.chat("m-1", "こんにちは");
    assert_eq!(
        result,
        json!({ "id": "m-1", "original": { "message": "こんにちは", "transliteration": [] }, "translations": [], "desktop_caption": false })
    );
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    let frame: Value = serde_json::from_str(&read_text(&mut stream, Duration::from_secs(5)).unwrap()).unwrap();
    assert_eq!(frame["type"], "CHAT");
    assert_eq!(frame["message"], "こんにちは");
    assert_eq!(frame["translation"], json!([]));
    assert_eq!(frame["src_languages"]["1"]["language"], "Japanese");
    // No voices told apart (#1035): an empty list, and no names unless the user chose them.
    assert_eq!(frame["speakers"], json!([]));
    assert!(frame.get("speaker_names").is_none(), "{frame}");
    assert!(run.conversation_log().contains(" - log - INFO - [CHAT] こんにちは\n"), "{}", run.conversation_log());
    // The diagnostic log has neither the text nor anything of it.
    assert!(!run.process_log().contains("こんにちは"));

    // An empty message goes nowhere.
    let empty = run.chat("m-2", "");
    assert_eq!(empty["translations"], json!([]));
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    // A request without the message answers 500, as Python's KeyError did.
    assert_eq!(run.ui.request("/run/send_message_box", Some(json!({ "id": "x" })))["status"], 500);
    run.ui.stop();
}

#[test]
fn a_translated_message_follows_the_format_and_the_only_translated_switch() {
    let run = start(json!({}), None);
    run.translate_with_deepl();
    let result = run.chat("m-1", "こんにちは");
    assert_eq!(result["translations"], json!([{ "message": "deepl-free:EN-US:こんにちは", "transliteration": [] }]));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは\ndeepl-free:EN-US:こんにちは"));
    let sent = run.fake.seen_under("/deepl-free/v2/translate").pop().unwrap();
    assert_eq!((sent.body["source_lang"].as_str(), sent.body["target_lang"].as_str()), (Some("JA"), Some("EN-US")));

    run.ui.ok("/set/enable/send_only_translated_messages", None);
    run.chat("m-2", "さようなら");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("deepl-free:EN-US:さようなら"));

    // VRChat off: no chatbox, and the result says why.
    run.ui.ok("/set/disable/send_message_to_vrc", None);
    let result = run.chat("m-3", "またね");
    assert_eq!(result["delivery_reason"], "vrchat_off");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    assert!(!run.process_log().contains("deepl-free:EN-US"), "a translation reached the log");
    run.ui.stop();
}

// CT-18 (docs/spec/contracts.md): settings that say nothing about sending to VRChat send nothing
// there: typed chat, the lines the recognition areas hand over and the typing indicator all wait
// for the user's switch.
#[test]
fn a_new_install_sends_nothing_to_the_chatbox_until_sending_is_turned_on() {
    let run = start_as_saved(json!({}), None, None, None);
    let core = run.ui.backend.core().clone();
    let heard = |text: &str| Recognized { text: text.into(), language: Some("Japanese".into()), ..Recognized::default() };
    assert_eq!(run.ui.ok("/get/data/send_message_to_vrc", None), false);
    // The routes under the switch are on, as a new install has them: the switch alone holds.
    let routes = run.ui.ok("/get/data/route_switches", None);
    assert_eq!(routes["chat_chatbox"], json!({ "on": true, "translate": true }));
    assert_eq!(routes["mic_chatbox"], json!({ "on": true, "translate": true }));

    assert_eq!(run.ui.ok("/run/typing_message_box", None), true);
    assert_eq!(run.chat("m-1", "first")["delivery_reason"], "vrchat_off");
    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("spoken"), None);
    assert_eq!(run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message")["result"]["delivery_reason"], "vrchat_off");
    // The flow view says the same of both.
    let flow = run.ui.ok("/get/data/io_flow", None);
    for side in ["chat", "voice"] {
        let chatbox = flow[side]["outputs"].as_array().unwrap().iter().find(|o| o["id"] == "chatbox").cloned().unwrap();
        assert_eq!(chatbox, json!({ "id": "chatbox", "on": false, "reason": "vrchat_off" }), "{side}");
    }

    // The user turns it on. The first thing VRChat's chatbox gets is the message typed after that:
    // nothing before it went out, the typing indicator included.
    assert_eq!(run.ui.ok("/set/enable/send_message_to_vrc", None), true);
    let result = run.chat("m-2", "second");
    assert!(result.get("delivery_reason").is_none(), "{result}");
    run.chatbox.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut buffer = [0u8; 4096];
    let first = loop {
        let (size, _) = run.chatbox.recv_from(&mut buffer).unwrap();
        if let Some(message) = decode_packet(&buffer[..size]).unwrap().into_iter().find(|m| m.address.starts_with("/chatbox/")) {
            break message;
        }
    };
    assert_eq!((first.address.as_str(), first.args.first()), ("/chatbox/input", Some(&OscArg::String("second".into()))));
    run.ui.stop();
}

#[test]
fn the_official_apis_translate_a_message_with_the_users_keys() {
    let run = start(json!({}), None);
    let google = format!("AIza{}", "k".repeat(35));
    run.fake.key("/google-cloud", &google).key("/papago", "client-1:secret-1");
    let use_engine = |engine: &str| {
        let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!(engine);
        assert_eq!(run.ui.ok("/set/data/selected_translation_engines", Some(engines))["1"], engine);
    };

    assert_eq!(run.ui.ok("/set/data/google_cloud_auth_key", Some(json!(google))), json!(google));
    use_engine("Google_Cloud_API");
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let result = run.chat("m-1", "こんにちは");
    assert_eq!(result["translations"], json!([{ "message": "google-cloud:en:こんにちは", "transliteration": [] }]));
    let sent = run.fake.seen_under("/google-cloud/language/translate/v2").pop().unwrap();
    assert_eq!((sent.body["source"].as_str(), sent.body["format"].as_str()), (Some("ja"), Some("text")));

    assert_eq!(run.ui.ok("/set/data/papago_client_id", Some(json!("client-1"))), "client-1");
    assert_eq!(run.ui.ok("/set/data/papago_auth_key", Some(json!("secret-1"))), "secret-1");
    use_engine("Papago_API");
    let result = run.chat("m-2", "こんにちは");
    assert_eq!(result["translations"], json!([{ "message": "papago:en:こんにちは", "transliteration": [] }]));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは\ngoogle-cloud:en:こんにちは"));

    // Decision 58: Papago does not translate Japanese to German directly and there is no local
    // model. The original goes out, and the log says so once with the engine's name.
    let mut targets = run.ui.ok("/get/data/selected_target_languages", None);
    targets["1"]["1"]["language"] = json!("German");
    targets["1"]["1"]["country"] = json!("Germany");
    assert_eq!(run.ui.ok("/set/data/selected_target_languages", Some(targets))["1"]["1"]["language"], "German");
    let result = run.chat("m-3", "こんにちは");
    assert_eq!(result["translations"][0]["message"], "こんにちは");
    let log = run.process_log();
    let lines: Vec<&str> = log.lines().filter(|l| l.contains("the engine lacks the language pair and the local model failed")).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("\"provider\":\"Papago_API\""), "{}", lines[0]);
    assert!(!log.contains(&google) && !log.contains("secret-1") && !log.contains("こんにちは"), "the log has a key or text");
    run.ui.stop();
}

#[test]
fn a_failing_provider_falls_back_reports_and_sends_the_original() {
    let run = start(json!({}), None);
    run.translate_with_deepl();
    run.fake.fail("/deepl-free", 503);
    let before = run.fake.seen_under("/deepl-free/v2/translate").len();
    let mark = run.ui.send("/run/send_message_box", Some(json!({ "id": "m-1", "message": "こんにちは" })));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(answer["result"]["translations"][0]["message"], "こんにちは", "the original stands in");
    let engines = run.ui.wait_endpoint(mark, "/run/selected_translation_engines");
    assert_eq!(engines["result"]["1"], "CTranslate2");
    let error = run.ui.wait_endpoint(mark, "/run/error_translation_engine");
    assert_eq!((error["status"].as_u64(), error_code(&error)), (Some(400), "TRANSLATION_ENGINE_LIMIT"));
    // One retry, then the local model, which is not there.
    assert_eq!(run.fake.seen_under("/deepl-free/v2/translate").len() - before, 2);
    // Decision 58: the failure (its retry included) is logged once with the provider's name,
    // and never the text.
    let log = run.process_log();
    let failures: Vec<&str> = log.lines().filter(|l| l.contains("Translation: the provider failed")).collect();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures.iter().all(|l| l.contains("\"provider\":\"DeepL_API\"")), "{failures:?}");
    assert!(!log.contains("こんにちは"), "the text reached the log");
    run.ui.stop();
}

#[test]
fn readings_are_added_for_japanese_and_left_out_without_a_dictionary() {
    let run = start(
        json!({ "CONVERT_MESSAGE_TO_HIRAGANA": true, "CONVERT_MESSAGE_TO_ROMAJI": true }),
        Some(Arc::new(Dictionary)),
    );
    let result = run.chat("m-1", "日本語です");
    assert_eq!(
        result["original"]["transliteration"],
        json!([
            { "orig": "日本語", "hira": "にほんご", "hepburn": "nihongo" },
            { "orig": "です", "hira": "です", "hepburn": "desu" },
        ])
    );
    run.ui.stop();

    let run = start(json!({ "CONVERT_MESSAGE_TO_HIRAGANA": true }), None);
    let result = run.chat("m-1", "日本語です");
    assert_eq!(result["original"]["transliteration"], json!([]));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("日本語です"), "the message still goes out");
    assert!(run.process_log().contains("Transliteration: no dictionary (no dictionary at "));
    run.ui.stop();
}

#[test]
fn a_damaged_dictionary_beside_the_app_leaves_the_readings_out() {
    let dir = tempfile::tempdir().unwrap();
    let shipped = dir.path().join("app/_internal").join(astarot_core::controller::messages::READINGS_DICTIONARY);
    std::fs::create_dir_all(shipped.parent().unwrap()).unwrap();
    std::fs::write(&shipped, b"cut off").unwrap();
    let run = start_in(json!({ "CONVERT_MESSAGE_TO_ROMAJI": true }), None, Some(dir.path().to_path_buf()));
    let result = run.chat("m-1", "日本語です");
    assert_eq!(result["original"]["transliteration"], json!([]));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("日本語です"), "the message still goes out");
    let result = run.chat("m-2", "東京");
    assert_eq!(result["original"]["transliteration"], json!([]));
    let log = run.process_log();
    assert_eq!(log.matches("Transliteration: no dictionary (cannot read ").count(), 1, "noted once");
    assert!(!log.contains("日本語です") && !log.contains("東京"), "no text in the log");
    run.ui.stop();
}

#[test]
fn recognised_speech_is_filtered_deduplicated_and_pushed() {
    let run = start(json!({ "MIC_WORD_FILTER": ["spam"], "ENABLE_CLIPBOARD": true }), None);
    let core = run.ui.backend.core().clone();
    let heard =
        |text: &str| Recognized { text: text.into(), language: Some("Japanese".into()), ..Recognized::default() };

    // The microphone is off: nothing goes out.
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("こんにちは"), None);
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty());
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());

    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("おはよう"), None);
    let pushed = run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message");
    assert_eq!(
        pushed["result"],
        json!({ "original": { "message": "おはよう", "transliteration": [] }, "translations": [], "desktop_caption": false })
    );
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("おはよう"));
    assert_eq!(run.clipboard.lock().unwrap().as_slice(), ["おはよう"]);
    // The same text again is a repeat.
    core.deliver_transcription(Source::Mic, heard("おはよう"), None);
    assert_eq!(run.ui.on(mark, "/run/transcription_send_mic_message").len(), 1);
    // The word filter stops a message and says so.
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("this is SPAM"), None);
    assert_eq!(
        run.ui.wait_endpoint(mark, "/run/word_filter")["result"],
        json!({ "message": "Detected by word filter: this is SPAM", "source": "mic", "id": null, "text": "this is SPAM" })
    );
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty());

    // OCR reads the other party: never to the chatbox, marked as OCR.
    core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    let read =
        Recognized { text: "hello".into(), language: None, id: Some("transcription-ocr-7".into()), ..Recognized::default() };
    assert!(core.deliver_transcription(Source::Ocr, read, None));
    let pushed = run.ui.wait_endpoint(mark, "/run/transcription_ocr_message");
    assert_eq!(pushed["result"]["id"], "transcription-ocr-7");
    assert_eq!(pushed["result"]["source"], "ocr");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    // The word filter says which input it took a line from.
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Ocr, heard("more spam"), None);
    assert_eq!(run.ui.wait_endpoint(mark, "/run/word_filter")["result"]["source"], "ocr");

    // Speech from the speaker reaches the chatbox only when the user asked for it.
    core.config().set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Speaker, heard("やあ"), None);
    run.ui.wait_endpoint(mark, "/run/transcription_receive_speaker_message");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    // A guard that says no stops the publication.
    let mark = run.ui.lines().len();
    let stopped: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
    assert!(!core.deliver_transcription(Source::Speaker, heard("べつの"), Some(stopped)));
    assert!(run.ui.on(mark, "/run/transcription_receive_speaker_message").is_empty());
    run.ui.stop();
}

const TRANSLATE: &str = "/deepl-free/v2/translate";

/// What process.log says when the chatbox order skips a message (RR-10, #1999).
const SKIPPED_FOR_ORDER: &str = "Chatbox: not sent because a later message went out first";

/// Holds the translation of `text` until the returned sender sends or is dropped, for at most
/// 5 s: the message keeps its place in the chatbox order meanwhile.
fn hold_translation(fake: &FakeProviders, text: &'static str) -> Sender<()> {
    let (release, held) = channel::<()>();
    let held = Mutex::new(held);
    fake.reply(move |_, _, source| {
        if source == text {
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(5));
        }
        None
    });
    release
}

fn heard(text: &str, language: &str) -> Recognized {
    Recognized { text: text.into(), language: Some(language.into()), ..Recognized::default() }
}

#[test]
fn a_microphone_line_that_loses_its_chatbox_turn_says_so_on_its_row_and_in_the_log() {
    // RR-10 (#1999): the inputs share one chatbox order. A recorder's microphone line takes its
    // number and waits for its translation; the other party's line, taken after it and sent on to
    // VRChat, goes out first. The microphone line is then not sent, so that it does not arrive
    // after the newer one (RO-18). Its row says why, and process.log says so without the text.
    let run = start(json!({}), None);
    run.translate_with_deepl();
    let core = run.ui.backend.core().clone();
    for switch in ["ENABLE_TRANSCRIPTION_SEND", "ENABLE_TRANSCRIPTION_RECEIVE", "SEND_RECEIVED_MESSAGE_TO_VRC"] {
        core.config().set(switch, json!(true)).unwrap();
    }
    let release = hold_translation(&run.fake, "マイクの文");
    let mark = run.ui.lines().len();
    let before = run.fake.seen_under(TRANSLATE).len();
    let line = heard("マイクの文", "Japanese");
    let mic = {
        let core = Arc::clone(&core);
        std::thread::spawn(move || core.deliver_transcription(Source::Mic, line, None))
    };
    eventually("the microphone line is being translated", || run.fake.seen_under(TRANSLATE).len() > before);
    core.deliver_transcription(Source::Speaker, heard("Over here", "English"), None);
    let first = run.chatbox_text(Duration::from_secs(5)).expect("the other party's line went out");
    assert!(first.contains("Over here"), "{first}");
    release.send(()).unwrap();
    assert!(mic.join().unwrap(), "the microphone line stopped being current");

    let row = run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message")["result"].clone();
    assert_eq!(row["original"]["message"], "マイクの文", "{row}");
    assert_eq!(row["delivery_reason"], "superseded", "{row}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none(), "the older line went out after the newer one");
    let log = run.process_log();
    let skipped: Vec<&str> = log.lines().filter(|line| line.contains(SKIPPED_FOR_ORDER)).collect();
    assert_eq!(skipped.len(), 1, "{log}");
    assert!(skipped[0].contains(r#""source":"mic""#), "{}", skipped[0]);
    assert!(!log.contains("マイクの文"), "the text reached process.log");
    run.ui.stop();
}

#[test]
fn the_trace_of_a_typed_message_has_all_of_its_text_and_every_translation() {
    let slot = |language: &str, country: &str| json!({ "language": language, "country": country, "enable": true });
    let run = start(json!({}), None);
    let mut targets = run.ui.ok("/get/data/selected_target_languages", None);
    targets["1"]["2"] = slot("Korean", "South Korea");
    targets["1"]["3"] = slot("French", "France");
    run.ui.ok("/set/data/selected_target_languages", Some(targets));
    run.translate_with_deepl();
    let long = "とても長い話です。".repeat(60);
    let mark = run.ui.lines().len();
    let answer = run.chat("m-1", &long);
    let trace = run.ui.wait_endpoint(mark, "/run/io_trace")["result"].clone();
    assert_eq!((trace["id"].as_str(), trace["text"].as_str()), (Some("m-1"), Some(long.as_str())));
    let translated: Vec<&Value> = answer["translations"].as_array().unwrap().iter().map(|text| &text["message"]).collect();
    assert_eq!(translated.len(), 3);
    assert_eq!(trace["translations"].as_array().unwrap().iter().collect::<Vec<_>>(), translated);
    assert!(trace["translations"][2].as_str().unwrap().ends_with(&long), "{trace}");
    assert!(!run.process_log().contains("とても長い話"), "the text reached process.log");
    run.ui.stop();
}

#[test]
fn a_message_from_before_a_stop_of_everything_is_not_sent_and_does_not_blame_a_newer_one() {
    let run = start(json!({}), None);
    run.translate_with_deepl();
    let core = run.ui.backend.core().clone();
    let release = hold_translation(&run.fake, "止める前の文");
    let before = run.fake.seen_under(TRANSLATE).len();
    let asked = run.ui.send("/run/send_message_box", Some(json!({ "id": "c-1", "message": "止める前の文" })));
    eventually("the message is being translated", || run.fake.seen_under(TRANSLATE).len() > before);
    core.revoke_delivery();
    core.stop_workflow_resources();
    release.send(()).unwrap();

    let answer = run.ui.wait_endpoint(asked, "/run/send_message_box");
    assert_ne!(answer["result"]["delivery_reason"], "superseded", "{answer}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none(), "a message from before the stop went out after it");
    assert_eq!(run.osc.0.lock().unwrap().len(), 1, "it opened the link again");
    assert!(run.ui.on(asked, "/run/io_trace").is_empty(), "a message that a stop ended was recorded");

    // The next one is sent.
    run.chat("c-2", "止めたあとの文");
    let sent = run.chatbox_text(Duration::from_secs(5)).expect("the message after the stop went out");
    assert!(sent.contains("止めたあとの文"), "{sent}");
    run.ui.stop();
}

#[test]
fn a_typed_message_that_loses_its_chatbox_turn_says_so_in_its_answer_and_in_the_log() {
    // RR-10 (#1999): typed chat shares the order with the microphone. A typed message waits for
    // its translation while a microphone line taken after it goes out: the typed message is not
    // sent, and its answer says why.
    let run = start(json!({}), None);
    run.translate_with_deepl();
    let core = run.ui.backend.core().clone();
    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let release = hold_translation(&run.fake, "打った文");
    let before = run.fake.seen_under(TRANSLATE).len();
    let asked = run.ui.send("/run/send_message_box", Some(json!({ "id": "c-1", "message": "打った文" })));
    eventually("the typed message is being translated", || run.fake.seen_under(TRANSLATE).len() > before);
    core.deliver_transcription(Source::Mic, heard("マイクの文", "Japanese"), None);
    let first = run.chatbox_text(Duration::from_secs(5)).expect("the microphone line went out");
    assert!(first.contains("マイクの文"), "{first}");
    release.send(()).unwrap();

    let answer = run.ui.wait_endpoint(asked, "/run/send_message_box");
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!(answer["result"]["id"], "c-1", "{answer}");
    assert_eq!(answer["result"]["delivery_reason"], "superseded", "{answer}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none(), "the older message went out after the newer one");
    // The flow panel's traces (`/run/io_trace`) say which of the two reached the chatbox.
    let chatbox = |input: &str| {
        run.ui.wait_from(asked, "a trace", |l| l["endpoint"] == "/run/io_trace" && l["result"]["input"] == input)["result"]
            ["outputs"]["chatbox"]["state"]
            .clone()
    };
    assert_eq!((chatbox("voice"), chatbox("chat")), (json!("sent"), json!("superseded")));
    let log = run.process_log();
    let skipped: Vec<&str> = log.lines().filter(|line| line.contains(SKIPPED_FOR_ORDER)).collect();
    assert_eq!(skipped.len(), 1, "{log}");
    assert!(skipped[0].contains(r#""source":"chat""#), "{}", skipped[0]);
    assert!(!log.contains("打った文"), "the text reached process.log");
    run.ui.stop();
}

/// #446: the realtime settings' vocabulary, applied outside realtime recognition too.
fn with_terms() -> Run {
    let vocabulary = json!({ "builtin": false, "terms": ["猫丸=ねこまる", "Midnight Rooftop"] });
    start(json!({ "REALTIME_ASR_SETTINGS": { "vocabulary": vocabulary } }), None)
}

#[test]
fn recognised_speech_gets_the_written_forms_of_the_term_dictionary() {
    let run = with_terms();
    let core = run.ui.backend.core().clone();
    let heard =
        |text: &str| Recognized { text: text.into(), language: Some("Japanese".into()), ..Recognized::default() };

    // A cloud engine's text gets the written forms and the registered letter case.
    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("ねこまるとmidnight rooftopへ"), None);
    let pushed = run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message");
    assert_eq!(pushed["result"]["original"]["message"], "猫丸とMidnight Rooftopへ");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("猫丸とMidnight Rooftopへ"));
    // OCR reads what others typed, as they typed it.
    core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Ocr, Recognized { text: "ねこまる".into(), ..Recognized::default() }, None);
    let read = run.ui.wait_endpoint(mark, "/run/transcription_ocr_message");
    assert_eq!(read["result"]["original"]["message"], "ねこまる");

    // The terms stay out of process.log, in the settings sent and answered.
    let settings = run.ui.ok("/get/data/realtime_asr_settings", None);
    run.ui.ok("/set/data/realtime_asr_settings", Some(settings));
    let log = run.process_log();
    assert!(log.contains("/set/data/realtime_asr_settings"));
    assert!(!log.contains("猫丸") && !log.contains("Midnight"), "a term reached process.log");
    run.ui.stop();
}

#[test]
fn an_ai_translator_is_told_the_users_terms_that_the_text_holds() {
    let run = with_terms();
    let key = format!("gsk{}", "q".repeat(40));
    run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    assert_eq!(run.ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Groq_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let system = |text: &str| {
        run.chat("m", text);
        let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
        sent.body["messages"][0]["content"].as_str().unwrap().to_string()
    };
    let with_term = system("猫丸と行く");
    assert!(with_term.contains("Treat each as a proper noun") && with_term.contains("\n- 猫丸\n"), "{with_term}");
    assert!(!with_term.contains("Midnight Rooftop"), "a term not in the text was sent");
    assert!(!system("こんにちは").contains("Treat each as a proper noun"));
    run.ui.stop();
}

/// The temperature and the instructions the user chose for the AI translators (#392): saved only
/// in their forms, sent with every translation, and the instructions never in process.log.
#[test]
fn an_ai_translator_is_sent_the_temperature_and_the_instructions_the_user_chose() {
    let run = start(json!({}), None);
    let key = format!("gsk{}", "q".repeat(40));
    run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    assert_eq!(run.ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Groq_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let sent = |text: &str| {
        run.chat("m", text);
        run.fake.seen_under("/groq/v1/chat").pop().unwrap().body
    };
    let first = sent("こんにちは");
    assert!(first.get("temperature").is_none(), "nothing chosen, nothing sent");
    assert!(!first["messages"][0]["content"].as_str().unwrap().contains("Additional instructions"));

    let instructions = "猫丸のことはねこまると書く";
    for value in ["0", "0.3", "1.25", "2", ""] {
        assert_eq!(run.ui.ok("/set/data/llm_translation_temperature", Some(json!(value))), json!(value));
    }
    for value in [json!("2.5"), json!("-1"), json!("0.333"), json!(".5"), json!("1."), json!("abc"), json!(0.3), json!(null)] {
        let answer = run.ui.request("/set/data/llm_translation_temperature", Some(value.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{value}");
    }
    for value in [json!("one\ntwo"), json!("x".repeat(501)), json!(null)] {
        let answer = run.ui.request("/set/data/llm_translation_instructions", Some(value));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID");
    }
    assert_eq!(run.ui.ok("/set/data/llm_translation_instructions", Some(json!("x".repeat(500)))), json!("x".repeat(500)));
    run.ui.ok("/set/data/llm_translation_temperature", Some(json!("0.3")));
    run.ui.ok("/set/data/llm_translation_instructions", Some(json!(instructions)));
    assert_eq!(run.ui.ok("/get/data/llm_translation_temperature", None), json!("0.3"));
    assert_eq!(run.ui.ok("/get/data/llm_translation_instructions", None), json!(instructions));

    let chosen = sent("こんにちは");
    assert_eq!(chosen["temperature"], 0.3);
    let system = chosen["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains(&format!("\n{instructions}\n")), "{system}");
    assert!(!run.process_log().contains(instructions), "the instructions reached process.log");
    run.ui.stop();
}

#[test]
fn the_translated_speech_is_asked_for_before_the_vr_overlay_is_drawn() {
    // Drawing an overlay's picture takes tens of milliseconds, which the voice waited for (#556).
    let run = start(json!({ "OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true }), None);
    let order: Arc<Mutex<Vec<String>>> = Arc::default();
    let (o, s) = (Arc::clone(&order), Arc::clone(&order));
    run.ui.backend.core().set_message_hooks(
        Some(Arc::new(move |event: &OverlayMessage| {
            o.lock().unwrap().push(format!("overlay {:?}", event.log));
            Ok(())
        })),
        Some(Arc::new(move |event: &SpokenMessage| {
            s.lock().unwrap().push(format!("speech {:?}", event.stage));
            Ok(())
        })),
    );
    run.translate_with_deepl();
    let mark = run.ui.send("/run/send_message_box", Some(json!({ "id": "m-1", "message": "こんにちは" })));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert!(answer["result"].get("output_failures").is_none(), "{}", answer["result"]["output_failures"]);
    // The chatbox still comes first.
    assert!(run.chatbox_text(Duration::from_secs(5)).is_some());
    // A typed message goes to the large log only.
    assert_eq!(*order.lock().unwrap(), ["speech Original", "speech Translated", "overlay Large"]);
    run.ui.stop();
}

#[test]
fn the_overlay_and_speech_hooks_get_each_message_and_a_failure_is_reported() {
    let run = start(json!({ "OVERLAY_LARGE_LOG": true }), None);
    let overlays: Arc<Mutex<Vec<OverlayMessage>>> = Arc::default();
    let spoken: Arc<Mutex<Vec<SpokenMessage>>> = Arc::default();
    let (o, s) = (Arc::clone(&overlays), Arc::clone(&spoken));
    run.ui.backend.core().set_message_hooks(
        Some(Arc::new(move |event: &OverlayMessage| {
            o.lock().unwrap().push(event.clone());
            Err(())
        })),
        Some(Arc::new(move |event: &SpokenMessage| {
            s.lock().unwrap().push(event.clone());
            Ok(())
        })),
    );
    run.translate_with_deepl();
    let mark = run.ui.send("/run/send_message_box", Some(json!({ "id": "m-1", "message": "こんにちは" })));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(
        answer["result"]["output_failures"],
        json!([{ "output": "overlay_large", "error_code": "MESSAGE_OUTPUT_FAILED" }])
    );
    let failure = run.ui.wait_endpoint(mark, "/run/message_output_error");
    assert_eq!(
        failure["result"]["data"],
        json!({ "id": "m-1", "source": "chat", "output": "overlay_large", "error_code": "MESSAGE_OUTPUT_FAILED" })
    );
    // The chatbox still got it.
    assert!(run.chatbox_text(Duration::from_secs(5)).is_some());

    let overlay = overlays.lock().unwrap()[0].clone();
    assert_eq!((overlay.log, overlay.direction), (OverlayLog::Large, "send"));
    assert_eq!(overlay.translations, ["deepl-free:EN-US:こんにちは"]);
    let spoken = spoken.lock().unwrap().clone();
    assert_eq!(spoken.iter().map(|s| s.stage).collect::<Vec<_>>(), [SpeechStage::Original, SpeechStage::Translated]);
    assert_eq!(spoken[1].translations, ["deepl-free:EN-US:こんにちは"]);
    assert_eq!(spoken[1].provenance, ["translated"]);
    run.ui.stop();
}

/// #1077: the route switches of the chatbox. Each of the voice and typed chat has its
/// own: off, its chatbox is not sent (said as sending to VRChat off); without its translation, the
/// original goes alone. The other route is not touched, and the switches are saved.
#[test]
fn each_chatbox_route_has_its_own_switch_and_translation() {
    let run = start(json!({}), None);
    let core = run.ui.backend.core().clone();
    run.translate_with_deepl();
    let defaults = run.ui.ok("/get/data/route_switches", None);
    for id in ["mic_chatbox", "chat_chatbox", "speaker_caption", "ocr_caption"] {
        assert_eq!(defaults[id], json!({ "on": true, "translate": true }), "{id} starts as before it had a switch");
    }

    // Typed chat without its translation: the original alone, while the voice keeps its own.
    let answer = run.ui.ok("/set/data/route_switches", Some(json!({ "chat_chatbox": { "translate": false } })));
    assert_eq!(answer["chat_chatbox"], json!({ "on": true, "translate": false }));
    assert_eq!(answer["mic_chatbox"], json!({ "on": true, "translate": true }), "a route left out keeps its value");
    let result = run.chat("m-1", "こんにちは");
    assert_eq!(result["translations"][0]["message"], "deepl-free:EN-US:こんにちは", "the log still has the translation");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    // "Only the translation" has nothing to send then, so it sends the original.
    run.ui.ok("/set/enable/send_only_translated_messages", None);
    run.chat("m-2", "さようなら");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("さようなら"));
    run.ui.ok("/set/disable/send_only_translated_messages", None);

    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let heard = |text: &str| Recognized { text: text.into(), language: Some("Japanese".into()), ..Recognized::default() };
    core.deliver_transcription(Source::Mic, heard("おはよう"), None);
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("おはよう\ndeepl-free:EN-US:おはよう"));

    // Typed chat off: nothing reaches the chatbox, and the row says it was not sent by a setting.
    run.ui.ok("/set/data/route_switches", Some(json!({ "chat_chatbox": { "on": false } })));
    let result = run.chat("m-3", "またね");
    assert_eq!(result["delivery_reason"], "vrchat_off");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    // The voice still goes.
    core.deliver_transcription(Source::Mic, heard("こんばんは"), None);
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんばんは\ndeepl-free:EN-US:こんばんは"));
    // And the voice off too.
    run.ui.ok("/set/data/route_switches", Some(json!({ "mic_chatbox": { "on": false } })));
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("おやすみ"), None);
    run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());

    // The flow view says the same of the chatbox.
    let flow = run.ui.ok("/get/data/io_flow", None);
    let chatbox = |side: &str| flow[side]["outputs"].as_array().unwrap().iter().find(|o| o["id"] == "chatbox").cloned().unwrap();
    if !flow.is_null() {
        assert_eq!((chatbox("voice")["on"].clone(), chatbox("chat")["on"].clone()), (json!(false), json!(false)));
    }

    // A value of another shape is refused and changes nothing.
    for bad in [json!({ "chat_chatbox": { "on": "yes" } }), json!({ "chat_chatbox": true }), json!([]), json!(null)] {
        let answer = run.ui.request("/set/data/route_switches", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
    }
    // A route this version does not know is left out.
    let answer = run.ui.ok("/set/data/route_switches", Some(json!({ "a_later_route": { "on": false } })));
    assert!(answer.get("a_later_route").is_none());
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["ROUTE_SWITCHES"]["chat_chatbox"], json!({ "on": false, "translate": false }));
    run.ui.stop();
}

/// #1077: the other party's subtitles on the VR logs follow their route's switches: their voice
/// (both logs) and their chatbox read by OCR (the large log).
#[test]
fn the_subtitles_of_the_other_party_follow_their_routes() {
    let run = start(json!({ "OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true }), None);
    let core = run.ui.backend.core().clone();
    let overlays: Arc<Mutex<Vec<OverlayMessage>>> = Arc::default();
    let o = Arc::clone(&overlays);
    core.set_message_hooks(Some(Arc::new(move |event: &OverlayMessage| {
        o.lock().unwrap().push(event.clone());
        Ok(())
    })), None);
    run.translate_with_deepl();
    core.config().set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
    core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
    let heard = |text: &str| Recognized { text: text.into(), language: Some("English".into()), ..Recognized::default() };
    let shown = |source: Source, text: &str| {
        overlays.lock().unwrap().clear();
        let endpoint = if source == Source::Ocr { "/run/transcription_ocr_message" } else { "/run/transcription_receive_speaker_message" };
        let mark = run.ui.lines().len();
        core.deliver_transcription(source, heard(text), None);
        // The captions on the desktop follow the same switches, by what the line says.
        let route = if source == Source::Ocr { "ocr_caption" } else { "speaker_caption" };
        assert_eq!(run.ui.wait_endpoint(mark, endpoint)["result"]["desktop_caption"], core.config().get("ROUTE_SWITCHES")[route]["on"]);
        overlays.lock().unwrap().iter().map(|o| (o.log, o.message.clone(), o.translations.len())).collect::<Vec<_>>()
    };

    // Translation off as a whole: "only the translations" still hides a message without one; the
    // route's own translation switch does not take its place.
    run.ui.ok("/set/disable/translation", None);
    run.ui.ok("/set/enable/overlay_show_only_translated_messages", None);
    assert_eq!(shown(Source::Speaker, "unseen"), []);
    run.ui.ok("/set/disable/overlay_show_only_translated_messages", None);
    run.ui.ok("/set/enable/translation", None);

    assert_eq!(shown(Source::Speaker, "hello"), [(OverlayLog::Small, Some("hello".into()), 1), (OverlayLog::Large, Some("hello".into()), 1)]);
    assert_eq!(shown(Source::Ocr, "hi"), [(OverlayLog::Large, Some("hi".into()), 1)]);

    // Their voice without its translation: the original alone, on both logs, also with "only the
    // translations" on; their chatbox keeps its translation.
    run.ui.ok("/set/data/route_switches", Some(json!({ "speaker_caption": { "translate": false } })));
    run.ui.ok("/set/enable/overlay_show_only_translated_messages", None);
    assert_eq!(shown(Source::Speaker, "good morning"), [(OverlayLog::Small, Some("good morning".into()), 0), (OverlayLog::Large, Some("good morning".into()), 0)]);
    assert_eq!(shown(Source::Ocr, "bye"), [(OverlayLog::Large, None, 1)]);
    run.ui.ok("/set/disable/overlay_show_only_translated_messages", None);

    // The user's own lines lead to the chatbox in the built-in workflow, and are no captions.
    let mark = run.ui.lines().len();
    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    core.deliver_transcription(Source::Mic, heard("mine"), None);
    assert_eq!(run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message")["result"]["desktop_caption"], false);
    let typed = run.ui.ok("/run/send_message_box", Some(json!({ "id": "typed", "message": "typed" })));
    assert_eq!(typed["desktop_caption"], false);

    // Off: neither log shows them; the main window's log still does (the push above waited for it).
    run.ui.ok("/set/data/route_switches", Some(json!({ "speaker_caption": { "on": false }, "ocr_caption": { "on": false } })));
    assert_eq!(shown(Source::Speaker, "good night"), []);
    assert_eq!(shown(Source::Ocr, "see you"), []);
    run.ui.stop();
}

#[test]
fn the_chat_providers_get_the_recent_conversation() {
    let run = start(json!({}), None);
    let key = format!("gsk{}", "q".repeat(40));
    run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    assert_eq!(run.ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Groq_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);

    run.chat("m-1", "最初の話");
    run.chat("m-2", "次の話");
    let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
    let system = sent.body["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("][chat] 最初の話\n"), "{system}");
    assert!(!system.contains("次の話"), "the message itself is not history");
    // A new destination starts a new history.
    run.ui.ok("/set/disable/translation", None);
    run.ui.ok("/set/enable/translation", None);
    run.chat("m-3", "三つ目");
    let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
    assert!(!sent.body["messages"][0]["content"].as_str().unwrap().contains("最初の話"));
    run.ui.stop();
}

#[test]
fn a_message_still_being_translated_at_shutdown_goes_nowhere() {
    // [`test_message_delivery_revocation.py`] (`shutdown_revokes_all_sources_before_cleanup`,
    // `shutdown_closes_new_message_admission`).
    //
    // [`test_message_delivery_revocation.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_message_delivery_revocation.py
    let run = start(json!({ "LOGGER_FEATURE": true }), None);
    let (status, stream) = websocket("127.0.0.1", run.websocket_port, Some("test-token"));
    assert_eq!(status, 101);
    let mut stream = stream.unwrap();
    run.translate_with_deepl();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    run.fake.reply(move |_, _, _| {
        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
        None
    });
    let before = run.fake.seen_under("/deepl-free/v2/translate").len();
    let mark = run.ui.send("/run/send_message_box", Some(json!({ "id": "m-1", "message": "まだ訳している" })));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while run.fake.seen_under("/deepl-free/v2/translate").len() == before {
        assert!(std::time::Instant::now() < deadline, "the translation never started");
        std::thread::sleep(Duration::from_millis(10));
    }
    run.ui.send("/run/shutdown", None);
    std::thread::sleep(Duration::from_millis(200));
    release.send(()).unwrap();

    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(answer["result"], Value::Null, "{answer}");
    assert!(run.chatbox_text(Duration::from_millis(500)).is_none(), "the chatbox got it");
    assert!(read_text(&mut stream, Duration::from_millis(300)).is_none(), "WebSocket got it");
    assert!(!run.conversation_log().contains("まだ訳している"), "the conversation log got it");
    // A message after shutdown is not taken.
    assert_eq!(run.ui.request("/run/send_message_box", Some(json!({ "id": "m-2", "message": "後から" })))["result"], Value::Null);
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    run.ui.stop();
}

#[test]
fn the_conversation_history_starts_again_when_the_translation_goes_elsewhere() {
    // [`test_translation_history_destination.py`].
    //
    // [`test_translation_history_destination.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_translation_history_destination.py
    let run = start(json!({}), None);
    let key = format!("gsk{}", "q".repeat(40));
    run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    assert_eq!(run.ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let groq = |run: &Run| {
        let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!("Groq_API");
        run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    };
    groq(&run);
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let history = |run: &Run| -> String {
        let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
        sent.body["messages"][0]["content"].as_str().unwrap().to_string()
    };

    run.chat("m-1", "一つ目");
    // Saving the same engine again keeps the history.
    groq(&run);
    run.chat("m-2", "二つ目");
    assert!(history(&run).contains("][chat] 一つ目\n"), "{}", history(&run));

    // Another engine and back: the history went with the other engine's turn.
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    groq(&run);
    run.chat("m-3", "三つ目");
    let after_switch = history(&run);
    assert!(!after_switch.contains("一つ目") && !after_switch.contains("二つ目"), "{after_switch}");

    // Another tab and back: the same.
    run.chat("m-4", "四つ目");
    assert!(history(&run).contains("][chat] 三つ目\n"), "{}", history(&run));
    run.ui.ok("/set/data/selected_tab_no", Some(json!("2")));
    run.ui.ok("/set/data/selected_tab_no", Some(json!("1")));
    run.chat("m-5", "五つ目");
    let after_tab = history(&run);
    assert!(!after_tab.contains("三つ目") && !after_tab.contains("四つ目"), "{after_tab}");
    // The history never reaches the diagnostic log.
    assert!(!run.process_log().contains("つ目"));
    run.ui.stop();
}

#[test]
fn the_conversation_log_is_written_only_while_it_is_on() {
    // [`test_conversation_logger.py`] through the endpoints.
    //
    // [`test_conversation_logger.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_conversation_logger.py
    let run = start(json!({}), None);
    run.chat("m-1", "記録しない");
    assert_eq!(run.ui.ok("/set/enable/logger_feature", None), true);
    run.chat("m-2", "記録する");
    assert_eq!(run.ui.ok("/set/disable/logger_feature", None), false);
    run.chat("m-3", "また記録しない");
    let log = run.conversation_log();
    assert!(log.contains("[CHAT] 記録する\n"), "{log}");
    assert!(!log.contains("記録しない"), "{log}");
    // On again: a new file of its own.
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(run.ui.ok("/set/enable/logger_feature", None), true);
    run.chat("m-4", "二度目");
    let files: Vec<String> =
        run.logs().into_iter().filter(|(name, _)| name.starts_with("20")).map(|(_, text)| text).collect();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files.iter().any(|text| text.contains("二度目") && !text.contains("記録する")), "{files:?}");
    run.ui.stop();
}

#[test]
fn the_conversation_log_moves_and_falls_back_when_the_destination_disappears() {
    let run = start(json!({ "LOGGER_FEATURE": true }), None);
    let initial = run.ui.ready();
    assert_eq!(initial["/get/data/path_config"], json!(run.ui.dir.join("config.json")));
    let default = run.ui.dir.join("logs");
    assert_eq!(initial["/get/data/path_logs"]["path"], json!(default));
    let custom = tempfile::tempdir().unwrap();
    assert_eq!(run.ui.ok("/set/data/path_logs", Some(json!(custom.path())))["path"], json!(custom.path()));
    run.chat("custom", "message in the custom directory");
    assert_eq!(std::fs::read_dir(custom.path()).unwrap().count(), 1);

    let response = run.ui.request("/set/data/path_logs", Some(json!("relative/logs")));
    assert_eq!(response["status"], 400);
    assert_eq!(response["result"], json!({ "path": default, "error_code": "log_directory_not_absolute" }));

    let gone = tempfile::tempdir().unwrap();
    run.ui.ok("/set/data/path_logs", Some(json!(gone.path())));
    gone.close().unwrap();
    run.chat("fallback", "message in the default directory");
    assert!(run.conversation_log().contains("message in the default directory"));
    assert_eq!(run.ui.ok("/get/data/path_logs", None), json!({ "path": default, "error_code": "log_directory_missing" }));
    run.ui.stop();
}

#[test]
fn the_chat_providers_hear_which_voice_said_what() {
    // #1034: a caption of the game audio whose voices were told apart carries their labels into
    // the AI translation's context, and its own voices; a name the user gave a voice is never sent.
    use astarot_transcription::capture::Source as Capture;
    use common::fake_asr::{FakeAsr, diarization_model, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    *asr.behaviour.text.lock().unwrap() = "広場で会おう".into();
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [
        recognition_model("haas-ja", &["ja"], false, &["keywords"]),
        diarization_model("nemotron-3-diarization", "Vulkan0"),
    ] });
    *asr.behaviour.speakers.lock().unwrap() = json!([
        { "speaker": "A", "start_ms": 0, "end_ms": 900 },
        { "speaker": "B", "start_ms": 1000, "end_ms": 1800 },
    ]);
    let capture = FakeCapture::new();
    capture.add_endpoint(Capture::Speaker, "alsa.out", "Speakers");
    capture.set_default(Capture::Speaker, Some("alsa.out"));
    let fake = FakeProviders::start();
    let key = format!("gsk{}", "q".repeat(40));
    fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    let services = Services::default().with(|s| {
        s.translation.transport = http::loopback_only();
        s.translation.endpoints = Endpoints::all_at(&fake.url());
        s.translation.local = Arc::new(|_| Arc::new(NoModel) as Arc<dyn LocalTranslation>);
        s.transcription.capture = capture.factory();
        s.secret_store = common::shared_vault().system_source();
    });
    // The game audio is heard in Japanese and translated into the user's English.
    let language = |language: &str, country: &str, enable: bool| json!({ "language": language, "country": country, "enable": enable });
    let english = language("English", "United States", true);
    let targets = json!({
        "1": language("Japanese", "Japan", true),
        "2": language("Korean", "South Korea", false),
        "3": language("Chinese Simplified", "China", false),
    });
    // The voices are told apart by speech.cpp's realtime recognition, the local engine: chosen,
    // as the user chooses it, so that the switch reaches it on Windows as well as on Linux.
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "SELECTED_YOUR_LANGUAGES": { "1": { "1": english }, "2": { "1": english }, "3": { "1": english } },
        "SELECTED_TARGET_LANGUAGES": { "1": targets, "2": targets, "3": targets },
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    let ui = Ui::with(Setup { services, saved: Some(saved), ..Setup::default() });
    ui.ready();
    assert_eq!(ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Groq_API");
    ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(ui.ok("/set/enable/translation", None), true);

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the session is configured", &|| !asr.diarization.lock().unwrap().is_empty());
    let system = |count: usize| {
        wait("the translation asked", &|| fake.seen_under("/groq/v1/chat").len() >= count);
        let sent = fake.seen_under("/groq/v1/chat").pop().unwrap();
        sent.body["messages"][0]["content"].as_str().unwrap().to_string()
    };
    // The first caption: no history yet, but its own voices.
    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Capture::Speaker, &[speech(2000)]);
    let first = system(1);
    assert!(first.contains("The text to translate was spoken by voice A, B.\n"), "{first}");
    assert!(first.contains("it is not a name"), "{first}");
    let namespace = ui.wait_from(mark, "the final", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "final")
        ["result"]["namespace"].as_str().unwrap().to_string();
    // A name for voice A: the user's, never sent.
    ui.ok("/set/data/speaker_names", Some(json!({ "namespace": namespace, "names": { "A": "ミカ" } })));
    // The second caption has the first in its history, with the labels.
    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Capture::Speaker, &[speech(2000)]);
    let second = system(2);
    assert!(second.contains("][speaker][voice A, B] 広場で会おう\n"), "{second}");
    assert!(!second.contains("ミカ"), "a name the user gave reached the provider");
    ui.ok("/set/disable/transcription_receive", None);
    ui.stop();
}

#[test]
fn a_diarized_caption_tells_the_websocket_who_spoke_and_the_names_only_when_chosen() {
    // #1035: the labels always, the names the user gave only when the setting is on (off by
    // default), added to the message's fields.
    use astarot_transcription::capture::Source as Capture;
    use common::fake_asr::{FakeAsr, diarization_model, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [
        recognition_model("haas-ja", &["ja"], false, &["keywords"]),
        diarization_model("nemotron-3-diarization", "Vulkan0"),
    ] });
    *asr.behaviour.speakers.lock().unwrap() = json!([
        { "speaker": "A", "start_ms": 0, "end_ms": 900 },
        { "speaker": "B", "start_ms": 1000, "end_ms": 1800 },
    ]);
    let capture = FakeCapture::new();
    capture.add_endpoint(Capture::Speaker, "alsa.out", "Speakers");
    capture.set_default(Capture::Speaker, Some("alsa.out"));
    let services = Services::default().with(|s| s.transcription.capture = capture.factory());
    let port = free_port();
    let saved = json!({
        "WEBSOCKET_SERVER": true,
        "WEBSOCKET_PORT": port,
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    // The realtime toggles are Linux's; on Windows they take the local engine chosen (vr_overlay.rs).
    let ui = Ui::with(Setup { services, saved: Some(saved), platform: astarot_core::config::Platform::Linux, ..Setup::default() });
    // The setting is off by default, and the UI gets it with the others at startup.
    assert_eq!(ui.ready()["/get/data/websocket_speaker_names"], false);
    let (status, stream) = websocket("127.0.0.1", port, Some("test-token"));
    assert_eq!(status, 101);
    let mut stream = stream.unwrap();

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the session is configured", &|| !asr.diarization.lock().unwrap().is_empty());
    let mut caption = || {
        asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
        capture.hear(Capture::Speaker, &[speech(2000)]);
        loop {
            let text = read_text(&mut stream, Duration::from_secs(10)).expect("a caption on the WebSocket");
            let frame: Value = serde_json::from_str(&text).unwrap();
            if frame["type"] == "REALTIME_SPEAKER" {
                return (text, frame);
            }
        }
    };
    let (_, first) = caption();
    assert_eq!(first["speakers"], json!(["A", "B"]));
    assert!(first.get("speaker_names").is_none(), "{first}");
    for field in ["src_languages", "dst_languages", "message", "translation", "transliteration"] {
        assert!(first.get(field).is_some(), "{field} is kept");
    }
    let namespace = ui.wait_from(mark, "the final", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "final")
        ["result"]["namespace"].as_str().unwrap().to_string();
    ui.ok("/set/data/speaker_names", Some(json!({ "namespace": namespace, "names": { "A": "ミカ" } })));

    // A name given, the setting off: the labels only.
    let (text, second) = caption();
    assert_eq!(second["speakers"], json!(["A", "B"]));
    assert!(!text.contains("ミカ"), "a name was sent with the setting off");
    // The setting on: the names of the message's voices that have one.
    assert_eq!(ui.ok("/set/enable/websocket_speaker_names", None), true);
    let (_, third) = caption();
    assert_eq!(third["speakers"], json!(["A", "B"]));
    assert_eq!(third["speaker_names"], json!({ "A": "ミカ" }));
    // Off again: no names.
    assert_eq!(ui.ok("/set/disable/websocket_speaker_names", None), false);
    let (text, _) = caption();
    assert!(!text.contains("ミカ"), "a name was sent after the setting was turned off");
    ui.ok("/set/disable/transcription_receive", None);

    ui.flush_log();
    let log = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default();
    assert!(!log.contains("ミカ"), "a name reached process.log");
    ui.stop();
}

#[test]
fn planned_finals_match_the_fixed_route_through_history_and_storage() {
    use std::path::{Path, PathBuf};

    fn files(root: &Path, dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(root, &path, found);
            } else {
                found.push(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }

    fn exercise(planned: bool) -> (Value, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let run = start_route(json!({ "MIC_CONFIRM_BEFORE_SEND": true }), None, Some(dir.path().into()), Some(planned));
        let core = run.ui.backend.core();
        let speech = Arc::new(Mutex::new(Vec::new()));
        let spoken = speech.clone();
        core.set_message_hooks(None, Some(Arc::new(move |event: &SpokenMessage| {
            spoken.lock().unwrap().push(json!([format!("{:?}", event.stage), event.message, event.translations]));
            Ok(())
        })));
        let key = format!("gsk{}", "q".repeat(40));
        run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
        run.ui.ok("/set/data/groq_auth_key", Some(json!(key)));
        let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!("Groq_API");
        run.ui.ok("/set/data/selected_translation_engines", Some(engines));
        run.ui.ok("/set/enable/translation", None);
        core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
        let mark = run.ui.lines().len();
        core.deliver_transcription(Source::Mic, heard("未確定", "Japanese"), None);
        let held = run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message")["result"].clone();
        assert_eq!(held["delivery_reason"], "held");
        assert!(speech.lock().unwrap().is_empty());
        assert!(run.fake.seen_under("/groq/v1/chat").is_empty());

        let first = run.chat("1", "確定");
        assert!(!first["translations"][0]["message"].as_str().unwrap().is_empty());
        let wait = Duration::from_secs(5);
        let first_sent = run.chatbox_text(wait).unwrap();
        assert!(first_sent.starts_with("確定"));
        assert!(!core.deliver_transcription(Source::Ocr, heard("disabled", "English"), None));
        core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
        let mark = run.ui.lines().len();
        assert!(core.deliver_transcription(Source::Ocr, heard("hello", "English"), None));
        let ocr = run.ui.wait_endpoint(mark, "/run/transcription_ocr_message")["result"].clone();
        assert_eq!(ocr["source"], "ocr");
        assert_eq!(speech.lock().unwrap().len(), 2);
        run.ui.ok("/set/data/route_switches", Some(json!({ "chat_chatbox": { "on": false } })));
        let muted = run.chat("2", "非送信");
        assert_eq!(muted["delivery_reason"], "vrchat_off");
        let requests = run.fake.seen_under("/groq/v1/chat");
        assert_eq!(requests.len(), 3);
        let history = requests[2].body["messages"][0]["content"].as_str().unwrap();
        assert!(history.contains("][chat] 確定\n"));
        assert!(!history.contains("][ocr] hello\n"));
        assert!(!history.contains("未確定") && !history.contains("disabled"));
        run.ui.ok("/set/data/route_switches", Some(json!({ "chat_chatbox": { "on": true, "translate": false } })));
        let last = run.chat("3", "最後");
        assert_eq!(run.chatbox_text(wait).as_deref(), Some("最後"));
        let stages = speech.lock().unwrap().iter().map(|row| row[0].clone()).collect::<Vec<_>>();
        assert_eq!(stages, ["Original", "Translated", "Original", "Translated", "Original", "Translated"]);
        let requests = run.fake.seen_under("/groq/v1/chat");
        let last_history = requests[3].body["messages"][0]["content"].as_str().unwrap();
        assert!(last_history.find("][chat] 確定\n").unwrap() < last_history.find("][chat] 非送信\n").unwrap());
        let trace = json!([held, first, first_sent, ocr, muted, last, *speech.lock().unwrap()]);
        run.chatbox.set_nonblocking(true).unwrap();
        let mut packet = [0; 4096];
        while let Ok(size) = run.chatbox.recv(&mut packet) {
            assert!(decode_packet(&packet[..size]).unwrap().iter().all(|m| m.address != "/chatbox/input"));
        }
        run.ui.stop();
        let mut paths = Vec::new();
        files(dir.path(), dir.path(), &mut paths);
        paths.sort();
        (trace, paths)
    }

    assert_eq!(exercise(false), exercise(true));
}

#[test]
fn a_project_limits_typed_chat_on_both_paths_without_duplicating_delivery() {
    for planned in [true, false] {
        let run = start_route(json!({}), None, None, Some(planned));
        let core = run.ui.backend.core();
        let mut copy = core.default_project().duplicate("Local".into());
        copy.routes.get_mut("chat_chatbox").unwrap().on = false;
        let saved = core.save_project(copy).unwrap();
        run.chat("default", "first");
        assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("first"));
        assert!(core.select_project(saved, core.revoke_delivery()));
        assert_eq!(run.chat("local", "second")["delivery_reason"], "vrchat_off");
        assert!(core.select_project(core.default_project(), core.revoke_delivery()));
        run.chat("restored", "third");
        assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("third"));
        assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    }
}

#[test]
fn a_workflow_translates_each_source_by_the_language_preset_of_its_translation() {
    use astarot_core::controller::messages::plan::node_values::NodeValue;
    let slot = |language: &str, country: &str| json!({ "language": language, "country": country, "enable": true });
    let run = start(json!({}), None);
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    for tab in ["1", "2"] {
        engines[tab] = json!("DeepL_API");
    }
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    // Preset 1 is Japanese to English. In preset 2 what others say in Korean is read in French.
    for (endpoint, language) in [("selected_your_languages", slot("French", "France")), ("selected_target_languages", slot("Korean", "South Korea"))] {
        let mut languages = run.ui.ok(&format!("/get/data/{endpoint}"), None);
        languages["2"]["1"] = language;
        run.ui.ok(&format!("/set/data/{endpoint}"), Some(languages));
    }
    let core = run.ui.backend.core();
    let mut plan = core.default_project().duplicate("Two languages".into());
    let receive = plan.graph.nodes.iter_mut().find(|node| node.id == "tx.receive").unwrap();
    assert!(receive.set_own(&NodeValue::Languages("2".into())));
    let plan = core.save_project(plan).unwrap();
    assert!(core.select_project(plan, core.revoke_delivery()));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let asked = || {
        let sent = run.fake.seen_under("/deepl-free/v2/translate").pop().unwrap();
        (sent.body["source_lang"].as_str().unwrap().to_owned(), sent.body["target_lang"].as_str().unwrap().to_owned())
    };
    run.chat("typed", "こんにちは");
    assert_eq!(asked(), ("JA".into(), "EN-US".into()));
    core.config().set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Speaker, heard("annyeong", "Korean"), None);
    run.ui.wait_endpoint(mark, "/run/transcription_receive_speaker_message");
    assert_eq!(asked(), ("KO".into(), "FR".into()));
    // The flow of typed chat and of your voice keeps the languages of theirs.
    let flow = run.ui.ok("/get/data/io_flow", None);
    for side in ["chat", "voice"] {
        assert_eq!(flow[side]["translation"], json!({ "on": true, "source": "Japanese", "targets": ["English"] }), "{side}");
    }
    run.ui.stop();
}

/// The built-in workflow is made from the settings, so what the user changes in them counts while
/// it is on. A saved workflow keeps the languages it was saved with, and its text goes to no
/// other translator.
#[test]
fn a_change_in_the_settings_reaches_messages_in_the_built_in_workflow_and_not_in_a_saved_one() {
    let slot = |language: &str, country: &str| json!({ "language": language, "country": country, "enable": true });
    for saved in [false, true] {
        let run = start(json!({}), None);
        let key = format!("gsk{}", "q".repeat(40));
        run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
        run.ui.ok("/set/data/groq_auth_key", Some(json!(key)));
        // Preset 1 is Japanese to English by DeepL, and preset 2 Japanese to Korean by Groq.
        let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
        (engines["1"], engines["2"]) = (json!("DeepL_API"), json!("Groq_API"));
        run.ui.ok("/set/data/selected_translation_engines", Some(engines.clone()));
        let mut targets = run.ui.ok("/get/data/selected_target_languages", None);
        targets["2"]["1"] = slot("Korean", "South Korea");
        run.ui.ok("/set/data/selected_target_languages", Some(targets.clone()));
        let core = run.ui.backend.core();
        let plan = if saved {
            core.save_project(core.default_project().duplicate("Copy".into())).unwrap()
        } else {
            core.default_project()
        };
        assert!(core.activate_workflow(plan, core.revoke_delivery()));
        assert_eq!(run.ui.ok("/set/enable/translation", None), true);
        let translated = |text: &str| {
            let result = run.chat(text, text);
            result["translations"].as_array().unwrap().iter().map(|t| t["message"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        let expected = |built_in: &str, kept: &[&str]| if saved { kept.iter().map(|text| text.to_string()).collect() } else { vec![built_in.to_owned()] };
        assert_eq!(translated("朝"), ["deepl-free:EN-US:朝"]);

        targets["1"]["1"] = slot("French", "France");
        run.ui.ok("/set/data/selected_target_languages", Some(targets));
        assert_eq!(translated("昼"), expected("deepl-free:FR:昼", &["deepl-free:EN-US:昼"]), "another language, saved: {saved}");

        run.ui.ok("/set/data/selected_tab_no", Some(json!("2")));
        assert_eq!(translated("夕"), expected("groq/v1:Korean:夕", &["deepl-free:EN-US:夕"]), "another preset, saved: {saved}");
        assert_eq!(translated("夜"), expected("groq/v1:Korean:夜", &["deepl-free:EN-US:夜"]), "another preset, saved: {saved}");
        if !saved {
            // Another preset starts the conversation again: the new translator gets nothing said before.
            let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
            let system = sent.body["messages"][0]["content"].as_str().unwrap();
            assert!(system.contains("][chat] 夕\n"), "{system}");
            assert!(!system.contains("朝") && !system.contains("昼"), "{system}");
        }

        run.ui.ok("/set/data/selected_tab_no", Some(json!("1")));
        engines["1"] = json!("Groq_API");
        run.ui.ok("/set/data/selected_translation_engines", Some(engines));
        assert_eq!(translated("星"), expected("groq/v1:French:星", &[]), "another translator, saved: {saved}");
        // Neither workflow has the consent for the chatbox, and a change in the settings gives none.
        assert_eq!(run.ui.ok("/get/data/io_flow", None)["chat"]["outputs"][0]["on"], false);
        assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
        run.ui.stop();
    }
}

#[test]
fn a_provider_that_fails_leaves_the_translation_of_the_built_in_workflow_on() {
    let run = start(json!({}), None);
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    let core = run.ui.backend.core();
    assert!(core.activate_workflow(core.default_project(), core.revoke_delivery()));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    run.fake.fail("/deepl-free", 503);
    let mark = run.ui.lines().len();
    run.chat("m-1", "こんにちは");
    assert_eq!(run.ui.wait_endpoint(mark, "/run/selected_translation_engines")["result"]["1"], "CTranslate2");
    // The local model takes over. It is not there in this test, so the original stands in and the
    // user is told again.
    let mark = run.ui.lines().len();
    assert_eq!(run.chat("m-2", "またね")["translations"][0]["message"], "またね");
    assert_eq!(error_code(&run.ui.wait_endpoint(mark, "/run/error_translation_engine")), "TRANSLATION_ENGINE_LIMIT");
    assert_eq!(run.ui.ok("/get/data/io_flow", None)["chat"]["translation"]["on"], true);
    run.ui.stop();
}

#[test]
fn imported_outputs_do_not_grant_public_delivery_or_record_unconfirmed_lines() {
    use astarot_core::controller::messages::plan::files::TXT;
    let run = start(json!({"MIC_CONFIRM_BEFORE_SEND":true,"SEND_MESSAGE_TO_VRC":false}), None);
    let core = run.ui.backend.core();
    let folder = tempfile::tempdir().unwrap();
    let mut source = core.default_project().duplicate("private label".into());
    source.files = [TXT; 4];
    let json = core.shared_plan(&source).unwrap();
    for secret in [deepl_key(), run.fake.url(), source.name.clone(), folder.path().display().to_string()] {
        assert!(!json.contains(&secret));
    }
    let path = folder.path().join("share.json");
    core.export_plan(&source, &json, &path).unwrap();
    let before = core.active_features();
    let imported = core.import_plan(&path, "Local".into()).unwrap();
    assert_eq!(core.active_features(), before);
    assert!(core.active_project().is_none());
    assert!(!core.saving_files());
    assert!(core.select_project(imported.clone(), core.revoke_delivery()));
    core.start_files(&imported, folder.path(), core.delivery_epoch()).unwrap();
    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("pending", "English"), None);
    assert_eq!(run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message")["result"]["delivery_reason"], "held");
    run.chat("typed", "local");
    core.stop_files();
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    run.ui.stop();
    let mut names: Vec<_> =
        std::fs::read_dir(folder.path()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()).collect();
    names.sort();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(std::fs::read_to_string(&names[0]).unwrap(), "local\n");
}

#[test]
fn output_routes_are_read_after_translation_and_between_logs() {
    for planned in [false, true] {
        let run = start_route(json!({"OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true}), None, None, Some(planned));
        run.translate_with_deepl();
        let core = run.ui.backend.core().clone();
        let config = core.config();
        config.set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
        config.set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
        config.set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
        let logs = Arc::new(Mutex::new(Vec::new()));
        let seen = logs.clone();
        let settings = config.clone();
        core.set_message_hooks(Some(Arc::new(move |event: &OverlayMessage| {
            if event.kind == "speaker" {
                settings.set("ROUTE_SWITCHES", json!({"speaker_caption":{"on":false}})).unwrap();
            }
            seen.lock().unwrap().push((event.kind, event.log));
            Ok(())
        })), None);
        for (source, text, route, on) in [(Source::Mic, "朝", "mic_chatbox", true), (Source::Ocr, "morning", "ocr_caption", false)] {
            config.set("ROUTE_SWITCHES", json!({(route):{"on":!on}})).unwrap();
            let before = run.fake.seen_under(TRANSLATE).len();
            let release = hold_translation(&run.fake, text);
            let worker = core.clone();
            let delivery = std::thread::spawn(move || worker.deliver_transcription(source, heard(text, if on { "Japanese" } else { "English" }), None));
            eventually("translating", || run.fake.seen_under(TRANSLATE).len() > before);
            config.set("ROUTE_SWITCHES", json!({(route):{"on":on}})).unwrap();
            release.send(()).unwrap();
            assert!(delivery.join().unwrap());
        }
        assert!(run.chatbox_text(Duration::from_secs(2)).unwrap().contains('朝'));
        core.deliver_transcription(Source::Speaker, heard("evening", "English"), None);
        assert_eq!(*logs.lock().unwrap(), [("mic", OverlayLog::Large), ("speaker", OverlayLog::Small)]);
        run.ui.stop();
    }
}

#[test]
fn disabling_only_translation_while_osc_waits_sends_the_original() {
    let run = start(json!({"SEND_ONLY_TRANSLATED_MESSAGES": true}), None);
    run.translate_with_deepl();
    let osc = run.osc.last();
    osc.hold_sends(true);
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "held", "message": "朝"})));
    eventually("the translated chat waiting for OSC", || osc.sends_waiting.load(std::sync::atomic::Ordering::SeqCst) == 1);
    run.ui.backend.core().config().set("ROUTE_SWITCHES", json!({"chat_chatbox":{"translate":false}})).unwrap();
    osc.hold_sends(false);
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(answer["result"]["translations"][0]["message"], "deepl-free:EN-US:朝");
    assert_ne!(answer["result"]["delivery_reason"], "vrchat_off");
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("朝"));
    run.ui.stop();
}

#[test]
fn queued_small_log_uses_the_translation_switch_at_draw_time() {
    use astarot_core::controller::messages::REALTIME_SPEAKER;
    let run = start(json!({"OVERLAY_SMALL_LOG": true, "OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES": true}), None);
    let core = run.ui.backend.core();
    core.config().set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
    run.translate_with_deepl();
    let route = |translate: bool| {
        run.ui.ok("/set/data/route_switches", Some(json!({"speaker_caption": {"translate": translate}})));
    };
    for translate in [false, true] {
        route(!translate);
        let (entered, waiting) = channel();
        let (resume, held) = channel();
        let held = Mutex::new(held);
        core.set_message_hooks(Some(Arc::new(move |_| {
            entered.send(()).unwrap();
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
            Ok(())
        })), None);
        core.process_message(&REALTIME_SPEAKER, "block", Some("English"), None, None, None).unwrap();
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let (shown, pictures) = channel();
        core.set_message_hooks(Some(Arc::new(move |event| {
            shown.send(event.clone()).unwrap();
            Ok(())
        })), None);
        core.process_message(&REALTIME_SPEAKER, "hello", Some("English"), None, None, None).unwrap();
        route(translate);
        resume.send(()).unwrap();
        let queued = core.overlay_captions_queued();
        eventually("small log processed", || core.overlay_captions_drawn(queued));
        let event = pictures.try_recv().expect("the queued final was dropped");
        assert_eq!(event.message.as_deref(), (!translate).then_some("hello"));
        assert_eq!(event.translations.len(), usize::from(translate));
        assert_eq!(event.only_translated, translate);
    }
    run.ui.stop();
}

fn plugin_chatbox() -> (Run, astarot_core::controller::messages::plan::Project, String, String) {
    plugin_chatbox_with(None)
}

fn plugin_chatbox_with(folder: Option<&std::path::Path>) -> (Run, astarot_core::controller::messages::plan::Project, String, String) {
    let run = start(json!({}), None);
    let core = run.ui.backend.core();
    let mut p = core.default_project().duplicate("Final text".into());
    p.graph = Default::default();
    let input = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let plugin = p.graph.add_node("core.plugin", [300, 0]).unwrap();
    let sink = p.graph.add_node("core.chatbox", [600, 0]).unwrap();
    p.graph.connect_ports(&input, "text", &plugin, "text").unwrap();
    p.graph.connect_ports(&plugin, "text", &sink, "text").unwrap();
    let program = folder.map_or_else(|| Ok(Candidate::example()), Candidate::read).unwrap();
    core.install_plugin(&program, None).unwrap().entry.bind(&mut p, &plugin).unwrap();
    assert_eq!(core.enable_plugin(&mut p, &plugin), Err(Refusal::Chatbox));
    let target = p.graph.nodes.iter_mut().find(|n| n.id == sink).unwrap();
    target.settings.insert("consentConfirmed".into(), json!(true));
    assert!(p.graph.set_node_enabled(&sink, true).is_err());
    assert_eq!(core.enable_plugin(&mut p, &plugin), Err(Refusal::Chatbox));
    p.graph.nodes.iter_mut().find(|n| n.id == sink).unwrap().confirm_consent();
    p.graph.set_node_enabled(&sink, true).unwrap();
    core.enable_plugin(&mut p, &plugin).unwrap();
    let p = core.save_project(p).unwrap();
    assert!(core.select_project(p.clone(), core.revoke_delivery()));
    (run, p, plugin, sink)
}

#[test]
fn plugin_chatbox_disconnect_while_waiting_for_osc_withholds_the_transformed_line() {
    let (run, mut p, plugin, sink) = plugin_chatbox();
    let osc = run.osc.last();
    osc.hold_sends(true);
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id":"held", "message":"pending"})));
    eventually("plugin output waiting for OSC", || osc.sends_waiting.load(std::sync::atomic::Ordering::SeqCst) == 1);
    p.graph.disconnect_edge(&plugin, "text", &sink, "text").unwrap();
    p.sync_runtime_from_graph();
    let saved = run.ui.backend.core().save_project(p);
    osc.hold_sends(false);
    saved.unwrap();
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    assert_eq!(answer["result"]["output_failures"], json!([{"output":"osc", "error_code":"MESSAGE_OUTPUT_FAILED"}]));
}

#[test]
fn plugin_chatbox_checks_consent_and_filters_the_transformed_line() {
    let (run, p, _, _) = plugin_chatbox();
    let core = run.ui.backend.core();
    run.chat("one", "first");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("[ASTAROT] first"));
    core.config().set("MIC_WORD_FILTER", json!(["ASTAROT"])).unwrap();
    run.chat("two", "second");
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    core.config().set("MIC_WORD_FILTER", json!([])).unwrap();
    core.revoke_delivery();
    run.chat("three", "third");
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    assert!(core.select_project(p, core.revoke_delivery()));
    let entry = core.plugins().unwrap().pop().unwrap();
    core.remove_plugin(&entry).unwrap();
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id":"four","message":"fourth"})));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(answer["result"]["output_failures"], json!([{"output":"osc","error_code":"MESSAGE_OUTPUT_FAILED"}]));
    let failure = run.ui.wait_endpoint(mark, "/run/message_output_error");
    assert_eq!(failure["result"]["data"]["id"], "four");
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
}

#[test]
fn plugin_retired_installation_cannot_send_pending_chatbox_output() {
    for replace in [false, true] {
        let (run, _, _, _) = plugin_chatbox();
        let core = run.ui.backend.core();
        let entry = core.plugins().unwrap().pop().unwrap();
        let osc = run.osc.last();
        osc.hold_sends(true);
        let mark = run.ui.send("/run/send_message_box", Some(json!({"id":"held", "message":"pending"})));
        eventually("plugin output waiting for OSC", || osc.sends_waiting.load(std::sync::atomic::Ordering::SeqCst) == 1);
        let changed = if replace { core.install_plugin(&Candidate::example(), Some(&entry)).map(drop) } else { core.remove_plugin(&entry) };
        osc.hold_sends(false);
        changed.unwrap();
        let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
        assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
        assert_eq!(answer["result"]["output_failures"], json!([{"output":"osc", "error_code":"MESSAGE_OUTPUT_FAILED"}]));
    }
}

#[test]
fn plugin_filtered_chatbox_result_reports_output_failure() {
    let (run, _, _, _) = plugin_chatbox();
    run.ui.backend.core().config().set("MIC_WORD_FILTER", json!(["ASTAROT"])).unwrap();
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id":"filtered", "message":"allowed"})));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(answer["result"]["output_failures"], json!([{"output":"osc", "error_code":"MESSAGE_OUTPUT_FAILED"}]));
    let failure = run.ui.wait_endpoint(mark, "/run/message_output_error");
    assert_eq!(failure["result"]["data"]["id"], "filtered");
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
}

#[cfg(unix)]
#[test]
fn plugin_failure_names_the_node_and_the_plugin_in_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({"id":"broken","version":"1","license":"MIT","os":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"program":"child","protocol":1,"kind":"text.final"});
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.path().join("child"), "#!/bin/sh\n/bin/cat >/dev/null\nexit 9\n").unwrap();
    let (run, _, plugin, _) = plugin_chatbox_with(Some(dir.path()));
    run.chat("one", "private words");
    run.ui.flush_log();
    let log = run.process_log();
    let line = log.lines().find(|line| line.contains("Final text plugin stopped")).expect("the failure is in the log");
    for part in ["\"broken\"", &format!("\"{plugin}\""), "\"Exit\""] {
        assert!(line.contains(part), "{part} is not in {line}");
    }
    assert!(!log.contains("private words"));
    run.ui.stop();
}

#[cfg(unix)]
#[test]
fn plugin_blank_chatbox_result_reports_output_failure() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({"id":"blank","version":"1","license":"MIT","os":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"program":"child","protocol":1,"kind":"text.final"});
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.path().join("child"), r#"#!/bin/sh
/bin/cat >/dev/null
echo '{"text":"   "}'
"#).unwrap();
    let (run, p, plugin, _) = plugin_chatbox_with(Some(dir.path()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id":"blank","message":"allowed"})));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(run.ui.backend.core().plugin_fault(p.id, &plugin), None);
    assert_eq!(answer["result"]["output_failures"], json!([{"output":"osc", "error_code":"MESSAGE_OUTPUT_FAILED"}]));
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
}

/// A plugin that holds its answer keeps back its own chatbox line alone. The child answers only
/// after every other output has arrived, so an output that waited for it would never come.
#[cfg(unix)]
#[test]
fn plugin_at_work_holds_back_only_its_own_chatbox_line() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({"id":"held","version":"1","license":"MIT","os":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"program":"child","protocol":1,"kind":"text.final"});
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    let answer = dir.path().join("answer");
    std::fs::write(dir.path().join("child"), format!(r#"#!/bin/sh
/bin/cat >/dev/null
while [ ! -e '{}' ]; do /bin/sleep 0.01; done
echo '{{"text":"changed"}}'
"#, answer.display())).unwrap();
    let (run, p, plugin, _) = plugin_chatbox_with(Some(dir.path()));
    let core = run.ui.backend.core();
    core.config().set("OVERLAY_LARGE_LOG", json!(true)).unwrap();
    let (seen, arrived) = std::sync::mpsc::channel();
    let spoken = seen.clone();
    core.set_message_hooks(
        Some(Arc::new(move |event: &OverlayMessage| {
            seen.send(format!("{:?}", event.log)).unwrap();
            Ok(())
        })),
        Some(Arc::new(move |event: &SpokenMessage| {
            spoken.send(format!("{:?}", event.stage)).unwrap();
            Ok(())
        })),
    );
    let (_, stream) = websocket("127.0.0.1", run.websocket_port, Some("test-token"));
    let mut stream = stream.unwrap();
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id":"one","message":"hello"})));
    let outputs: Vec<String> = (0..3).map_while(|_| arrived.recv_timeout(Duration::from_secs(10)).ok()).collect();
    let event = read_text(&mut stream, Duration::from_secs(10));
    let fault = core.plugin_fault(p.id, &plugin);
    let sent = run.chatbox_text(Duration::from_millis(50));
    std::fs::write(&answer, "").unwrap();
    assert_eq!(outputs, ["Original", "Translated", "Large"]);
    assert_eq!(serde_json::from_str::<Value>(&event.unwrap()).unwrap()["message"], "hello");
    assert_eq!((fault, sent), (None, None), "the outputs came while the plugin was at work");
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["output_failures"], Value::Null, "{reply}");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("changed"));
    run.ui.stop();
}

const WATCH_PACE_SETTLE: Duration = Duration::from_millis(250);

#[test]
fn activating_workflow_with_different_translation_preset_pushes_feature_readiness_without_polling() {
    use astarot_core::controller::messages::plan::node_values::NodeValue;
    use astarot_core::controller::readiness::ENDPOINT;

    let fake = FakeProviders::start();
    fake.key("/deepl-free", &deepl_key());
    let services = Setup::default().services.with(|s| {
        s.translation.endpoints = Endpoints::all_at(&fake.url());
        s.translation.weight_available = Arc::new(|_| false);
    });
    let ui = Ui::with(Setup {
        services,
        saved: Some(json!({
            "AUTH_KEYS": { "DeepL_API": deepl_key() },
            "SELECTED_TAB_NO": "1",
            "SELECTED_TRANSLATION_ENGINES": { "1": "DeepL_API", "2": "CTranslate2", "3": "CTranslate2" },
        })),
        ..Setup::default()
    });
    let initial = ui.ready()[ENDPOINT].clone();
    assert_eq!(initial["translation"], json!({ "ready": true }), "{initial}");
    std::thread::sleep(WATCH_PACE_SETTLE);

    let core = ui.backend.core();
    let mut tab1_plan = core.default_project().duplicate("Provider preset".into());
    tab1_plan.tab = "1".into();
    let tab1_saved = core.save_project(tab1_plan).unwrap();

    let mut tab2_plan = core.default_project().duplicate("Local preset".into());
    let send = tab2_plan.graph.nodes.iter_mut().find(|node| node.id == "tx.send").unwrap();
    assert!(send.set_own(&NodeValue::Languages("2".into())));
    let tab2_saved = core.save_project(tab2_plan).unwrap();

    assert!(core.activate_workflow(tab1_saved.clone(), core.delivery_epoch()));
    std::thread::sleep(WATCH_PACE_SETTLE);

    let mark = ui.lines().len();
    assert!(core.activate_workflow(tab2_saved, core.delivery_epoch()));
    let blocked = ui.wait_endpoint(mark, ENDPOINT)["result"].clone();
    assert_eq!(
        blocked["translation"],
        json!({ "ready": false, "reason": "translation_model", "action": "translation" }),
        "{blocked}"
    );

    std::thread::sleep(WATCH_PACE_SETTLE);
    let mark = ui.lines().len();
    assert!(core.select_project(tab1_saved, core.delivery_epoch()));
    let restored = ui.wait_endpoint(mark, ENDPOINT)["result"].clone();
    assert_eq!(restored["translation"], json!({ "ready": true }), "{restored}");
    ui.stop();
}

#[test]
fn activating_workflow_with_different_tts_language_preset_pushes_feature_readiness_without_polling() {
    use astarot_core::controller::readiness::ENDPOINT;

    let dir = tempfile::tempdir().unwrap();
    let ja_file = dir.path().join("ja.gguf");
    std::fs::write(&ja_file, b"GGUFtest").unwrap();
    let ui = Ui::with(Setup {
        dir: Some(dir.path().to_path_buf()),
        saved: Some(json!({
            "SELECTED_TAB_NO": "1",
            "SELECTED_YOUR_LANGUAGES": {
                "1": { "1": { "language": "Japanese", "country": "Japan", "enable": true } },
                "2": { "1": { "language": "English", "country": "United States", "enable": true } },
                "3": { "1": { "language": "Japanese", "country": "Japan", "enable": true } },
            },
            "VOICE_SETTINGS": {
                "mode": "original",
                "mic_mode": "off",
                "routing": "external",
                "output_device": "Speakers",
                "japanese_engine": "speechcpp",
                "japanese_server": "bundled",
                "multilingual_server": "bundled",
            },
            "SPEECH_SERVER_SETTINGS": {
                "version": 1,
                "profiles": {
                    "japanese": { "model": ja_file.to_string_lossy() },
                    "multilingual": { "model": "" },
                },
            },
        })),
        ..Setup::default()
    });
    let initial = ui.ready()[ENDPOINT].clone();
    assert_eq!(initial["tts"], json!({ "ready": true }), "{initial}");

    let core = ui.backend.core();
    // The source language is the readiness input only on a direct wire.
    let mut direct = core.default_project();
    direct.graph.disconnect_edge("tx.send", "text", "tts.self", "text").unwrap();
    direct.graph.connect_ports("in.chat", "text", "tts.self", "text").unwrap();
    direct.sync_runtime_from_graph();
    let mut ja_plan = direct.duplicate("Japanese preset".into());
    ja_plan.tab = "1".into();
    let ja_saved = core.save_project(ja_plan).unwrap();

    let mut en_plan = direct.duplicate("English preset".into());
    en_plan.tab = "2".into();
    let en_saved = core.save_project(en_plan).unwrap();

    assert!(core.activate_workflow(ja_saved.clone(), core.delivery_epoch()));
    std::thread::sleep(WATCH_PACE_SETTLE);

    let mark = ui.lines().len();
    assert!(core.activate_workflow(en_saved, core.delivery_epoch()));
    let blocked = ui.wait_endpoint(mark, ENDPOINT)["result"].clone();
    assert_eq!(
        blocked["tts"],
        json!({ "ready": false, "reason": "tts_model", "action": "tts_models" }),
        "{blocked}"
    );

    std::thread::sleep(WATCH_PACE_SETTLE);
    let mark = ui.lines().len();
    assert!(core.select_project(ja_saved, core.delivery_epoch()));
    let restored = ui.wait_endpoint(mark, ENDPOINT)["result"].clone();
    assert_eq!(restored["tts"], json!({ "ready": true }), "{restored}");
    ui.stop();
}

#[cfg(unix)]
#[test]
fn plugin_sink_runs_without_delaying_chatbox_and_serial_chatbox_chain_transforms_in_order() {
    let run = start(json!({ "SEND_MESSAGE_TO_VRC": true }), None);
    let core = run.ui.backend.core().clone();
    let dir = tempfile::tempdir().unwrap();
    let sink_out = dir.path().join("sink.log");
    let sink_gate = dir.path().join("sink.go");
    let manifest = json!({
        "id": "org.example.stage3sink",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "stage3_plugin",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "step_a", "name": "Step A", "category": "transform", "kind": "text.final"},
            {"id": "step_b", "name": "Step B", "category": "transform", "kind": "text.final"},
            {"id": "slow_sink", "name": "Slow Sink", "category": "sink", "kind": "text.sink"}
        ]
    });
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("stage3_plugin"),
        format!(
            "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"slow_sink\"'; then\n  while [ ! -f '{}' ]; do /bin/sleep 0.02; done\n  printf '%s\\n' \"$line\" >> '{}'\n  printf '{{}}\\n'\n  exit 0\nfi\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"step_a\"'; then\n  printf '{{\"text\":\"A(%s)\"}}\\n' \"$text\"\nelse\n  printf '{{\"text\":\"B(%s)\"}}\\n' \"$text\"\nfi\n",
            sink_gate.display(),
            sink_out.display(),
        ),
    )
    .unwrap();
    let entry = core
        .install_plugin(&astarot_core::plugin::Candidate::read(dir.path()).unwrap(), None)
        .unwrap()
        .entry;

    let mut p = core.default_project().duplicate("stage3-sink-and-serial".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let step_a = p.graph.add_node("core.plugin", [200, 0]).unwrap();
    let step_b = p.graph.add_node("core.plugin", [400, 0]).unwrap();
    let cb = p.graph.add_node("core.chatbox", [600, 0]).unwrap();
    let sink = p.graph.add_node("core.plugin", [200, 180]).unwrap();
    let cb_node = p.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
    cb_node.confirm_consent();
    cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    cb_node.settings.insert("enabled".into(), json!(true));
    entry.bind_node(&mut p, &step_a, Some("step_a")).unwrap();
    entry.bind_node(&mut p, &step_b, Some("step_b")).unwrap();
    entry.bind_node(&mut p, &sink, Some("slow_sink")).unwrap();
    p.graph.connect_ports(&chat, "text", &step_a, "text").unwrap();
    p.graph.connect_ports(&step_a, "text", &step_b, "text").unwrap();
    p.graph.connect_ports(&step_b, "text", &cb, "text").unwrap();
    p.graph.connect_ports(&chat, "text", &sink, "text").unwrap();
    core.enable_plugin(&mut p, &step_a).unwrap();
    core.enable_plugin(&mut p, &step_b).unwrap();
    core.enable_plugin(&mut p, &sink).unwrap();
    let p = core.save_project(p).unwrap();
    assert!(core.select_project(p.clone(), core.delivery_epoch()));

    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "s3", "message": "hello"})));
    // Chatbox receives the 2-stage serial output while the slow sink is still blocked on sink_gate.
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("B(A(hello))"));
    assert!(!sink_out.exists(), "slow sink is still waiting while chatbox already sent");
    std::fs::write(&sink_gate, "go").unwrap();
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["output_failures"], Value::Null, "{reply}");
    let logged = std::fs::read_to_string(&sink_out).unwrap();
    assert!(logged.contains("\"hello\""), "sink received original final text: {logged}");
    run.ui.stop();
}

#[cfg(unix)]
#[test]
fn shared_upstream_plugin_deduplicates_across_fanout_and_cancels_sink_on_ocr_guard() {
    let run = start(json!({ "SEND_MESSAGE_TO_VRC": true }), None);
    let core = run.ui.backend.core().clone();
    let dir = tempfile::tempdir().unwrap();
    let xform_calls = dir.path().join("xform-calls.log");
    let sink1_log = dir.path().join("sink1.log");
    let sink2_log = dir.path().join("sink2.log");
    let ocr_sink_log = dir.path().join("ocr-sink.log");
    let ocr_started = dir.path().join("ocr-started.flag");
    let manifest = json!({
        "id": "org.example.fanoutcancel",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "fanout_plugin",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "shared", "name": "Shared", "category": "transform", "kind": "text.final"},
            {"id": "slow_ocr", "name": "Slow OCR", "category": "transform", "kind": "text.final"},
            {"id": "sink1", "name": "Sink 1", "category": "sink", "kind": "text.sink"},
            {"id": "sink2", "name": "Sink 2", "category": "sink", "kind": "text.sink"},
            {"id": "ocr_sink", "name": "OCR Sink", "category": "sink", "kind": "text.sink"}
        ]
    });
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("fanout_plugin"),
        format!(
            "#!/bin/sh\nline=$(/bin/cat)\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"shared\"'; then\n  /bin/sleep 0.08\n  printf 'call\\n' >> '{}'\n  printf '{{\"text\":\"SHARED(%s)\"}}\\n' \"$text\"\nelif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"slow_ocr\"'; then\n  printf 'started\\n' > '{}'\n  /bin/sleep 0.4\n  printf '{{\"text\":\"OCR(%s)\"}}\\n' \"$text\"\nelif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"sink1\"'; then\n  printf '%s\\n' \"$text\" >> '{}'\n  printf '{{}}\\n'\nelif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"sink2\"'; then\n  printf '%s\\n' \"$text\" >> '{}'\n  printf '{{}}\\n'\nelse\n  printf '%s\\n' \"$text\" >> '{}'\n  printf '{{}}\\n'\nfi\n",
            xform_calls.display(),
            ocr_started.display(),
            sink1_log.display(),
            sink2_log.display(),
            ocr_sink_log.display(),
        ),
    )
    .unwrap();
    let entry = core
        .install_plugin(&astarot_core::plugin::Candidate::read(dir.path()).unwrap(), None)
        .unwrap()
        .entry;

    let mut p = core.default_project().duplicate("fanout-and-ocr-cancel".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let shared = p.graph.add_node("core.plugin", [200, 0]).unwrap();
    let cb = p.graph.add_node("core.chatbox", [450, 0]).unwrap();
    let s1 = p.graph.add_node("core.plugin", [450, 120]).unwrap();
    let s2 = p.graph.add_node("core.plugin", [450, 240]).unwrap();
    let ocr = p.graph.add_node("core.ocr", [0, 360]).unwrap();
    let slow_ocr = p.graph.add_node("core.plugin", [200, 360]).unwrap();
    let ocr_sink = p.graph.add_node("core.plugin", [450, 360]).unwrap();
    let cb_node = p.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
    cb_node.confirm_consent();
    cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    cb_node.settings.insert("enabled".into(), json!(true));
    entry.bind_node(&mut p, &shared, Some("shared")).unwrap();
    entry.bind_node(&mut p, &s1, Some("sink1")).unwrap();
    entry.bind_node(&mut p, &s2, Some("sink2")).unwrap();
    entry.bind_node(&mut p, &slow_ocr, Some("slow_ocr")).unwrap();
    entry.bind_node(&mut p, &ocr_sink, Some("ocr_sink")).unwrap();
    p.graph.connect_ports(&chat, "text", &shared, "text").unwrap();
    p.graph.connect_ports(&shared, "text", &cb, "text").unwrap();
    p.graph.connect_ports(&shared, "text", &s1, "text").unwrap();
    p.graph.connect_ports(&shared, "text", &s2, "text").unwrap();
    p.graph.connect_ports(&ocr, "text", &slow_ocr, "text").unwrap();
    p.graph.connect_ports(&slow_ocr, "text", &ocr_sink, "text").unwrap();
    for nid in [&shared, &s1, &s2, &slow_ocr, &ocr_sink] {
        core.enable_plugin(&mut p, nid).unwrap();
    }
    let p = core.save_project(p).unwrap();
    assert!(core.select_project(p.clone(), core.delivery_epoch()));

    // 1. Shared upstream P fans out to chatbox + sink1 + sink2: P runs ONCE with zero Fault::Busy.
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "fan1", "message": "hi"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["output_failures"], Value::Null, "{reply}");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("SHARED(hi)"));
    assert_eq!(std::fs::read_to_string(&sink1_log).unwrap().trim(), "SHARED(hi)");
    assert_eq!(std::fs::read_to_string(&sink2_log).unwrap().trim(), "SHARED(hi)");
    let calls = std::fs::read_to_string(&xform_calls).unwrap();
    assert_eq!(calls.lines().count(), 1, "shared upstream plugin must execute once per message: {calls}");
    assert_eq!(core.plugin_fault(p.id, &shared), None);

    // 1b. With a custom chatbox message prefix, chatbox formatting applies at the sink boundary
    // so shared upstream P still executes ONCE for the message instead of running twice.
    let mut format_parts = core.config().read_json(astarot_core::config::keys::SEND_MESSAGE_FORMAT_PARTS);
    format_parts["message"]["prefix"] = json!(">");
    core.config().set("SEND_MESSAGE_FORMAT_PARTS", format_parts).unwrap();
    let _ = std::fs::remove_file(&xform_calls);
    let _ = std::fs::remove_file(&sink1_log);
    let _ = std::fs::remove_file(&sink2_log);
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "fan2", "message": "prefixed"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["output_failures"], Value::Null, "{reply}");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some(">SHARED(prefixed)"));
    assert_eq!(std::fs::read_to_string(&sink1_log).unwrap().trim(), "SHARED(prefixed)");
    assert_eq!(std::fs::read_to_string(&sink2_log).unwrap().trim(), "SHARED(prefixed)");
    let calls = std::fs::read_to_string(&xform_calls).unwrap();
    assert_eq!(
        calls.lines().count(),
        1,
        "shared upstream plugin must still execute once when chatbox prefix is configured: {calls}"
    );
    assert_eq!(core.plugin_fault(p.id, &shared), None);

    // 2. Cancelling an OCR message mid-flight aborts the sink chain without running ocr_sink or faulting.
    core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let alive_guard = std::sync::Arc::clone(&alive);
    let ocr_core = core.clone();
    let deliver = std::thread::spawn(move || {
        ocr_core.deliver_transcription(
            Source::Ocr,
            heard("screen text", "English"),
            Some(std::sync::Arc::new(move || {
                alive_guard.load(std::sync::atomic::Ordering::Acquire)
            })),
        );
    });
    let wait_deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !ocr_started.exists() && std::time::Instant::now() < wait_deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ocr_started.exists(), "slow_ocr started");
    alive.store(false, std::sync::atomic::Ordering::Release);
    deliver.join().unwrap();
    assert!(!ocr_sink_log.exists(), "cancelled OCR message must not invoke downstream sink");
    assert_eq!(core.plugin_fault(p.id, &slow_ocr), None);
    assert_eq!(core.plugin_fault(p.id, &ocr_sink), None);
    run.ui.stop();
}

#[cfg(unix)]
#[test]
fn plugin_before_caption_transforms_overlay_runs_async_and_never_falls_back_on_failure_or_filter() {
    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "OVERLAY_LARGE_LOG": true,
            "MIC_WORD_FILTER": ["secret"],
        }),
        None,
    );
    let core = run.ui.backend.core().clone();
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("cap.go");
    let manifest = json!({
        "id": "org.example.cap",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "cap_plugin",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "cap_ok", "name": "Cap OK", "category": "transform", "kind": "text.final"},
            {"id": "cap_filter", "name": "Cap Filter", "category": "transform", "kind": "text.final"},
            {"id": "cap_fail", "name": "Cap Fail", "category": "transform", "kind": "text.final"}
        ]
    });
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("cap_plugin"),
        format!(
            "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"cap_fail\"'; then\n  exit 1\nfi\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"cap_filter\"'; then\n  printf '{{\"text\":\"contains secret\"}}\\n'\n  exit 0\nfi\nwhile [ ! -f '{}' ]; do /bin/sleep 0.02; done\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nprintf '{{\"text\":\"[CAP] %s\"}}\\n' \"$text\"\n",
            gate.display(),
        ),
    )
    .unwrap();
    let entry = core
        .install_plugin(&astarot_core::plugin::Candidate::read(dir.path()).unwrap(), None)
        .unwrap()
        .entry;

    let build = |declared: &str| {
        let mut p = core.default_project().duplicate(format!("cap-{declared}"));
        p.graph.nodes.clear();
        p.graph.edges.clear();
        let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
        let cap_plug = p.graph.add_node("core.plugin", [200, 0]).unwrap();
        let caption = p.graph.add_node("core.caption", [450, 0]).unwrap();
        let cb = p.graph.add_node("core.chatbox", [450, 180]).unwrap();
        let cb_node = p.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
        cb_node.confirm_consent();
        cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
        cb_node.settings.insert("enabled".into(), json!(true));
        entry.bind_node(&mut p, &cap_plug, Some(declared)).unwrap();
        p.graph.connect_ports(&chat, "text", &cap_plug, "text").unwrap();
        p.graph.connect_ports(&cap_plug, "text", &caption, "text").unwrap();
        p.graph.connect_ports(&chat, "text", &cb, "text").unwrap();
        core.enable_plugin(&mut p, &cap_plug).unwrap();
        core.save_project(p).unwrap()
    };

    // 1. Slow caption plugin transforms overlay & desktop caption without delaying chatbox.
    let (overlay_tx, overlay_rx) = channel();
    core.set_message_hooks(
        Some(Arc::new(move |event: &OverlayMessage| {
            overlay_tx.send(event.clone()).unwrap();
            Ok(())
        })),
        None,
    );
    let p_ok = build("cap_ok");
    assert!(core.select_project(p_ok, core.delivery_epoch()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "c1", "message": "hello"})));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("hello"));
    assert!(overlay_rx.try_recv().is_err(), "caption waits for plugin while chatbox already sent");
    std::fs::write(&gate, "go").unwrap();
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["output_failures"], Value::Null, "{reply}");
    assert_eq!(reply["result"]["caption_text"], json!("[CAP] hello"));
    let shown = overlay_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(shown.message.as_deref(), Some("[CAP] hello"));

    // 2. Word-filtered caption plugin result suppresses overlay & desktop caption (no original fallback).
    let p_filter = build("cap_filter");
    assert!(core.select_project(p_filter, core.delivery_epoch()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "c2", "message": "clean"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["desktop_caption"], json!(false), "{reply}");
    assert!(reply["result"]["output_failures"].as_array().is_some_and(|a| a.iter().any(|f| f["output"] == "caption")));
    assert!(overlay_rx.try_recv().is_err(), "filtered caption must not draw original text");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("clean"));

    // 3. Failing caption plugin suppresses overlay & desktop caption while chatbox still delivers.
    let p_fail = build("cap_fail");
    assert!(core.select_project(p_fail, core.delivery_epoch()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "c3", "message": "safe"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["desktop_caption"], json!(false), "{reply}");
    assert!(overlay_rx.try_recv().is_err(), "failed caption must not draw original text");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("safe"));
    run.ui.stop();
}

#[cfg(unix)]
#[test]
fn caption_plugin_preserves_multitarget_slots_and_regenerates_readings() {
    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": false,
            "OVERLAY_LARGE_LOG": true,
            "CONVERT_MESSAGE_TO_HIRAGANA": true,
            "CONVERT_MESSAGE_TO_ROMAJI": true,
            "SELECTED_TARGET_LANGUAGES": {
                "1": {
                    "1": { "language": "English", "country": "United States", "enable": true },
                    "2": { "language": "French", "country": "France", "enable": true },
                    "3": { "language": "Japanese", "country": "Japan", "enable": false }
                }
            }
        }),
        Some(Arc::new(Dictionary)),
    );
    run.translate_with_deepl();
    let core = run.ui.backend.core().clone();
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({
        "id": "org.example.capslots",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "capslots",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "to_ja", "name": "To Ja", "category": "transform", "kind": "text.final"},
            {"id": "tag_slot", "name": "Tag Slot", "category": "transform", "kind": "text.final"}
        ]
    });
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("capslots"),
        "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"to_ja\"'; then\n  printf '{\"text\":\"日本語です\"}\\n'\nelse\n  text=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\n  printf '{\"text\":\"SLOT(%s)\"}\\n' \"$text\"\nfi\n",
    )
    .unwrap();
    let entry = core
        .install_plugin(&astarot_core::plugin::Candidate::read(dir.path()).unwrap(), None)
        .unwrap()
        .entry;

    let (overlay_tx, overlay_rx) = channel();
    core.set_message_hooks(
        Some(Arc::new(move |event: &OverlayMessage| {
            overlay_tx.send(event.clone()).unwrap();
            Ok(())
        })),
        None,
    );

    // 1. Pre-translate caption plugin replaces Japanese text -> readings regenerate for the new text.
    run.ui.ok("/set/disable/translation", None);
    let mut p1 = core.default_project().duplicate("cap-readings".into());
    p1.graph.nodes.clear();
    p1.graph.edges.clear();
    let chat = p1.graph.add_node("core.chat", [0, 0]).unwrap();
    let plugin = p1.graph.add_node("core.plugin", [200, 0]).unwrap();
    let caption = p1.graph.add_node("core.caption", [400, 0]).unwrap();
    entry.bind_node(&mut p1, &plugin, Some("to_ja")).unwrap();
    p1.graph.connect_ports(&chat, "text", &plugin, "text").unwrap();
    p1.graph.connect_ports(&plugin, "text", &caption, "text").unwrap();
    core.enable_plugin(&mut p1, &plugin).unwrap();
    let p1 = core.save_project(p1).unwrap();
    assert!(core.select_project(p1, core.delivery_epoch()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "r1", "message": "元テキスト"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["caption_text"], json!("日本語です"));
    let shown = overlay_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(shown.message.as_deref(), Some("日本語です"));
    assert_eq!(
        shown.transliteration_message,
        json!([
            { "orig": "日本語", "hira": "にほんご", "hepburn": "nihongo" },
            { "orig": "です", "hira": "です", "hepburn": "desu" },
        ])
    );

    // 2. Post-translate caption plugin with 2 target slots keeps 2 distinct transformed slots.
    let mut p2 = core.default_project().duplicate("cap-multitarget".into());
    p2.graph.nodes.clear();
    p2.graph.edges.clear();
    let chat = p2.graph.add_node("core.chat", [0, 0]).unwrap();
    let tx = p2.graph.add_node("core.translate", [200, 0]).unwrap();
    p2.graph.nodes.iter_mut().find(|n| n.id == tx).unwrap().settings.insert("translate".into(), json!(true));
    let plugin = p2.graph.add_node("core.plugin", [400, 0]).unwrap();
    let caption = p2.graph.add_node("core.caption", [600, 0]).unwrap();
    entry.bind_node(&mut p2, &plugin, Some("tag_slot")).unwrap();
    p2.graph.connect_ports(&chat, "text", &tx, "text").unwrap();
    p2.graph.connect_ports(&tx, "text", &plugin, "text").unwrap();
    p2.graph.connect_ports(&plugin, "text", &caption, "text").unwrap();
    core.enable_plugin(&mut p2, &plugin).unwrap();
    let p2 = core.save_project(p2).unwrap();
    assert!(core.select_project(p2, core.delivery_epoch()));
    run.ui.ok("/set/enable/translation", None);
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "r2", "message": "hello"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(
        reply["result"]["caption_translations"],
        json!([
            { "message": "SLOT(deepl-free:EN-US:hello)", "transliteration": [] },
            { "message": "SLOT(deepl-free:FR:hello)", "transliteration": [] },
        ])
    );
    let shown = overlay_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        shown.translations,
        vec![
            "SLOT(deepl-free:EN-US:hello)".to_string(),
            "SLOT(deepl-free:FR:hello)".to_string(),
        ]
    );
    assert_eq!(shown.languages["1"]["language"], json!("English"));
    assert_eq!(shown.languages["2"]["language"], json!("French"));
    run.ui.stop();
}

#[cfg(unix)]
#[test]
fn pre_and_post_translate_plugin_pipeline_transforms_and_stops_branch_on_pre_failure() {
    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "SEND_ONLY_TRANSLATED_MESSAGES": true,
        }),
        None,
    );
    run.translate_with_deepl();
    run.ui.ok("/set/disable/translation", None);
    let core = run.ui.backend.core().clone();
    let dir = tempfile::tempdir().unwrap();
    let sink_log = dir.path().join("direct-sink.log");
    let manifest = json!({
        "id": "org.example.txpipe",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "txpipe",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "pre", "name": "Pre", "category": "transform", "kind": "text.final"},
            {"id": "pre_fail", "name": "Pre Fail", "category": "transform", "kind": "text.final"},
            {"id": "post", "name": "Post", "category": "transform", "kind": "text.final"},
            {"id": "direct_sink", "name": "Direct Sink", "category": "sink", "kind": "text.sink"}
        ]
    });
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("txpipe"),
        format!(
            "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"pre_fail\"'; then\n  exit 1\nfi\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"direct_sink\"'; then\n  printf '%s\\n' \"$line\" >> '{}'\n  printf '{{}}\\n'\n  exit 0\nfi\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"pre\"'; then\n  printf '{{\"text\":\"PRE(%s)\"}}\\n' \"$text\"\nelse\n  printf '{{\"text\":\"POST(%s)\"}}\\n' \"$text\"\nfi\n",
            sink_log.display(),
        ),
    )
    .unwrap();
    let entry = core
        .install_plugin(&astarot_core::plugin::Candidate::read(dir.path()).unwrap(), None)
        .unwrap()
        .entry;

    let build = |pre_node: &str| {
        let mut p = core.default_project().duplicate(format!("tx-{pre_node}"));
        p.graph.nodes.clear();
        p.graph.edges.clear();
        let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
        let pre = p.graph.add_node("core.plugin", [180, 0]).unwrap();
        let tx = p.graph.add_node("core.translate", [360, 0]).unwrap();
        p.graph
            .nodes
            .iter_mut()
            .find(|n| n.id == tx)
            .unwrap()
            .settings
            .insert("translate".into(), json!(true));
        let post = p.graph.add_node("core.plugin", [540, 0]).unwrap();
        let cb = p.graph.add_node("core.chatbox", [720, 0]).unwrap();
        let cb_node = p.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
        cb_node.confirm_consent();
        cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
        cb_node.settings.insert("enabled".into(), json!(true));
        let sink = p.graph.add_node("core.plugin", [180, 180]).unwrap();
        entry.bind_node(&mut p, &pre, Some(pre_node)).unwrap();
        entry.bind_node(&mut p, &post, Some("post")).unwrap();
        entry.bind_node(&mut p, &sink, Some("direct_sink")).unwrap();
        p.graph.connect_ports(&chat, "text", &pre, "text").unwrap();
        p.graph.connect_ports(&pre, "text", &tx, "text").unwrap();
        p.graph.connect_ports(&tx, "text", &post, "text").unwrap();
        p.graph.connect_ports(&post, "text", &cb, "text").unwrap();
        p.graph.connect_ports(&chat, "text", &sink, "text").unwrap();
        core.enable_plugin(&mut p, &pre).unwrap();
        core.enable_plugin(&mut p, &post).unwrap();
        core.enable_plugin(&mut p, &sink).unwrap();
        core.save_project(p).unwrap()
    };

    // 1. Pre-translate -> DeepL -> Post-translate -> Chatbox runs end-to-end in order.
    let p_ok = build("pre");
    assert!(core.select_project(p_ok, core.delivery_epoch()));
    run.ui.ok("/set/enable/translation", None);
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "tx1", "message": "hello"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["output_failures"], Value::Null, "{reply}");
    assert_eq!(
        run.chatbox_text(Duration::from_secs(5)).as_deref(),
        Some("POST(deepl-free:EN-US:PRE(hello))")
    );

    // 2. Failing pre-translate plugin withholds translated chatbox without fallback, while the
    // independent direct sink sibling still receives the original text.
    run.ui.ok("/set/disable/translation", None);
    let _ = std::fs::remove_file(&sink_log);
    let p_fail = build("pre_fail");
    assert!(core.select_project(p_fail, core.delivery_epoch()));
    run.ui.ok("/set/enable/translation", None);
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "tx2", "message": "hello"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert!(
        reply["result"]["output_failures"]
            .as_array()
            .is_some_and(|a| a.iter().any(|f| f["output"] == "translation")),
        "{reply}"
    );
    assert_eq!(
        run.chatbox_text(Duration::from_millis(200)),
        None,
        "failed pre-translate plugin must not fall back to sending original text to chatbox"
    );
    let logged = std::fs::read_to_string(&sink_log).unwrap();
    assert!(logged.contains("\"hello\""), "independent sibling sink still ran: {logged}");
    run.ui.stop();
}

#[cfg(unix)]
#[test]
fn pre_translate_failure_suppresses_translated_caption_and_removing_pre_plugin_withholds_pending_post_output() {
    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "SEND_ONLY_TRANSLATED_MESSAGES": true,
            "OVERLAY_LARGE_LOG": true,
        }),
        None,
    );
    run.translate_with_deepl();
    run.ui.ok("/set/disable/translation", None);
    let core = run.ui.backend.core().clone();
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let write_prog = |dir: &std::path::Path, id: &str, script: &str| {
        let manifest = json!({
            "id": id,
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": "prog",
            "protocol": 1,
            "kind": "text.final"
        });
        std::fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(dir.join("prog"), script).unwrap();
        core.install_plugin(&astarot_core::plugin::Candidate::read(dir).unwrap(), None)
            .unwrap()
            .entry
    };
    let entry_a = write_prog(
        dir_a.path(),
        "org.example.prea",
        "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q 'failme'; then exit 1; fi\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nprintf '{\"text\":\"A(%s)\"}\\n' \"$text\"\n",
    );
    let entry_b = write_prog(
        dir_b.path(),
        "org.example.postb",
        "#!/bin/sh\nline=$(/bin/cat)\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nprintf '{\"text\":\"B(%s)\"}\\n' \"$text\"\n",
    );

    let (overlay_tx, overlay_rx) = channel();
    core.set_message_hooks(
        Some(Arc::new(move |event: &OverlayMessage| {
            overlay_tx.send(event.clone()).unwrap();
            Ok(())
        })),
        None,
    );

    // 1. chat -> pre_a -> translate -> caption (NO post-translate caption plugin):
    // when pre_a fails, translated caption must be suppressed (both overlay and desktop_caption).
    let mut p = core.default_project().duplicate("pre-fail-caption-and-guard".into());
    p.graph.nodes.clear();
    p.graph.edges.clear();
    let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let pre = p.graph.add_node("core.plugin", [180, 0]).unwrap();
    let tx = p.graph.add_node("core.translate", [360, 0]).unwrap();
    p.graph
        .nodes
        .iter_mut()
        .find(|n| n.id == tx)
        .unwrap()
        .settings
        .insert("translate".into(), json!(true));
    let post = p.graph.add_node("core.plugin", [540, 0]).unwrap();
    let cb = p.graph.add_node("core.chatbox", [720, 0]).unwrap();
    let cb_node = p.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
    cb_node.confirm_consent();
    cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    cb_node.settings.insert("enabled".into(), json!(true));
    let cap = p.graph.add_node("core.caption", [540, 180]).unwrap();
    entry_a.bind(&mut p, &pre).unwrap();
    entry_b.bind(&mut p, &post).unwrap();
    p.graph.connect_ports(&chat, "text", &pre, "text").unwrap();
    p.graph.connect_ports(&pre, "text", &tx, "text").unwrap();
    p.graph.connect_ports(&tx, "text", &post, "text").unwrap();
    p.graph.connect_ports(&post, "text", &cb, "text").unwrap();
    p.graph.connect_ports(&tx, "text", &cap, "text").unwrap();
    core.enable_plugin(&mut p, &pre).unwrap();
    core.enable_plugin(&mut p, &post).unwrap();
    let p = core.save_project(p).unwrap();
    assert!(core.select_project(p.clone(), core.delivery_epoch()));
    run.ui.ok("/set/enable/translation", None);

    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "pf1", "message": "failme"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["desktop_caption"], json!(false), "{reply}");
    assert!(overlay_rx.try_recv().is_err(), "failed pre-translate must not draw raw text on translated caption");

    // 1b. When chat -> caption is a direct untranslated branch in parallel with
    // chat -> pre_a -> translate -> chatbox, pre_a failure must NOT suppress the direct caption.
    run.ui.ok("/set/disable/translation", None);
    let mut p_direct = core.default_project().duplicate("pre-fail-direct-caption".into());
    p_direct.graph.nodes.clear();
    p_direct.graph.edges.clear();
    let d_chat = p_direct.graph.add_node("core.chat", [0, 0]).unwrap();
    let d_pre = p_direct.graph.add_node("core.plugin", [180, 0]).unwrap();
    let d_tx = p_direct.graph.add_node("core.translate", [360, 0]).unwrap();
    p_direct
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == d_tx)
        .unwrap()
        .settings
        .insert("translate".into(), json!(true));
    let d_cb = p_direct.graph.add_node("core.chatbox", [540, 0]).unwrap();
    let d_cb_node = p_direct.graph.nodes.iter_mut().find(|n| n.id == d_cb).unwrap();
    d_cb_node.confirm_consent();
    d_cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
    d_cb_node.settings.insert("enabled".into(), json!(true));
    let d_cap = p_direct.graph.add_node("core.caption", [360, 180]).unwrap();
    entry_a.bind(&mut p_direct, &d_pre).unwrap();
    p_direct.graph.connect_ports(&d_chat, "text", &d_pre, "text").unwrap();
    p_direct.graph.connect_ports(&d_pre, "text", &d_tx, "text").unwrap();
    p_direct.graph.connect_ports(&d_tx, "text", &d_cb, "text").unwrap();
    p_direct.graph.connect_ports(&d_chat, "text", &d_cap, "text").unwrap();
    core.enable_plugin(&mut p_direct, &d_pre).unwrap();
    let p_direct = core.save_project(p_direct).unwrap();
    assert!(core.select_project(p_direct, core.revoke_delivery()));
    run.ui.ok("/set/enable/translation", None);

    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "pf1b", "message": "failme"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_ne!(reply["result"]["desktop_caption"], json!(false), "{reply}");
    let shown = overlay_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(shown.message.as_deref(), Some("failme"));

    // 2. Re-select the workflow to clear the prior exit fault, then remove pre-translate plugin A
    // while post-translate plugin B is waiting on OSC lock -> pending chatbox output is withheld.
    run.ui.ok("/set/disable/translation", None);
    assert!(core.select_project(p, core.revoke_delivery()));
    run.ui.ok("/set/enable/translation", None);
    let osc = run.osc.last();
    osc.hold_sends(true);
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "pf2", "message": "hello"})));
    eventually("post-translate output waiting for OSC", || {
        osc.sends_waiting.load(std::sync::atomic::Ordering::SeqCst) == 1
    });
    core.remove_plugin(&entry_a).unwrap();
    osc.hold_sends(false);
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(
        run.chatbox_text(Duration::from_millis(150)),
        None,
        "removing pre-translate plugin A must withhold pending output from post-translate plugin B"
    );
    assert!(
        reply["result"]["output_failures"]
            .as_array()
            .is_some_and(|a| a.iter().any(|f| f["output"] == "osc")),
        "{reply}"
    );
    run.ui.stop();
}

#[cfg(unix)]
#[test]
fn plugin_before_tts_transforms_speech_runs_async_and_never_falls_back_on_filter_failure_or_stop() {
    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "MIC_WORD_FILTER": ["forbidden"],
        }),
        None,
    );
    let core = run.ui.backend.core().clone();
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("tts.go");
    let manifest = json!({
        "id": "org.example.ttsplugin",
        "version": "1",
        "license": "MIT",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "program": "tts_plugin",
        "protocol": 2,
        "kind": "text.final",
        "nodes": [
            {"id": "tts_ok", "name": "TTS OK", "category": "transform", "kind": "text.final"},
            {"id": "tts_filter", "name": "TTS Filter", "category": "transform", "kind": "text.final"},
            {"id": "tts_fail", "name": "TTS Fail", "category": "transform", "kind": "text.final"},
            {"id": "tts_hang", "name": "TTS Hang", "category": "transform", "kind": "text.final"}
        ]
    });
    std::fs::write(dir.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("tts_plugin"),
        format!(
            "#!/bin/sh\nline=$(/bin/cat)\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"tts_fail\"'; then\n  exit 1\nfi\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"tts_hang\"'; then\n  /bin/sleep 10\n  printf '{{\"text\":\"late\"}}\\n'\n  exit 0\nfi\nif printf '%s' \"$line\" | /bin/grep -q '\"node\":\"tts_filter\"'; then\n  printf '{{\"text\":\"contains forbidden\"}}\\n'\n  exit 0\nfi\nwhile [ ! -f '{}' ]; do /bin/sleep 0.02; done\ntext=$(printf '%s' \"$line\" | /bin/sed -n 's/.*\"text\":\"\\([^\"]*\\)\".*/\\1/p')\nprintf '{{\"text\":\"[SPEAK] %s\"}}\\n' \"$text\"\n",
            gate.display(),
        ),
    )
    .unwrap();
    let entry = core
        .install_plugin(&astarot_core::plugin::Candidate::read(dir.path()).unwrap(), None)
        .unwrap()
        .entry;

    let build = |declared: &str| {
        let mut p = core.default_project().duplicate(format!("tts-{declared}"));
        p.graph.nodes.clear();
        p.graph.edges.clear();
        let chat = p.graph.add_node("core.chat", [0, 0]).unwrap();
        let plug = p.graph.add_node("core.plugin", [200, 0]).unwrap();
        let tts = p.graph.add_node("core.tts.speechcpp", [450, 0]).unwrap();
        let vmic = p.graph.add_node("core.output", [700, 0]).unwrap();
        let cb = p.graph.add_node("core.chatbox", [450, 180]).unwrap();
        let cb_node = p.graph.nodes.iter_mut().find(|n| n.id == cb).unwrap();
        cb_node.confirm_consent();
        cb_node.settings.insert("guard".into(), json!("confirm_and_filter"));
        cb_node.settings.insert("enabled".into(), json!(true));
        entry.bind_node(&mut p, &plug, Some(declared)).unwrap();
        p.graph.connect_ports(&chat, "text", &plug, "text").unwrap();
        p.graph.connect_ports(&plug, "text", &tts, "text").unwrap();
        p.graph.connect_ports(&tts, "audio", &vmic, "audio").unwrap();
        p.graph.connect_ports(&chat, "text", &cb, "text").unwrap();
        core.enable_plugin(&mut p, &plug).unwrap();
        core.save_project(p).unwrap()
    };

    let (speech_tx, speech_rx) = channel();
    core.set_message_hooks(
        None,
        Some(Arc::new(move |event: &SpokenMessage| {
            speech_tx.send(event.clone()).unwrap();
            Ok(())
        })),
    );

    // 1. Slow pre-TTS plugin transforms spoken text asynchronously without blocking chatbox.
    let p_ok = build("tts_ok");
    assert!(core.select_project(p_ok, core.delivery_epoch()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "t1", "message": "hello"})));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("hello"));
    assert!(speech_rx.try_recv().is_err(), "speech waits for plugin while chatbox already sent");
    std::fs::write(&gate, "go").unwrap();
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(reply["result"]["output_failures"], Value::Null, "{reply}");
    let spoken = speech_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(spoken.stage, SpeechStage::Original);
    assert_eq!(spoken.message, "[SPEAK] hello");
    assert!(speech_rx.try_recv().is_err(), "no extra untransformed speech event");

    // 2. Word-filtered result before TTS stops the branch without speaking original text.
    let p_filter = build("tts_filter");
    assert!(core.select_project(p_filter, core.delivery_epoch()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "t2", "message": "clean"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert!(
        reply["result"]["output_failures"]
            .as_array()
            .is_some_and(|a| a.iter().any(|f| f["output"] == "tts")),
        "{reply}"
    );
    assert!(speech_rx.try_recv().is_err(), "filtered TTS plugin must not speak original text");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("clean"));

    // 3. Failing pre-TTS plugin stops the branch without speaking original text.
    let p_fail = build("tts_fail");
    assert!(core.select_project(p_fail, core.delivery_epoch()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "t3", "message": "safe"})));
    let reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert!(
        reply["result"]["output_failures"]
            .as_array()
            .is_some_and(|a| a.iter().any(|f| f["output"] == "tts")),
        "{reply}"
    );
    assert!(speech_rx.try_recv().is_err(), "failed TTS plugin must not speak original text");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("safe"));

    // 4. Stop All immediately terminates a running pre-TTS plugin and queues no speech.
    let p_hang = build("tts_hang");
    assert!(core.select_project(p_hang, core.delivery_epoch()));
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "t4", "message": "stopme"})));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("stopme"));
    let stop_started = std::time::Instant::now();
    core.stop_plugins();
    let _reply = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert!(stop_started.elapsed() < Duration::from_secs(2), "stop_plugins reaped hanging pre-TTS child promptly");
    assert!(speech_rx.try_recv().is_err(), "stopped pre-TTS plugin must not queue speech");
    run.ui.stop();
}

#[cfg(target_os = "linux")]
#[test]
fn trimasel_input_receives_text_over_local_ipc_and_flows_to_speech_and_utilities() {
    use astarot_core::controller::messages::plan::free_graph::{
        TEXT_REPLACE_KIND, TRIMASEL_INPUT_KIND,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::process::Command;

    // Give just this process a private discovery directory. Never touch a real runtime dir.
    if std::env::var_os("ASTAROT_TEST_TRIMASEL_INPUT_CHILD").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "trimasel_input_receives_text_over_local_ipc_and_flows_to_speech_and_utilities",
            ])
            .env("ASTAROT_TEST_TRIMASEL_INPUT_CHILD", "1")
            .env("XDG_RUNTIME_DIR", dir.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let socket_path = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap())
        .join("astarot/trimasel-input.sock");
    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
            "OVERLAY_LARGE_LOG": true,
        }),
        None,
    );
    let core = run.ui.backend.core();

    // Capture spoken messages and captions emitted by downstream workflow nodes.
    let (speech_tx, speech_rx) = std::sync::mpsc::channel::<(SpeechStage, String, String)>();
    let (overlay_tx, overlay_rx) = std::sync::mpsc::channel::<String>();
    core.set_message_hooks(
        Some(Arc::new(move |msg: &OverlayMessage| {
            let _ = overlay_tx.send(msg.message.clone().unwrap_or_default());
            Ok(())
        })),
        Some(Arc::new(move |spoken: &SpokenMessage| {
            let _ = speech_tx.send((spoken.stage, spoken.kind.to_owned(), spoken.message.clone()));
            Ok(())
        })),
    );

    // Before applying a workflow with an enabled TRIMASEL input node, no socket exists.
    assert!(!core.trimasel_receiver_active());
    assert!(!socket_path.exists());

    // Build workflow: core.trimasel_input -> core.text_replace ("犬"->"猫") -> tts.self + out.caption
    // Deliberately NOT wired to out.chatbox so VRChat Chatbox must receive nothing.
    let mut project = core.default_project().duplicate("TRIMASEL to Speech".into());
    let trimasel = project.graph.add_node(TRIMASEL_INPUT_KIND, [0, 0]).unwrap();
    let replace = project.graph.add_node(TEXT_REPLACE_KIND, [160, 0]).unwrap();
    let replace_node = project.graph.nodes.iter_mut().find(|n| n.id == replace).unwrap();
    assert!(replace_node.set_own(&NodeValue::TextFind("犬".into())));
    assert!(replace_node.set_own(&NodeValue::TextReplace("猫".into())));
    project.graph.connect_ports(&trimasel, "text", &replace, "text").unwrap();
    project.graph.connect_ports(&replace, "text", "tts.self", "text").unwrap();
    project.graph.connect_ports(&replace, "text", "out.caption", "text").unwrap();

    // Saving & applying while disabled must NOT bind the receiver socket.
    let saved_off = core.save_project(project.clone()).unwrap();
    assert!(core.select_project(saved_off, core.revoke_delivery()));
    assert!(!core.trimasel_receiver_active());
    assert!(!socket_path.exists());

    // Enabling and applying binds the OS-native local IPC socket.
    project.graph.set_node_enabled(&trimasel, true).unwrap();
    let saved_on = core.save_project(project).unwrap();
    assert!(core.select_project(saved_on, core.revoke_delivery()));
    assert!(core.trimasel_receiver_active());
    assert!(socket_path.exists());

    // Simulate TRIMASEL sending confirmed text over Protocol 2.
    let send_from_trimasel = |payload: Value| -> (Value, Value) {
        let mut stream = UnixStream::connect(&socket_path).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        stream.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut ready = String::new();
        reader.read_line(&mut ready).unwrap();
        let ready: Value = serde_json::from_str(&ready).unwrap();
        writeln!(stream, "{payload}").unwrap();
        stream.flush().unwrap();
        let mut ack = String::new();
        reader.read_line(&mut ack).unwrap();
        let ack: Value = serde_json::from_str(&ack).unwrap();
        (ready, ack)
    };

    // Enable legacy conversation log to verify TRIMASEL input does not leak into unwired legacy logs.
    let _ = core.config().write(astarot_core::config::keys::LOGGER_FEATURE, true);

    let (ready, ack) = send_from_trimasel(json!({"kind": "input", "text": "犬が好き"}));
    assert_eq!(ready, json!({"protocol": 2, "ready": true}));
    assert_eq!(ack, json!({"ok": true}));

    // Verify text flowed through the utility node to speech synthesis and caption overlay.
    let (stage, kind, spoken_text) = speech_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(stage, SpeechStage::Original);
    assert_eq!(kind, "trimasel_input");
    assert_eq!(spoken_text, "猫が好き");
    assert_eq!(overlay_rx.recv_timeout(Duration::from_secs(5)).unwrap(), "猫が好き");
    // Not wired to Chatbox -> Chatbox must receive nothing.
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    // Unwired legacy conversation log must not contain TRIMASEL text.
    let logs_dir = core.config().read(astarot_core::config::keys::PATH_LOGS);
    if let Ok(entries) = std::fs::read_dir(&logs_dir) {
        for entry in entries.flatten() {
            if let Ok(contents) = std::fs::read_to_string(entry.path()) {
                assert!(!contents.contains("[TRIMASEL]"), "TRIMASEL leaked into unwired log: {contents}");
            }
        }
    }

    // Blank text is rejected without touching downstream nodes.
    let (_, rejected) = send_from_trimasel(json!({"kind": "input", "text": "   "}));
    assert_eq!(rejected["ok"], false);
    assert_eq!(rejected["reason"], "empty_text");
    assert!(speech_rx.recv_timeout(Duration::from_millis(100)).is_err());

    // Stop all (`revoke_delivery`) stops the receiver immediately and cleans up the socket.
    core.revoke_delivery();
    assert!(!core.trimasel_receiver_active());
    assert!(!socket_path.exists());
    run.ui.stop();
}

#[test]
fn rate_limit_drop_mode_suppresses_burst_to_chatbox_without_affecting_caption() {
    use astarot_core::controller::messages::plan::free_graph::RATE_LIMIT_KIND;
    use astarot_core::controller::messages::plan::node_values::NodeValue;

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
            "OVERLAY_LARGE_LOG": true,
        }),
        None,
    );
    let core = run.ui.backend.core();
    let (overlay_tx, overlay_rx) = std::sync::mpsc::channel();
    core.set_message_hooks(
        Some(Arc::new(move |msg: &OverlayMessage| {
            let _ = overlay_tx.send(msg.message.clone().unwrap_or_default());
            Ok(())
        })),
        None,
    );

    let mut project = core.default_project().duplicate("Rate limit drop".into());
    let chatbox_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == "core.chatbox")
        .unwrap()
        .id
        .clone();
    // Confirm chatbox and rewire in.chat -> rl -> chatbox, leaving caption direct.
    let chatbox = project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == chatbox_id)
        .unwrap();
    chatbox.confirm_consent();
    project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });
    let rl_id = project.graph.add_node(RATE_LIMIT_KIND, [320, 120]).unwrap();
    let rl = project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == rl_id)
        .unwrap();
    assert!(rl.set_own(&NodeValue::RateLimitIntervalMs(10_000)));
    assert!(rl.set_own(&NodeValue::RateLimitOverflow("drop".into())));
    project.graph.connect_ports("in.chat", "text", &rl_id, "text").unwrap();
    project.graph.connect_ports(&rl_id, "text", &chatbox_id, "text").unwrap();
    project.sync_runtime_from_graph();
    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));

    let first = run.chat("one", "first");
    assert!(first.get("output_failures").is_none(), "{first}");
    let second = run.chat("two", "second");
    assert!(second.get("output_failures").is_none(), "{second}");

    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("first"));
    assert_eq!(run.chatbox_text(Duration::from_millis(120)), None);
    assert_eq!(overlay_rx.recv_timeout(Duration::from_secs(2)).unwrap(), "first");
    assert_eq!(overlay_rx.recv_timeout(Duration::from_secs(2)).unwrap(), "second");
    run.ui.stop();
}

#[test]
fn rate_limit_queue_mode_delivers_fifo_and_cancels_on_stop_all() {
    use astarot_core::controller::messages::plan::free_graph::RATE_LIMIT_KIND;
    use astarot_core::controller::messages::plan::node_values::NodeValue;

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
        }),
        None,
    );
    let core = run.ui.backend.core();

    let mut project = core.default_project().duplicate("Rate limit queue".into());
    let chatbox_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == "core.chatbox")
        .unwrap()
        .id
        .clone();
    project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == chatbox_id)
        .unwrap()
        .confirm_consent();
    project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });
    let rl_id = project.graph.add_node(RATE_LIMIT_KIND, [320, 120]).unwrap();
    {
        let rl = project
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == rl_id)
            .unwrap();
        assert!(rl.set_own(&NodeValue::RateLimitIntervalMs(100)));
        assert!(rl.set_own(&NodeValue::RateLimitOverflow("queue".into())));
    }
    project.graph.connect_ports("in.chat", "text", &rl_id, "text").unwrap();
    project.graph.connect_ports(&rl_id, "text", &chatbox_id, "text").unwrap();
    project.sync_runtime_from_graph();
    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));

    let _ = run.chat("q1", "queued-first");
    let _ = run.chat("q2", "queued-second");
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("queued-first"));
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("queued-second"));

    // Now test Stop All cancellation with a long queue interval.
    let mut long_project = core.default_project().duplicate("Rate limit cancel".into());
    long_project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == chatbox_id)
        .unwrap()
        .confirm_consent();
    long_project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    long_project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });
    let long_rl = long_project.graph.add_node(RATE_LIMIT_KIND, [320, 120]).unwrap();
    {
        let rl = long_project
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == long_rl)
            .unwrap();
        assert!(rl.set_own(&NodeValue::RateLimitIntervalMs(10_000)));
        assert!(rl.set_own(&NodeValue::RateLimitOverflow("queue".into())));
    }
    long_project.graph.connect_ports("in.chat", "text", &long_rl, "text").unwrap();
    long_project.graph.connect_ports(&long_rl, "text", &chatbox_id, "text").unwrap();
    long_project.sync_runtime_from_graph();
    let saved_long = core.save_project(long_project).unwrap();
    assert!(core.select_project(saved_long, core.revoke_delivery()));

    let _ = run.chat("c1", "keep-now");
    let _ = run.chat("c2", "must-cancel");
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("keep-now"));
    core.revoke_delivery();
    assert_eq!(run.chatbox_text(Duration::from_millis(150)), None);
    run.ui.stop();
}

#[test]
fn debounce_fanout_deduplicates_once_and_enforces_safety_and_export() {
    use astarot_core::controller::messages::plan::free_graph::{
        DEBOUNCE_KIND, GraphEditError, RATE_LIMIT_KIND,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
            "OVERLAY_LARGE_LOG": true,
        }),
        None,
    );
    let core = run.ui.backend.core();
    let (overlay_tx, overlay_rx) = std::sync::mpsc::channel();
    core.set_message_hooks(
        Some(Arc::new(move |msg: &OverlayMessage| {
            let _ = overlay_tx.send(msg.message.clone().unwrap_or_default());
            Ok(())
        })),
        None,
    );

    let mut project = core.default_project().duplicate("Debounce fanout".into());
    let chatbox_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == "core.chatbox")
        .unwrap()
        .id
        .clone();
    let caption_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == "core.caption")
        .unwrap()
        .id
        .clone();
    project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == chatbox_id)
        .unwrap()
        .confirm_consent();
    project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
            && !(e.to[0] == caption_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });
    let db_id = project.graph.add_node(DEBOUNCE_KIND, [320, 120]).unwrap();
    {
        let db = project
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == db_id)
            .unwrap();
        assert!(db.set_own(&NodeValue::DebounceWindowMs(10_000)));
        assert!(db.set_own(&NodeValue::DebounceMode("duplicate".into())));
    }
    project.graph.connect_ports("in.chat", "text", &db_id, "text").unwrap();
    project.graph.connect_ports(&db_id, "text", &chatbox_id, "text").unwrap();
    project.graph.connect_ports(&db_id, "text", &caption_id, "text").unwrap();
    project.sync_runtime_from_graph();

    // Private source -> utility node -> public chatbox must still be refused (ADR-022).
    let mut unsafe_graph = project.graph.clone();
    let rl_id = unsafe_graph.add_node(RATE_LIMIT_KIND, [100, 100]).unwrap();
    unsafe_graph.connect_ports("in.ocr", "text", &rl_id, "text").unwrap();
    let err = unsafe_graph.connect_ports(&rl_id, "text", &chatbox_id, "text");
    assert!(
        matches!(err, Err(GraphEditError::PrivateSourceToPublicSink { .. })),
        "private source must never reach public sink through utility node: {err:?}"
    );

    let saved = core.save_project(project).unwrap();
    // Export round-trip preserves utility node settings.
    let exported = core.shared_plan(&saved).unwrap();
    assert!(exported.contains("\"windowMs\": 10000"), "{exported}");
    assert!(exported.contains("\"mode\": \"duplicate\""), "{exported}");

    assert!(core.select_project(saved, core.revoke_delivery()));

    // First occurrence reaches BOTH chatbox and caption (shared node evaluated once).
    let _ = run.chat("d1", "same-line");
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("same-line"));
    assert_eq!(overlay_rx.recv_timeout(Duration::from_secs(2)).unwrap(), "same-line");

    // Duplicate is suppressed on BOTH branches.
    let _ = run.chat("d2", "same-line");
    assert_eq!(run.chatbox_text(Duration::from_millis(120)), None);
    assert!(overlay_rx.recv_timeout(Duration::from_millis(120)).is_err());

    // Distinct text passes BOTH branches.
    let _ = run.chat("d3", "different-line");
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("different-line"));
    assert_eq!(overlay_rx.recv_timeout(Duration::from_secs(2)).unwrap(), "different-line");

    run.ui.stop();
}

#[test]
fn text_shaping_chain_replaces_formats_splits_and_triggers_phrase_source() {
    use astarot_core::controller::messages::plan::free_graph::{
        PHRASE_SOURCE_KIND, TEXT_REPLACE_KIND, TEXT_SPLIT_KIND, TEXT_TEMPLATE_KIND,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
        }),
        None,
    );
    let core = run.ui.backend.core();

    let mut project = core.default_project().duplicate("Text shaping".into());
    let chatbox_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == "core.chatbox")
        .unwrap()
        .id
        .clone();
    project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == chatbox_id)
        .unwrap()
        .confirm_consent();
    project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });

    let rep_id = project.graph.add_node(TEXT_REPLACE_KIND, [300, 120]).unwrap();
    {
        let rep = project.graph.nodes.iter_mut().find(|n| n.id == rep_id).unwrap();
        assert!(rep.set_own(&NodeValue::TextFind("VRChat".into())));
        assert!(rep.set_own(&NodeValue::TextReplace("VRC".into())));
        assert!(rep.set_own(&NodeValue::TextMaskWords("secret".into())));
    }
    let tpl_id = project.graph.add_node(TEXT_TEMPLATE_KIND, [520, 120]).unwrap();
    {
        let tpl = project.graph.nodes.iter_mut().find(|n| n.id == tpl_id).unwrap();
        assert!(tpl.set_own(&NodeValue::TextTemplate("#{seq} {text}".into())));
    }
    let sp_id = project.graph.add_node(TEXT_SPLIT_KIND, [740, 120]).unwrap();
    {
        let sp = project.graph.nodes.iter_mut().find(|n| n.id == sp_id).unwrap();
        assert!(sp.set_own(&NodeValue::TextMaxChars(16)));
        assert!(sp.set_own(&NodeValue::SplitIntervalMs(50)));
    }
    let phrase_id = project.graph.add_node(PHRASE_SOURCE_KIND, [80, 260]).unwrap();
    {
        let ph = project.graph.nodes.iter_mut().find(|n| n.id == phrase_id).unwrap();
        assert!(ph.set_own(&NodeValue::PhraseText("Hello VRChat!".into())));
    }

    project.graph.connect_ports("in.chat", "text", &rep_id, "text").unwrap();
    project.graph.connect_ports(&phrase_id, "text", &rep_id, "text").unwrap();
    project.graph.connect_ports(&rep_id, "text", &tpl_id, "text").unwrap();
    project.graph.connect_ports(&tpl_id, "text", &sp_id, "text").unwrap();
    project.graph.connect_ports(&sp_id, "text", &chatbox_id, "text").unwrap();
    project.sync_runtime_from_graph();

    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));

    // Triggering the phrase source emits "Hello VRChat!" -> "Hello VRC!" -> "#1 Hello VRC!".
    assert!(core.trigger_phrase_node(&phrase_id));
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("#1 Hello VRC!"));

    // Long chat message is masked, formatted with #2, and split across two timed chunks.
    let _ = run.chat("s1", "secret message. Another part here.");
    let c1 = run.chatbox_text(Duration::from_secs(2)).unwrap();
    let c2 = run.chatbox_text(Duration::from_secs(2)).unwrap();
    assert!(c1.contains("***") && !c1.contains("secret"), "c1={c1}");
    assert!(c1.chars().count() <= 16 && c2.chars().count() <= 16, "c1={c1}, c2={c2}");

    run.ui.stop();
}

#[test]
fn text_replace_regex_mode_transforms_chatbox_messages_end_to_end() {
    use astarot_core::controller::messages::plan::free_graph::TEXT_REPLACE_KIND;
    use astarot_core::controller::messages::plan::node_values::NodeValue;

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
        }),
        None,
    );
    let core = run.ui.backend.core();

    let mut project = core.default_project().duplicate("Regex replace".into());
    let chatbox_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == "core.chatbox")
        .unwrap()
        .id
        .clone();
    project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == chatbox_id)
        .unwrap()
        .confirm_consent();
    project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });

    let rep_id = project.graph.add_node(TEXT_REPLACE_KIND, [300, 120]).unwrap();
    {
        let rep = project.graph.nodes.iter_mut().find(|n| n.id == rep_id).unwrap();
        assert!(rep.set_own(&NodeValue::TextUseRegex(true)));
        assert!(rep.set_own(&NodeValue::TextFind(r"(\w+)#(\d+)".into())));
        assert!(rep.set_own(&NodeValue::TextReplace("$2-$1".into())));
    }
    project.graph.connect_ports("in.chat", "text", &rep_id, "text").unwrap();
    project.graph.connect_ports(&rep_id, "text", &chatbox_id, "text").unwrap();
    project.sync_runtime_from_graph();

    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));

    let _ = run.chat("rx1", "tag#42 ready");
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("42-tag ready"));

    run.ui.stop();
}

#[test]
fn flow_control_nodes_route_sleep_gate_counter_and_switch_end_to_end() {
    use astarot_core::controller::messages::plan::free_graph::{
        COUNTER_KIND, LANGUAGE_DETECT_KIND, SLEEP_KIND, SWITCH_KIND, TOGGLE_GATE_KIND,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
            "OVERLAY_LARGE_LOG": true,
        }),
        None,
    );
    let core = run.ui.backend.core();
    let (overlay_tx, overlay_rx) = std::sync::mpsc::channel();
    core.set_message_hooks(
        Some(Arc::new(move |msg: &OverlayMessage| {
            let _ = overlay_tx.send(msg.message.clone().unwrap_or_default());
            Ok(())
        })),
        None,
    );

    let mut project = core.default_project().duplicate("Flow control".into());
    let chatbox_id = project.graph.nodes.iter().find(|n| n.kind == "core.chatbox").unwrap().id.clone();
    let caption_id = project.graph.nodes.iter().find(|n| n.kind == "core.caption").unwrap().id.clone();
    project.graph.nodes.iter_mut().find(|n| n.id == chatbox_id).unwrap().confirm_consent();
    project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
            && !(e.to[0] == caption_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });

    // Wire: in.chat -> language_detect -> switch(Japanese)
    //   match -> gate -> sleep(50ms) -> chatbox
    //   else  -> counter(2) -> caption
    let ld_id = project.graph.add_node(LANGUAGE_DETECT_KIND, [260, 120]).unwrap();
    let sw_id = project.graph.add_node(SWITCH_KIND, [440, 120]).unwrap();
    {
        let sw = project.graph.nodes.iter_mut().find(|n| n.id == sw_id).unwrap();
        assert!(sw.set_own(&NodeValue::SwitchMatchBy("language".into())));
        assert!(sw.set_own(&NodeValue::SwitchPattern("Japanese".into())));
    }
    let gate_id = project.graph.add_node(TOGGLE_GATE_KIND, [620, 60]).unwrap();
    let sleep_id = project.graph.add_node(SLEEP_KIND, [800, 60]).unwrap();
    {
        let sl = project.graph.nodes.iter_mut().find(|n| n.id == sleep_id).unwrap();
        assert!(sl.set_own(&NodeValue::SleepDelayMs(50)));
    }
    let cnt_id = project.graph.add_node(COUNTER_KIND, [620, 220]).unwrap();
    {
        let cnt = project.graph.nodes.iter_mut().find(|n| n.id == cnt_id).unwrap();
        assert!(cnt.set_own(&NodeValue::CounterEvery(2)));
    }

    project.graph.connect_ports("in.chat", "text", &ld_id, "text").unwrap();
    project.graph.connect_ports(&ld_id, "text", &sw_id, "text").unwrap();
    project.graph.connect_ports(&sw_id, "match", &gate_id, "text").unwrap();
    project.graph.connect_ports(&gate_id, "text", &sleep_id, "text").unwrap();
    project.graph.connect_ports(&sleep_id, "text", &chatbox_id, "text").unwrap();
    project.graph.connect_ports(&sw_id, "else", &cnt_id, "text").unwrap();
    project.graph.connect_ports(&cnt_id, "text", &caption_id, "text").unwrap();
    project.sync_runtime_from_graph();

    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));

    // Japanese -> match branch -> open gate -> sleep(50ms) -> chatbox (NOT caption).
    let _ = run.chat("jp1", "こんにちは");
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("こんにちは"));
    assert!(overlay_rx.recv_timeout(Duration::from_millis(100)).is_err());

    // Close the gate -> Japanese is now blocked from chatbox.
    assert_eq!(core.toggle_gate_node(&gate_id), Some(false));
    let _ = run.chat("jp2", "こんばんは");
    assert_eq!(run.chatbox_text(Duration::from_millis(120)), None);

    // English -> else branch -> counter(every=2): 1st dropped, 2nd passes to caption!
    let _ = run.chat("en1", "first english");
    assert!(overlay_rx.recv_timeout(Duration::from_millis(100)).is_err());
    let _ = run.chat("en2", "second english");
    assert_eq!(overlay_rx.recv_timeout(Duration::from_secs(2)).unwrap(), "second english");

    run.ui.stop();
}

#[test]
fn language_detect_subdivides_latin_languages_for_switch_and_template_end_to_end() {
    use astarot_core::controller::messages::plan::free_graph::{
        LANGUAGE_DETECT_KIND, SWITCH_KIND, TEXT_TEMPLATE_KIND,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
        }),
        None,
    );
    let core = run.ui.backend.core();

    let mut project = core.default_project().duplicate("Latin lang stats".into());
    let chatbox_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == "core.chatbox")
        .unwrap()
        .id
        .clone();
    project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == chatbox_id)
        .unwrap()
        .confirm_consent();
    project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });

    let ld_id = project.graph.add_node(LANGUAGE_DETECT_KIND, [260, 120]).unwrap();
    let sw_id = project.graph.add_node(SWITCH_KIND, [440, 120]).unwrap();
    let tpl_id = project.graph.add_node(TEXT_TEMPLATE_KIND, [620, 120]).unwrap();
    {
        let sw = project.graph.nodes.iter_mut().find(|n| n.id == sw_id).unwrap();
        assert!(sw.set_own(&NodeValue::SwitchMatchBy("language".into())));
        assert!(sw.set_own(&NodeValue::SwitchPattern("French,German,Spanish".into())));
        let tpl = project.graph.nodes.iter_mut().find(|n| n.id == tpl_id).unwrap();
        assert!(tpl.set_own(&NodeValue::TextTemplate("[{lang}] {text}".into())));
    }
    project.graph.connect_ports("in.chat", "text", &ld_id, "text").unwrap();
    project.graph.connect_ports(&ld_id, "text", &sw_id, "text").unwrap();
    project.graph.connect_ports(&sw_id, "match", &tpl_id, "text").unwrap();
    project.graph.connect_ports(&tpl_id, "text", &chatbox_id, "text").unwrap();
    project.sync_runtime_from_graph();

    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));

    let _ = run.chat("fr1", "Bonjour tout le monde, comment allez-vous ?");
    assert_eq!(
        run.chatbox_text(Duration::from_secs(2)).as_deref(),
        Some("[French] Bonjour tout le monde, comment allez-vous ?")
    );
    let _ = run.chat("de1", "Hallo zusammen, wie geht es euch heute?");
    assert_eq!(
        run.chatbox_text(Duration::from_secs(2)).as_deref(),
        Some("[German] Hallo zusammen, wie geht es euch heute?")
    );
    let _ = run.chat("en1", "Hello everyone, how are you doing today?");
    assert!(run.chatbox_text(Duration::from_millis(120)).is_none());

    run.ui.stop();
}

#[test]
fn triggers_caption_delay_audio_utilities_and_explicit_screen_region_enforce_safety() {
    use astarot_core::controller::messages::plan::free_graph::{
        AUDIO_DELAY_KIND, AUDIO_GAIN_KIND, AUDIO_MIXER_KIND, CAPTION_DELAY_KIND,
        GraphEditError, PHRASE_SOURCE_KIND, SCREEN_REGION_KIND, TOGGLE_GATE_KIND,
        TRIGGER_AUDIO_LEVEL_KIND, TRIGGER_HOTKEY_KIND, TRIGGER_INTERVAL_KIND,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": true,
            "ENABLE_TRANSLATION": false,
            "OVERLAY_LARGE_LOG": true,
        }),
        None,
    );
    let core = run.ui.backend.core();
    let (overlay_tx, overlay_rx) = std::sync::mpsc::channel();
    core.set_message_hooks(
        Some(Arc::new(move |msg: &OverlayMessage| {
            let _ = overlay_tx.send((msg.direction, msg.message.clone().unwrap_or_default()));
            Ok(())
        })),
        None,
    );
    core.set_screen_region_hook(Some(Arc::new(|(x, y, w, h)| {
        Some(format!("OCR({x},{y},{w},{h})"))
    })));

    let mut project = core.default_project().duplicate("Triggers and Region".into());
    let chatbox_id = project.graph.nodes.iter().find(|n| n.kind == "core.chatbox").unwrap().id.clone();
    let caption_id = project.graph.nodes.iter().find(|n| n.kind == "core.caption").unwrap().id.clone();
    let output_id = project.graph.nodes.iter().find(|n| n.kind == "core.output").unwrap().id.clone();
    project.graph.nodes.iter_mut().find(|n| n.id == chatbox_id).unwrap().confirm_consent();
    project.graph.set_node_enabled(&chatbox_id, true).unwrap();
    project.graph.edges.retain(|e| {
        !(e.to[0] == chatbox_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
            && !(e.to[0] == caption_id && (e.from[0] == "in.chat" || e.from[0] == "tx.send"))
    });

    // 1. Hotkey trigger -> phrase source -> chatbox, and hotkey -> screen_region -> caption_delay -> caption.
    let hk_phrase = project.graph.add_node(TRIGGER_HOTKEY_KIND, [40, 80]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == hk_phrase).unwrap().set_own(&NodeValue::TriggerHotkey("Ctrl+F9".into()));
    let phrase_id = project.graph.add_node(PHRASE_SOURCE_KIND, [240, 80]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == phrase_id).unwrap().set_own(&NodeValue::PhraseText("Hotkey hello!".into()));
    let gate_id = project.graph.add_node(TOGGLE_GATE_KIND, [440, 80]).unwrap();
    project.graph.connect_ports(&hk_phrase, "event", &phrase_id, "event").unwrap();
    project.graph.connect_ports(&phrase_id, "text", &gate_id, "text").unwrap();
    project.graph.connect_ports(&gate_id, "text", &chatbox_id, "text").unwrap();

    // 2. Audio level trigger connected to mic toggles gate on threshold breach.
    let lvl_id = project.graph.add_node(TRIGGER_AUDIO_LEVEL_KIND, [240, 200]).unwrap();
    {
        let lvl = project.graph.nodes.iter_mut().find(|n| n.id == lvl_id).unwrap();
        assert!(lvl.set_own(&NodeValue::AudioThresholdDb(-20)));
        assert!(lvl.set_own(&NodeValue::AudioCooldownMs(500)));
    }
    project.graph.connect_ports("in.mic", "audio", &lvl_id, "audio").unwrap();
    project.graph.connect_ports(&lvl_id, "event", &gate_id, "toggle").unwrap();

    // 3. Explicit screen_region -> caption_delay(60ms) -> caption (strictly receiver-side).
    let hk_region = project.graph.add_node(TRIGGER_HOTKEY_KIND, [40, 320]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == hk_region).unwrap().set_own(&NodeValue::TriggerHotkey("Ctrl+F10".into()));
    let region_id = project.graph.add_node(SCREEN_REGION_KIND, [240, 320]).unwrap();
    {
        let rg = project.graph.nodes.iter_mut().find(|n| n.id == region_id).unwrap();
        assert!(rg.set_own(&NodeValue::RegionX(100)));
        assert!(rg.set_own(&NodeValue::RegionY(200)));
        assert!(rg.set_own(&NodeValue::RegionW(400)));
        assert!(rg.set_own(&NodeValue::RegionH(300)));
        rg.confirm_consent();
    }
    project.graph.set_node_enabled(&region_id, true).unwrap();
    let cap_delay_id = project.graph.add_node(CAPTION_DELAY_KIND, [440, 320]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == cap_delay_id).unwrap().set_own(&NodeValue::CaptionDelayMs(60));
    project.graph.connect_ports(&hk_region, "event", &region_id, "event").unwrap();
    project.graph.connect_ports(&region_id, "text", &cap_delay_id, "text").unwrap();
    project.graph.connect_ports(&cap_delay_id, "text", &caption_id, "text").unwrap();

    assert!(matches!(
        project.graph.connect_ports(&lvl_id, "event", &region_id, "event"),
        Err(GraphEditError::SafetyGuardBypass(_))
    ));

    // Safety guard A: interval timer -> screen_region MUST be refused (no continuous monitoring).
    let interval_id = project.graph.add_node(TRIGGER_INTERVAL_KIND, [40, 440]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == interval_id).unwrap().set_own(&NodeValue::TriggerIntervalMs(1000));
    assert!(matches!(
        project.graph.connect_ports(&interval_id, "event", &region_id, "event"),
        Err(GraphEditError::SafetyGuardBypass(_))
    ));

    // Safety guard B: screen_region -> chatbox MUST be refused (ADR-022/ADR-039 receiver isolation).
    assert!(matches!(
        project.graph.connect_ports(&region_id, "text", &chatbox_id, "text"),
        Err(GraphEditError::PrivateSourceToPublicSink { .. })
    ));

    // Safety guard C: speaker -> audio_mixer -> output (virtual mic) MUST be refused.
    let gain_id = project.graph.add_node(AUDIO_GAIN_KIND, [240, 560]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == gain_id).unwrap().set_own(&NodeValue::AudioGainDb(6));
    let delay_id = project.graph.add_node(AUDIO_DELAY_KIND, [420, 560]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == delay_id).unwrap().set_own(&NodeValue::AudioDelayMs(120));
    let mixer_id = project.graph.add_node(AUDIO_MIXER_KIND, [600, 560]).unwrap();
    project.graph.connect_ports("in.mic", "audio", &gain_id, "audio").unwrap();
    project.graph.connect_ports(&gain_id, "audio", &delay_id, "audio").unwrap();
    project.graph.connect_ports(&delay_id, "audio", &mixer_id, "audio").unwrap();
    project.graph.connect_ports(&mixer_id, "audio", &output_id, "audio").unwrap();
    assert_eq!(project.graph.audio_gain_db_between("core.mic", "core.output"), 6);
    assert_eq!(project.graph.audio_delay_ms_between("core.mic", "core.output"), 120);
    assert!(matches!(
        project.graph.connect_ports("in.speaker", "audio", &mixer_id, "audio"),
        Err(GraphEditError::PrivateSourceToPublicSink { .. })
    ));

    // Wire interval trigger to a second phrase source to verify Stop all cancels periodic timers.
    let tick_phrase = project.graph.add_node(PHRASE_SOURCE_KIND, [240, 440]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == tick_phrase).unwrap().set_own(&NodeValue::PhraseText("tick".into()));
    project.graph.connect_ports(&interval_id, "event", &tick_phrase, "event").unwrap();
    project.graph.connect_ports(&tick_phrase, "text", &caption_id, "text").unwrap();
    project.sync_runtime_from_graph();

    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));

    // Hotkey Ctrl+F9 emits phrase through open gate to chatbox.
    assert_eq!(core.fire_hotkey_trigger("ctrl+f9"), 1);
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("Hotkey hello!"));

    // Audio level trigger toggles gate closed -> next hotkey is blocked.
    assert_eq!(core.observe_audio_level("core.mic", -12.0), 1);
    assert_eq!(core.fire_hotkey_trigger("Ctrl+F9"), 1);
    assert_eq!(run.chatbox_text(Duration::from_millis(120)), None);

    // Explicit hotkey Ctrl+F10 triggers single-shot screen region capture -> caption_delay -> receiver overlay.
    assert_eq!(core.fire_hotkey_trigger("Ctrl+F10"), 1);
    let (dir, text) = overlay_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(dir, "receive");
    assert_eq!(text, "OCR(100,200,400,300)");
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);

    // Revoking delivery (Stop all) immediately clears pending interval timers.
    let _ = core.revoke_delivery();
    // Wait briefly beyond interval to ensure no stray tick fires after Stop all.
    assert!(overlay_rx.recv_timeout(Duration::from_millis(150)).is_err());

    run.ui.stop();
}

#[test]
fn screen_region_image_port_enforces_consent_bounds_and_receiver_isolation() {
    use astarot_core::controller::messages::ScreenRegionFrame;
    use astarot_core::controller::messages::plan::free_graph::{
        GraphEditError, PortKind, SCREEN_REGION_KIND, TRIGGER_HOTKEY_KIND, TRIGGER_INTERVAL_KIND,
        ports_for_kind, requires_consent_kind,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;
    use astarot_core::controller::talk_ai::{BgrImage, ScreenReader};

    struct SyntheticScreen;
    impl ScreenReader for SyntheticScreen {
        fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
            // 2000x1000 image with bright border markers outside the target crop.
            let mut img = BgrImage::filled(2000, 1000, 255);
            for y in 200..700 {
                for x in 200..1800 {
                    let idx = (y * 2000 + x) * 3;
                    img.data[idx] = 10;
                    img.data[idx + 1] = 20;
                    img.data[idx + 2] = 30;
                }
            }
            Ok(Some(img))
        }
    }

    assert!(requires_consent_kind(SCREEN_REGION_KIND));
    let (sr_in, sr_out) = ports_for_kind(SCREEN_REGION_KIND);
    assert_eq!(sr_in.len(), 1);
    assert_eq!(sr_in[0].kind, PortKind::Event);
    assert!(sr_out.iter().any(|p| p.id == "image" && p.kind == PortKind::Image));
    assert!(sr_out.iter().any(|p| p.id == "text" && p.kind == PortKind::Text));

    let run = start(json!({ "ENABLE_TRANSLATION": false }), None);
    let core = run.ui.backend.core();
    let (img_tx, img_rx) = std::sync::mpsc::channel::<(String, ScreenRegionFrame)>();
    core.set_screen_region_image_hook(Some(Arc::new(move |target, frame| {
        let _ = img_tx.send((target.to_owned(), frame));
    })));

    let mut project = core.default_project().duplicate("Screen Region Image".into());
    let chatbox_id = project.graph.nodes.iter().find(|n| n.kind == "core.chatbox").unwrap().id.clone();
    let ocr_id = project.graph.nodes.iter().find(|n| n.kind == "core.ocr").unwrap().id.clone();
    let hk_id = project.graph.add_node(TRIGGER_HOTKEY_KIND, [40, 80]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == hk_id).unwrap().set_own(&NodeValue::TriggerHotkey("Ctrl+F11".into()));
    let region_id = project.graph.add_node(SCREEN_REGION_KIND, [240, 80]).unwrap();

    // Starts disabled until explicit consent is confirmed.
    assert!(!project.graph.node_is_enabled_in_graph(&region_id));
    {
        let rg = project.graph.nodes.iter_mut().find(|n| n.id == region_id).unwrap();
        assert!(rg.set_own(&NodeValue::RegionX(100)));
        assert!(rg.set_own(&NodeValue::RegionY(200)));
        assert!(rg.set_own(&NodeValue::RegionW(800)));
        assert!(rg.set_own(&NodeValue::RegionH(500)));
        assert!(rg.set_own(&NodeValue::RegionSource("monitor".into())));
    }

    // Image port connects to core.ocr, while interval trigger and transitive public chatbox are refused.
    project.graph.connect_ports(&hk_id, "event", &region_id, "event").unwrap();
    project.graph.connect_ports(&region_id, "image", &ocr_id, "image").unwrap();
    let interval_id = project.graph.add_node(TRIGGER_INTERVAL_KIND, [40, 220]).unwrap();
    assert!(matches!(
        project.graph.connect_ports(&interval_id, "event", &region_id, "event"),
        Err(GraphEditError::SafetyGuardBypass(_))
    ));
    assert!(matches!(
        project.graph.connect_ports(&ocr_id, "text", &chatbox_id, "text"),
        Err(GraphEditError::PrivateSourceToPublicSink { .. })
    ));

    // Before consent, explicit trigger and deliver_screen_region_image are refused.
    let saved_unconsented = core.save_project(project.clone()).unwrap();
    assert!(core.select_project(saved_unconsented, core.revoke_delivery()));
    let sample_frame = ScreenRegionFrame { width: 4, height: 4, bgr: vec![10, 20, 30].repeat(16) };
    assert!(!core.deliver_screen_region_image(&region_id, sample_frame.clone()));
    assert!(img_rx.recv_timeout(Duration::from_millis(80)).is_err());

    // After consent & enable, bounded image frame is delivered along PortKind::Image.
    project.graph.nodes.iter_mut().find(|n| n.id == region_id).unwrap().confirm_consent();
    project.graph.set_node_enabled(&region_id, true).unwrap();
    let saved_consented = core.save_project(project.clone()).unwrap();
    assert!(core.select_project(saved_consented, core.revoke_delivery()));

    // Verify ADR-039 crop & 1280px long-edge bounding on 2000x1000 -> 1600x500 -> 1280x400 with zero border leak.
    let mut reader = SyntheticScreen;
    let raw = reader.frame().unwrap().unwrap();
    let bounded = ScreenRegionFrame::crop_from_bgr(
        &raw.data,
        raw.width as u32,
        raw.height as u32,
        (100, 200, 800, 500),
    )
    .unwrap();
    assert_eq!((bounded.width, bounded.height), (1280, 400));
    assert!(bounded.within_bounds());
    assert!(bounded.bgr.chunks_exact(3).all(|p| p == [10, 20, 30]), "border pixels must not leak into crop");

    assert!(core.deliver_screen_region_image(&region_id, bounded.clone()));
    let (target, received) = img_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(target, ocr_id);
    assert_eq!((received.width, received.height), (1280, 400));

    // Revoking consent disables the node and blocks subsequent image delivery.
    project.graph.nodes.iter_mut().find(|n| n.id == region_id).unwrap().revoke_consent();
    assert!(!project.graph.node_is_enabled_in_graph(&region_id));
    let saved_revoked = core.save_project(project).unwrap();
    assert!(core.select_project(saved_revoked, core.revoke_delivery()));
    assert!(!core.deliver_screen_region_image(&region_id, bounded));
    assert!(img_rx.recv_timeout(Duration::from_millis(80)).is_err());

    run.ui.stop();
}

#[test]
fn live_audio_mixer_bus_syncs_with_active_workflow_resamples_and_resets_on_stop_all() {
    use astarot_core::controller::messages::plan::free_graph::{
        AUDIO_DELAY_KIND, AUDIO_GAIN_KIND, AUDIO_MIXER_KIND,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;
    use astarot_core::controller::voice::mixer_bus::{i16_le_to_mono_f32, mono_f32_to_i16_le};

    let run = start(json!({}), None);
    let core = run.ui.backend.core();

    // Default workflow has no audio utility nodes -> live mixer bus stays inactive.
    assert!(core.live_audio_bus_plan("core.output").is_none());
    let sample_pcm = mono_f32_to_i16_le(&vec![0.25_f32; 160], 1);
    assert!(!core.push_live_mixer_audio("mic", 16_000, 1, &sample_pcm));

    // Build workflow: mic -> gain(+6 dB) -> mixer -> output, tts -> delay(1 ms) -> mixer -> output.
    let mut project = core.default_project().duplicate("Live Mixer".into());
    let out_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == "core.output")
        .unwrap()
        .id
        .clone();
    let tts_id = project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind.starts_with("core.tts"))
        .unwrap()
        .id
        .clone();
    project.graph.set_node_enabled(&out_id, true).unwrap();
    project.graph.set_node_enabled(&tts_id, true).unwrap();
    project.graph.set_node_enabled("in.mic", true).unwrap();
    project.graph.edges.retain(|e| e.to[0] != out_id);

    let gain_id = project.graph.add_node(AUDIO_GAIN_KIND, [240, 520]).unwrap();
    project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == gain_id)
        .unwrap()
        .set_own(&NodeValue::AudioGainDb(6));
    let delay_id = project.graph.add_node(AUDIO_DELAY_KIND, [240, 620]).unwrap();
    project
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.id == delay_id)
        .unwrap()
        .set_own(&NodeValue::AudioDelayMs(1));
    let mixer_id = project.graph.add_node(AUDIO_MIXER_KIND, [460, 560]).unwrap();

    project.graph.connect_ports("in.mic", "audio", &gain_id, "audio").unwrap();
    project.graph.connect_ports(&gain_id, "audio", &mixer_id, "audio").unwrap();
    project.graph.connect_ports(&tts_id, "audio", &delay_id, "audio").unwrap();
    project.graph.connect_ports(&delay_id, "audio", &mixer_id, "audio").unwrap();
    project.graph.connect_ports(&mixer_id, "audio", &out_id, "audio").unwrap();
    project.sync_runtime_from_graph();

    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));

    let plan = core.live_audio_bus_plan("core.output").unwrap();
    assert!(plan.has_mixer);
    assert!(plan.allows_channel("mic"));
    assert!(plan.allows_channel("speech"));
    assert!(!plan.allows_channel("speaker"));

    // Push 16 kHz mic + 24 kHz speech, drain mixed 48 kHz PCM.
    let mic_pcm = mono_f32_to_i16_le(&vec![0.3_f32; 160], 1);
    let speech_pcm = mono_f32_to_i16_le(&vec![0.25_f32; 240], 1);
    assert!(core.push_live_mixer_audio("mic", 16_000, 1, &mic_pcm));
    assert!(core.push_live_mixer_audio("speech", 24_000, 1, &speech_pcm));
    assert!(!core.push_live_mixer_audio("speaker", 48_000, 1, &mic_pcm));

    let mixed_bytes = core.drain_live_mixer_pcm(480);
    let mixed = i16_le_to_mono_f32(&mixed_bytes, 1);
    assert_eq!(mixed.len(), 480);
    // After the 1 ms (48-sample) speech delay, both mic (+6 dB ~0.6) and speech (0.25) sum to ~0.85.
    assert!(mixed[100] > 0.75 && mixed[100] <= 1.0, "mixed[100]={}", mixed[100]);

    // Stop all (`revoke_delivery`) immediately flushes queued mixer buffers.
    assert!(core.push_live_mixer_audio("mic", 16_000, 1, &mic_pcm));
    core.revoke_delivery();
    assert!(core.drain_live_mixer_pcm(480).is_empty());

    run.ui.stop();
}

#[test]
fn local_file_append_and_local_osc_send_enforce_consent_confinement_and_deliver_end_to_end() {
    use astarot_adapters::osc::packet::{OscArg, decode_packet};
    use astarot_core::controller::messages::plan::free_graph::{
        FILE_APPEND_KIND, GraphEditError, OSC_SEND_KIND, SCREEN_REGION_KIND,
    };
    use astarot_core::controller::messages::plan::node_values::NodeValue;
    use std::net::{Ipv4Addr, UdpSocket};

    let rx = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let osc_port = rx.local_addr().unwrap().port();

    let run = start(
        json!({
            "SEND_MESSAGE_TO_VRC": false,
            "ENABLE_TRANSLATION": false,
        }),
        None,
    );
    let core = run.ui.backend.core();

    let mut project = core.default_project().duplicate("Local sinks".into());
    let file_id = project.graph.add_node(FILE_APPEND_KIND, [520, 120]).unwrap();
    let osc_id = project.graph.add_node(OSC_SEND_KIND, [520, 260]).unwrap();

    // Both nodes must start disabled and unconfirmed.
    assert!(!project.graph.node_is_enabled_in_graph(&file_id));
    assert!(!project.graph.node_is_enabled_in_graph(&osc_id));

    // Configure file append and local OSC nodes.
    {
        let fnode = project.graph.nodes.iter_mut().find(|n| n.id == file_id).unwrap();
        assert!(!fnode.set_own(&NodeValue::AppendFile("../escape.txt".into())));
        assert!(!fnode.set_own(&NodeValue::AppendFile("script.sh".into())));
        assert!(fnode.set_own(&NodeValue::AppendFile("session.jsonl".into())));
        assert!(fnode.set_own(&NodeValue::AppendFormat("jsonl".into())));

        let onode = project.graph.nodes.iter_mut().find(|n| n.id == osc_id).unwrap();
        assert!(!onode.set_own(&NodeValue::OscHost("8.8.8.8".into())));
        assert!(!onode.set_own(&NodeValue::OscHost("example.com".into())));
        assert!(onode.set_own(&NodeValue::OscHost("127.0.0.1".into())));
        assert!(onode.set_own(&NodeValue::OscPort(u64::from(osc_port))));
        assert!(onode.set_own(&NodeValue::OscAddress("/astarot/custom".into())));
        assert!(onode.set_own(&NodeValue::OscValueType("string".into())));
    }

    // Receiver-side isolation: speaker and screen_region cannot wire to local OSC send.
    let region_id = project.graph.add_node(SCREEN_REGION_KIND, [120, 420]).unwrap();
    assert!(matches!(
        project.graph.connect_ports("in.speaker", "audio", &osc_id, "text"),
        Err(GraphEditError::IncompatiblePortTypes { .. })
    ));
    assert!(matches!(
        project.graph.connect_ports(&region_id, "text", &osc_id, "text"),
        Err(GraphEditError::PrivateSourceToPublicSink { .. })
    ));
    let asr_spk = project
        .graph
        .nodes
        .iter()
        .find(|n| n.id == "asr.speaker")
        .map(|n| n.id.clone());
    if let Some(asr_spk_id) = asr_spk {
        assert!(matches!(
            project.graph.connect_ports(&asr_spk_id, "text", &osc_id, "text"),
            Err(GraphEditError::PrivateSourceToPublicSink { .. })
        ));
    }

    project.graph.connect_ports("in.chat", "text", &file_id, "text").unwrap();
    project.graph.connect_ports("in.chat", "text", &osc_id, "text").unwrap();
    project.sync_runtime_from_graph();

    // Without consent, enabling is refused / messages do not write or send.
    let saved_off = core.save_project(project.clone()).unwrap();
    assert!(core.select_project(saved_off, core.revoke_delivery()));
    let _ = run.chat("c0", "should not deliver without consent");
    let target_file = core.local_file_append_root().join("session.jsonl");
    assert!(!target_file.exists());
    rx.set_read_timeout(Some(Duration::from_millis(80))).unwrap();
    let mut buf = [0u8; 1024];
    assert!(rx.recv_from(&mut buf).is_err());

    // Confirm consent and enable both sinks.
    for id in [&file_id, &osc_id] {
        project
            .graph
            .nodes
            .iter_mut()
            .find(|n| n.id == *id)
            .unwrap()
            .confirm_consent();
        project.graph.set_node_enabled(id, true).unwrap();
    }
    project.sync_runtime_from_graph();
    let saved_on = core.save_project(project).unwrap();
    assert!(core.select_project(saved_on, core.revoke_delivery()));

    rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let _ = run.chat("c1", "hello local sinks");

    // Verify local file append wrote valid JSONL inside the managed append folder.
    let content = std::fs::read_to_string(&target_file).unwrap();
    let row: serde_json::Value = serde_json::from_str(content.trim()).unwrap();
    assert_eq!(row["text"], "hello local sinks");
    assert_eq!(row["source"], "chat");

    // Verify local OSC UDP packet arrived with the exact address and string payload.
    let (n, _) = rx.recv_from(&mut buf).unwrap();
    let msgs = decode_packet(&buf[..n]).unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].address, "/astarot/custom");
    assert_eq!(msgs[0].args, vec![OscArg::String("hello local sinks".into())]);

    run.ui.stop();
}

#[test]
fn obs_receives_both_immediate_and_queued_translations_without_originals() {
    use astarot_core::controller::messages::plan::{free_graph::RATE_LIMIT_KIND, node_values::NodeValue};

    let run = start(json!({
        "OBS_BROWSER_SOURCE": true, "OBS_BROWSER_SOURCE_PORT": free_port(), "OBS_CHAT": true,
    }), None);
    // Save the same translator in the workflow that the fake service will use.
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    let core = run.ui.backend.core();
    let mut project = core.default_project().duplicate("OBS queue".into());
    project.graph.nodes.clear();
    project.graph.edges.clear();
    let chat = project.graph.add_node("core.chat", [0, 0]).unwrap();
    let tx = project.graph.add_node("core.translate", [480, 0]).unwrap();
    let sink = project.graph.add_node("core.chatbox", [720, 0]).unwrap();
    project.graph.nodes.iter_mut().find(|n| n.id == sink).unwrap().confirm_consent();
    project.graph.set_node_enabled(&sink, true).unwrap();
    let node = project.graph.nodes.iter_mut().find(|n| n.id == tx).unwrap();
    node.settings.insert("translate".into(), json!(true));
    let id = project.graph.add_node(RATE_LIMIT_KIND, [320, 120]).unwrap();
    let limit = project.graph.nodes.iter_mut().find(|node| node.id == id).unwrap();
    assert!(limit.set_own(&NodeValue::RateLimitIntervalMs(1000)));
    assert!(limit.set_own(&NodeValue::RateLimitOverflow("queue".into())));
    project.graph.connect_ports(&chat, "text", &id, "text").unwrap();
    project.graph.connect_ports(&id, "text", &tx, "text").unwrap();
    project.graph.connect_ports(&tx, "text", &sink, "text").unwrap();
    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let (_, stream) = common::net::websocket_path("127.0.0.1", run.websocket_port, "/obs", Some("test-token"));
    let mut stream = stream.unwrap();
    let first = run.chat("first", "こんにちは");
    assert!(!first["translations"].as_array().unwrap().is_empty(), "{first}");
    let second = run.chat("second", "またね");
    assert_eq!(second["translations"], json!([]), "second translation must be queued");
    for text in ["こんにちは", "またね"] {
        let frame = read_text(&mut stream, Duration::from_secs(5)).unwrap();
        let caption: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(caption["translation"], json!([format!("deepl-free:EN-US:{text}")]), "{caption}");
        assert!(caption.get("message").is_none());
    }
    run.ui.stop();
}

#[test]
fn focused_text_mock_sender_targets_one_applied_node_and_expires_on_reapply() {
    use astarot_core::controller::messages::plan::free_graph::FOCUSED_TEXT_INPUT_KIND;
    let run = start(json!({
        "SEND_MESSAGE_TO_VRC": true, "ENABLE_TRANSLATION": false,
        "OVERLAY_LARGE_LOG": true, "LOGGER_FEATURE": true,
    }), None);
    let (_, stream) = websocket("127.0.0.1", run.websocket_port, Some("test-token"));
    let mut stream = stream.unwrap();
    let core = run.ui.backend.core();
    let (speech, spoken) = channel();
    let (caption, shown) = channel();
    core.set_message_hooks(
        Some(Arc::new(move |msg: &OverlayMessage| {
            caption.send(msg.message.clone()).unwrap();
            Ok(())
        })),
        Some(Arc::new(move |msg: &SpokenMessage| {
            speech.send((msg.kind, msg.stage, msg.message.clone())).unwrap();
            Ok(())
        })),
    );
    let mut project = core.default_project().duplicate("Keyboard".into());
    let a = project.graph.add_node(FOCUSED_TEXT_INPUT_KIND, [0, 0]).unwrap();
    let b = project.graph.add_node(FOCUSED_TEXT_INPUT_KIND, [0, 100]).unwrap();
    assert!(!project.graph.node_is_enabled_in_graph(&a));
    project.graph.connect_ports(&a, "text", "tts.self", "text").unwrap();
    project.graph.connect_ports(&b, "text", "out.caption", "text").unwrap();
    for id in [&a, &b] {
        project.graph.set_node_enabled(id, true).unwrap();
    }
    let saved = core.save_project(project).unwrap();
    let project = saved.id;
    assert!(core.select_project(saved.clone(), core.revoke_delivery()));
    assert!(!core.trimasel_receiver_active());
    let epoch = core.delivery_epoch();
    let send = |id: &str, body: &str| core.send_focused_text(epoch, project, id, body);
    for invalid in [" ", "\0", &"x".repeat(16385)] {
        assert!(!send(&a, invalid));
    }
    assert!(!send("tts.self", "invalid"));
    let body = "今日🐈e\u{301}\n次の行";
    assert!(send(&a, body));
    assert_eq!(spoken.recv_timeout(Duration::from_secs(3)).unwrap(),
        ("focused_text_input", SpeechStage::Original, body.to_owned()));
    assert!(shown.try_recv().is_err());
    assert!(send(&b, body));
    assert_eq!(shown.recv_timeout(Duration::from_secs(3)).unwrap().as_deref(), Some(body));
    assert!(spoken.try_recv().is_err());
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    assert!(read_text(&mut stream, Duration::from_millis(200)).is_none());
    assert!(!run.conversation_log().contains("今日"));
    assert!(!run.process_log().contains("今日"));
    assert!(run.clipboard.lock().unwrap().is_empty());
    for size in [16383, 16384] {
        let boundary = "x".repeat(size);
        assert!(send(&a, &boundary));
        assert_eq!(spoken.recv_timeout(Duration::from_secs(3)).unwrap().2, boundary);
    }
    assert!(core.select_project(saved, core.revoke_delivery()));
    assert!(!send(&a, body));
}

#[test]
fn focused_text_translation_reaches_only_the_translated_speech_stage() {
    let run = start(json!({}), None);
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    let core = run.ui.backend.core();
    let mut project = core.default_project().duplicate("Keyboard translation".into());
    let translator = project.graph.nodes.iter_mut().find(|n| n.id == "tx.send").unwrap();
    translator.settings.insert("translate".into(), json!(true));
    project.graph.edges.retain(|e| e.to[0] != "tts.self" && e.from[0] != "tx.send");
    let id = project.graph.add_node("core.focused_text_input", [0, 0]).unwrap();
    project.graph.set_node_enabled(&id, true).unwrap();
    project.graph.connect_ports(&id, "text", "tx.send", "text").unwrap();
    project.graph.connect_ports("tx.send", "text", "tts.self", "text").unwrap();
    let saved = core.save_project(project).unwrap();
    let project_id = saved.id;
    assert!(core.select_project(saved, core.revoke_delivery()));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let (speech, spoken) = channel();
    core.set_message_hooks(None, Some(Arc::new(move |msg| {
        speech.send((msg.stage, msg.translations.clone())).unwrap();
        Ok(())
    })));
    assert!(core.send_focused_text(core.delivery_epoch(), project_id, &id, "今日"));
    let (stage, translations) = spoken.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(stage, SpeechStage::Translated);
    assert_eq!(translations, ["deepl-free:EN-US:今日"]);
    assert!(spoken.try_recv().is_err());
}
