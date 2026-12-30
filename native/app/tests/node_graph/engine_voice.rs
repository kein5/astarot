//! The voice of a speech node that runs with VOICEVOX: chosen in its detail panel among the voices
//! the engine lists, and held by the node.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

use astarot_i18n::keys::voice_ui::{engine as engine_text, voicevox as voicevox_text};
use astarot_platform::RecordingUrlOpener;

use super::*;

/// An engine that answers its version and two speakers, and counts what it is asked.
struct Engine {
    url: String,
    asked: Arc<AtomicUsize>,
}

impl Engine {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                let mut request = Vec::new();
                let mut part = [0; 1024];
                while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut part) {
                        Ok(read) if read > 0 => request.extend_from_slice(&part[..read]),
                        _ => break,
                    }
                }
                let body = if request.starts_with(b"GET /version") {
                    json!("0.26.1")
                } else {
                    json!([
                        { "name": "四国めたん", "styles": [{ "id": 2, "name": "ノーマル" }] },
                        { "name": "ずんだもん", "styles": [{ "id": 3, "name": "ノーマル" }, { "id": 1, "name": "あまあま" }] },
                    ])
                }.to_string();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        Self { url, asked }
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

const CARD: &str = "読み上げ";

fn speech_workflow(desk: &Desk, kind: &str) -> Project {
    let core = desk.run.realtime.backend().core();
    let mut plan = core.default_project().duplicate("声を選ぶ".into());
    let speech = plan.graph.nodes.iter_mut().find(|node| node.id == "tts.self").unwrap();
    (speech.kind, speech.version) = (kind.into(), 2);
    plan.graph.rename_node("tts.self", CARD).unwrap();
    plan
}

/// Shows a saved workflow whose speech node is of `kind`.
fn workflow_with(desk: &mut Desk, kind: &str) -> Project {
    let plan = speech_workflow(desk, kind);
    let plan = desk.run.realtime.backend().core().save_project(plan).expect("the workflow is saved");
    show_it(desk, &plan);
    plan
}

fn show_it(desk: &mut Desk, plan: &Project) {
    desk.show_workflow("声を選ぶ");
    desk.until("the workflow is shown", |desk| desk.app.node_graph().current_plan_id() == plan.id && desk.find(Role::Button, &show(CARD)).is_some());
}

/// Opens the detail panel of the speech node.
fn open_panel(desk: &mut Desk) {
    desk.go_to(&show(CARD));
    let body = desk.on_card("tts.self", 142.0, 62.0);
    desk.click(body);
    desk.frames(20);
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Node("tts.self".into()));
}

fn choose(desk: &mut Desk, voice: &str) {
    desk.click_on(Role::ComboBox, &engine_text::VOICE.to_string());
    desk.frames(20);
    desk.click_on(Role::ListBoxOption, voice);
    desk.frames(3);
}

fn own(desk: &Desk) -> Option<(&'static str, String, String, String)> {
    desk.node("tts.self").own_engine_voice().map(|(engine, voice)| (engine, voice.id, voice.speaker, voice.style))
}

#[test]
fn a_node_holds_the_voice_chosen_among_those_its_engine_lists() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let engine = Engine::start();
    let mut desk = Desk::sized(1280.0, 1100.0, 100);
    let core = Arc::clone(desk.run.realtime.backend().core());
    core.config().update("VOICE_SETTINGS", |saved| {
        let mut saved = saved.clone();
        saved["voicevox_url"] = json!(engine.url);
        saved
    });
    let common = ["VOICE_SETTINGS", "TTS_ENGINE_VOICES"].map(|key| desk.config(key));
    let plan = workflow_with(&mut desk, "core.tts.voicevox_app");
    open_panel(&mut desk);

    // The engine is another program: it is asked when the user says so.
    desk.frames(30);
    let check = format!("VOICEVOX: {}", engine_text::RECHECK);
    let list = engine_text::VOICE.to_string();
    assert_eq!((engine.asked(), desk.get(Role::ComboBox, &list).is_disabled()), (0, true));
    save_offscreen_png(&desk.target, "engine-voice-before.png");
    assert!(!desk.labels().contains(&tr!(ng::SETUP_OPEN_PAGE, page = PageId::Tts.label().to_string()).to_string()), "the voice is chosen here");
    desk.click_on(Role::Button, &check);
    desk.until("the voices are listed", |desk| !desk.get(Role::ComboBox, &list).is_disabled());
    assert_ne!(engine.asked(), 0);
    assert_eq!(own(&desk), None);

    choose(&mut desk, "ずんだもん（ノーマル）");
    let zundamon = Some(("voicevox", "3".to_owned(), "ずんだもん".to_owned(), "ノーマル".to_owned()));
    assert_eq!(own(&desk), zundamon);
    save_offscreen_png(&desk.target, "engine-voice-chosen.png");
    assert_eq!(["VOICE_SETTINGS", "TTS_ENGINE_VOICES"].map(|key| desk.config(key)), common, "the common settings stay");
    desk.click_on(Role::Button, &flow_text::SAVE_PLAN.to_string());
    let read = || core.saved_projects().into_iter().find(|saved| saved.id == plan.id).unwrap();
    desk.until("the workflow is saved", |_| read().revision > plan.revision);

    // Another window over the same files names the voice without asking the engine.
    let before = engine.asked();
    desk.app = desk.run.build_app();
    desk.ctx = Context::new(desk.app.theme().to_cpui_theme());
    desk.ctx.set_window_focused(true);
    desk.frames(4);
    show_it(&mut desk, &plan);
    open_panel(&mut desk);
    assert_eq!(own(&desk), zundamon);
    assert!(shown(&desk, Role::ComboBox, &list).contains("ずんだもん"), "{:?}", shown(&desk, Role::ComboBox, &list));
    assert_eq!(engine.asked(), before);

    desk.click_on(Role::Button, &ng::settings::USE_COMMON.to_string());
    desk.frames(3);
    assert_eq!(own(&desk), None);

    // The details follow the voice that the common settings read with, while the edit is open too.
    let chosen = json!({ "japanese_engine": "voicevox", "voicevox_url": engine.url, "engine_voice_id": "1", "engine_voice_speaker": "ずんだもん", "engine_voice_style": "あまあま" });
    let link = Arc::clone(desk.run.realtime.link());
    let change = astarot_core::protocol::input::VoiceSettingsChange::from_value(&chosen);
    link.request_command(astarot_core::dispatch::CoreCommand::SetVoiceSettings(change));
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    desk.until("the details show the common voice", |desk| shown(desk, Role::ComboBox, &list).contains("あまあま"));
    assert_eq!(own(&desk), None);
    desk.done();
}

/// Shows the detail panel of an in-app VOICEVOX node. The voice packs `packs` are there and VOICEVOX
/// itself is not: the list comes from the packs. Answers the pages it opens.
fn in_app(desk: &mut Desk, packs: &[&str]) -> Arc<RecordingUrlOpener> {
    let core = Arc::clone(desk.run.realtime.backend().core());
    for pack in astarot_ops::downloads::catalog::catalog().into_iter().filter(|model| packs.contains(&&*model.id)) {
        let folder = core.config().path().parent().unwrap().join("downloaded_models").join(pack.id).join(pack.revision);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(&pack.artifacts[0].filename), b"vvm").unwrap();
    }
    let opened = Arc::new(RecordingUrlOpener::default());
    desk.app = SettingsApp::new(
        desk.run.realtime.config(),
        Platform { urls: Arc::clone(&opened) as _, ..Platform::noop("0.10.0-test", true) },
        jp_font_config(),
    )
    .with_graph_workspace(true)
    .with_realtime(Arc::clone(&desk.run.realtime))
    .with_close_config_on_exit(false)
    .with_bench_disabled();
    desk.frames(4);
    workflow_with(desk, "core.tts.voicevox_core");
    open_panel(desk);
    desk.until("the voices are listed", |desk| !desk.get(Role::ComboBox, &engine_text::VOICE.to_string()).is_disabled());
    opened
}

#[test]
fn the_credit_and_the_terms_of_an_in_app_voice_stand_under_its_choice() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::sized(1280.0, 1100.0, 100);
    let opened = in_app(&mut desk, &["voicevox-vvm-0"]);
    let list = engine_text::VOICE.to_string();
    choose(&mut desk, "四国めたん（ノーマル）");
    assert_eq!(own(&desk).map(|(engine, id, ..)| (engine, id)), Some(("voicevox_core", "2".into())));
    save_offscreen_png(&desk.target, "engine-voice-in-app.png");

    let credit = tr!(voicevox_text::CREDIT, credit = "VOICEVOX:四国めたん").to_string();
    let words = desk.ctx.accessibility().nodes.iter().find(|(_, node)| [node.label(), node.value()].contains(&Some(credit.as_str())))
        .unwrap_or_else(|| panic!("no credit in {:#?}", desk.labels())).1.bounds().unwrap();
    let field = desk.get(Role::ComboBox, &list).bounds().unwrap();
    assert!(words.y0 >= field.y1 && words.y0 - field.y1 < 60.0, "{field:?} {words:?}");
    assert!(field.width() > 300.0, "a voice's style has no room in {field:?}");
    assert!(opened.opened().is_empty());
    desk.click_on(Role::Button, &tr!(voicevox_text::TERMS, name = "四国めたん").to_string());
    assert_eq!(opened.opened().len(), 1, "{:?}", opened.opened());
    desk.done();
}

#[test]
fn the_speech_page_leads_to_the_node_whose_engine_has_no_voice() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::sized(1280.0, 1100.0, 100);
    let core = Arc::clone(desk.run.realtime.backend().core());
    let link = Arc::clone(desk.run.realtime.link());
    let reads = |engine: &str| {
        let change = astarot_core::protocol::input::VoiceSettingsChange::from_value(&json!({ "mode": "original", "output_device": "out-a", "japanese_engine": engine }));
        link.request_command(astarot_core::dispatch::CoreCommand::SetVoiceSettings(change));
        assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
        assert_eq!(core.config().get("VOICE_SETTINGS")["japanese_engine"], engine, "the settings are taken");
    };
    reads("speechcpp");
    // Finish wiring before showing the workflow. Saving a second revision while
    // it is open can make the library reload close the drawer after the click.
    let mut plan = speech_workflow(&desk, "core.tts.voicevox_app");
    // VOICEVOX needs a voice for the Japanese source, not the English translation.
    plan.graph.disconnect_edge("tx.send", "text", "tts.self", "text").unwrap();
    plan.graph.connect_ports("in.chat", "text", "tts.self", "text").unwrap();
    plan.sync_runtime_from_graph();
    let plan = core.save_project(plan).unwrap();
    show_it(&mut desk, &plan);
    assert!(core.select_project(plan.clone(), core.delivery_epoch()));
    let to_page = |desk: &mut Desk| {
        desk.app.open_common_settings();
        desk.app.settings_frame_mut().open_page(PageId::Tts);
        desk.frames(4);
    };
    let words = tr!(ng::settings::VOICE_UNSET, name = plan.name.as_str()).to_string();
    let open = tr!(ng::settings::OPEN_NODE, name = CARD).to_string();
    to_page(&mut desk);
    desk.until("the page says that the node has no voice", |desk| desk.labels().contains(&words));
    save_offscreen_png(&desk.target, "engine-voice-page.png");
    desk.click_on(Role::Button, &open);
    desk.frames(20);
    assert!(desk.app.is_graph_workspace());
    let graph = desk.app.node_graph();
    assert_eq!((graph.current_plan_id(), &graph.drawer), (plan.id, &DetailDrawer::Node("tts.self".into())));

    // With the same engine the voice of the page is the node's too: it is chosen there.
    reads("voicevox");
    to_page(&mut desk);
    desk.until("the node has its voice from the page", |desk| !desk.labels().contains(&words));
    desk.done();
}

#[test]
fn the_button_to_the_terms_ends_where_the_other_buttons_of_the_panel_do() {
    let _lang = astarot_i18n::testing::use_language("ja");
    // Large text leaves no room beside the words of a row: its button stands under them.
    for (width, height, scale) in [(1280.0, 1100.0, 100), (1920.0, 1600.0, 150)] {
        let mut desk = Desk::sized(width, height, scale);
        in_app(&mut desk, &["voicevox-vvm-6", "voicevox-vvm-8", "voicevox-vvm-11"]);
        let edge = |desk: &Desk, button: &str| desk.get(Role::Button, button).bounds().unwrap();
        let terms = |name: &str| tr!(voicevox_text::TERMS, name = name).to_string();
        let copy = tr!(voicevox_text::TERMS_ARCHIVED, name = "WhiteCUL", date = "2025-01-16").to_string();
        for (voice, credit, button) in [
            ("No.7（ノーマル）", "VOICEVOX:No.7", terms("No.7")),
            ("櫻歌ミコ（ノーマル）", "VOICEVOX:櫻歌ミコ", terms("櫻歌ミコ")),
            ("ナースロボ＿タイプＴ（ノーマル）", "VOICEVOX:ナースロボ＿タイプＴ", terms("ナースロボ＿タイプＴ")),
            ("WhiteCUL（ノーマル）", "VOICEVOX:WhiteCUL", copy),
        ] {
            choose(&mut desk, voice);
            save_offscreen_png(&desk.target, &format!("engine-voice-terms-{scale}-{}.png", credit.trim_start_matches("VOICEVOX:")));
            let place = edge(&desk, &button);
            let field = desk.get(Role::ComboBox, &engine_text::VOICE.to_string()).bounds().unwrap();
            for other in [edge(&desk, &ng::settings::USE_COMMON.to_string()), field] {
                assert!((place.x1 - other.x1).abs() < 0.5, "{scale}% {voice}: {place:?} {other:?}");
            }
            let credit = tr!(voicevox_text::CREDIT, credit = credit).to_string();
            let words = desk.ctx.accessibility().nodes.iter().find(|(_, node)| [node.label(), node.value()].contains(&Some(credit.as_str())))
                .unwrap_or_else(|| panic!("no {credit}")).1.bounds().unwrap();
            assert!(place.x0 >= field.x0, "{scale}% {voice}: {place:?} is wider than {field:?}");
            assert!(words.x1 <= place.x0 || words.y1 <= place.y0, "{scale}% {voice}: {words:?} {place:?}");
        }
        desk.done();
    }
}

#[test]
fn reading_sliders_edit_the_nodes_engine_independently_of_the_page_engine() {
    use engine_text::audio_query as reading;
    let _lang = astarot_i18n::testing::use_language("ja");
    for (kind, engine) in [
        ("core.tts.voicevox_app", "voicevox"),
        ("core.tts.voicevox_core", "voicevox_core"),
        ("core.tts.aivis", "aivis"),
        ("core.tts.sharevox", "sharevox"),
        ("core.tts.coeiroink", "coeiroink"),
    ] {
        let mut desk = Desk::sized(1280., 1100., 100);
        let mut expected = desk.config("VOICE_SETTINGS");
        workflow_with(&mut desk, kind);
        open_panel(&mut desk);
        assert_eq!(desk.config("VOICE_SETTINGS"), expected);
        for label in [reading::SPEED, reading::VOLUME, reading::PITCH, reading::INTONATION] {
            assert!(!desk.get(Role::Slider, &label.to_string()).is_disabled());
        }
        let pitch = reading::PITCH.to_string();
        desk.click_on(Role::Slider, &pitch);
        desk.key(Key::Left);
        expected[format!("{engine}_pitch")] = json!("-0.01");
        desk.until("only the node engine's pitch changes", |d| d.config("VOICE_SETTINGS") == expected);
        if engine == "voicevox" {
            desk.frames(5);
            save_offscreen_png(&desk.target, "voicevox-drawer.png");
        }
    }
}
