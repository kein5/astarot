//! The log page in the whole app: from the sidebar to its rows, over a core that sends the lines.

mod support;

use std::sync::Arc;

use astarot_core::backend::Options as CoreOptions;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::Core;
use astarot_core::errors::{ErrorReply, UiErrorCode};
use astarot_i18n::keys::config_page::side_menu_labels;
use astarot_i18n::keys::{io_flow, node_graph as ng};
use astarot_i18n::tr;
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_ui::{RealtimeController, SettingsApp};
use cpui::accesskit::Role;
use cpui::{Color, Key, Offscreen};
use ng::log as words;
use segal_cpui::{FontConfig, FontStrategy};
use serde_json::{Value, json};
use support::{Stage, TIMEOUT};

struct Run {
    _dir: tempfile::TempDir,
    realtime: Arc<RealtimeController>,
}

impl Run {
    fn start(scale: u32) -> Self {
        Self::with_talk_ai(scale, false)
    }

    fn with_talk_ai(scale: u32, on: bool) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        // Nothing leaves the process, and no window opens over the page.
        let settings = json!({
            "FIRST_RUN_SETUP_AUTO_OPEN": false,
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
            "UI_SCALING": scale,
            "WORKFLOW_SIDEBAR_WIDTH": 274,
            "EXPERIMENTAL_FEATURES": { "talk_ai_conversation": on },
        });
        std::fs::write(dir.path().join("config.json"), settings.to_string()).expect("write config.json");
        let mut options = CoreOptions::new(Environment {
            version: "0.10.0-test".to_owned(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        options.services.secret_store = Arc::new(|_| MemoryStore::new());
        options.services.ops.telemetry_forced_off = Arc::new(|| true);
        options.services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
        options.services.vr.steamvr_install = None;
        options.services.gpu_memory = Arc::new(|| Ok(Vec::new()));
        options.services.machine_memory = Arc::new(Default::default);
        let realtime = RealtimeController::start(options, Err(OverlayError::Unsupported("headless test")));
        assert!(realtime.wait_ready(TIMEOUT), "the core did not finish its start-up");
        Self { _dir: dir, realtime }
    }

    fn core(&self) -> &Arc<Core> {
        self.realtime.backend().core()
    }

    fn stage(&self, width: f32, height: f32) -> Stage<SettingsApp> {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("the repository");
        let strategy = FontStrategy::discover_bundled_in(&[repo]);
        assert!(strategy.font_file_path().is_some(), "missing bundled Japanese font");
        let fonts = FontConfig { strategy, ..FontConfig::default() };
        let app = SettingsApp::new(self.realtime.config(), Platform::noop("0.10.0-test", true), fonts.clone())
            .with_graph_workspace(true)
            .with_realtime(Arc::clone(&self.realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let theme = app.theme().to_cpui_theme();
        let mut stage = Stage::new(app, theme, width, height);
        stage.target = Offscreen::with_fonts(width, height, 1.0, &fonts.to_cpui_font_set()).expect("offscreen");
        stage.frames(4);
        stage
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.realtime.shutdown();
    }
}

fn said(core: &Core, text: &str, translation: &str) {
    core.run(200, "/run/transcription_send_mic_message", json!({ "original": { "message": text }, "translations": [{ "message": translation }] }));
}

fn heard(core: &Core, text: &str) {
    core.run(200, "/run/transcription_receive_speaker_message", json!({ "original": { "message": text }, "translations": [] }));
}

fn typed(core: &Core, id: &str, text: &str, outputs: Value) {
    traced(core, id, text, json!({ "deliver": 12 }), outputs);
}

fn traced(core: &Core, id: &str, text: &str, stages: Value, outputs: Value) {
    core.run(200, "/run/io_trace", json!({
        "id": id, "input": "chat", "text": text, "translations": [], "origin": "send", "stages": stages, "outputs": outputs,
    }));
}

fn answered(core: &Core, id: u64, text: &str, cut: bool) {
    core.run(200, "/run/talk_ai_answer", json!({ "session_id": 1, "id": id, "text": text, "cut": cut }));
}

/// One realtime line of the microphone or of Listening, from its final text to its outcome.
fn line(core: &Core, source: &str, item: usize, text: &str, translation: &str, outputs: Value, outcome: (&str, Value)) {
    let row = |state: &str| json!({
        "source": source, "generation": 1, "namespace": "c", "item_id": item.to_string(), "start_order": item,
        "connection_revision": 1, "revision": 1, "state": state, "text": text, "translations": [], "speakers": [],
    });
    let caption = |more: Value| {
        let mut row = row("final");
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        core.run(200, "/run/realtime_caption", row);
    };
    caption(json!({}));
    if outputs.is_object() {
        core.run(200, "/run/io_trace", json!({
            "id": format!("c:{item}"), "input": if source == "mic" { "voice" } else { source }, "text": text, "translations": [translation], "origin": "final",
            "stages": { "wait": 2, "translate": 184, "deliver": 9 }, "outputs": outputs,
        }));
    }
    if !translation.is_empty() {
        caption(json!({ "state": "translated", "original": { "message": text }, "translations": [{ "message": translation }] }));
    }
    if !outcome.0.is_empty() {
        caption(json!({ "state": "outcome", "outcome": outcome.0, "reason": outcome.1 }));
    }
}

/// An evening in VRChat, with every kind of entry and every kind of result.
fn evening(core: &Core) {
    let sent = json!({ "chatbox": { "state": "sent", "at_ms": 194 } });
    let spoken = json!({ "chatbox": { "state": "sent", "at_ms": 193 }, "speech": { "state": "playing", "at_ms": 640, "asked_ms": 188, "synthesis_ms": 388 } });
    let ok = || ("delivered", Value::Null);
    line(core, "speaker", 1, "Hey, is this your first time in this world?", "ねえ、このワールドは初めて？", json!({}), ok());
    line(core, "mic", 2, "はい、初めてです", "Yes, it's my first time", spoken.clone(), ok());
    line(core, "mic", 3, "友だちに教えてもらいました", "A friend told me about it", spoken, ok());
    line(core, "speaker", 4, "Nice! The view from the top of the tower is great. Want me to show you around?", "いいね！塔の上からの眺めが最高だよ。案内しようか？", json!({}), ok());
    line(core, "mic", 5, "えっと", "", Value::Null, ("not_delivered", json!("quiet")));
    let read = "gonna grab a drink, brb";
    core.run(200, "/run/transcription_ocr_message", json!({
        "id": "transcription-ocr-1", "original": { "message": read }, "translations": [{ "message": "飲み物を取ってくる、すぐ戻るね" }], "source": "ocr",
    }));
    core.run(200, "/run/io_trace", json!({
        "id": "transcription-ocr-1", "input": "ocr", "text": read, "origin": "reading",
        "stages": { "reading": 86, "wait": 0, "translate": 142, "deliver": 6 }, "outputs": {},
    }));
    typed(core, "m-1", "いってらっしゃい", json!({ "chatbox": { "state": "sent", "at_ms": 11 } }));
    line(core, "mic", 6, "そのアバター、どこで見つけたんですか？ すごく似合っていますね。色も好きです。今度同じお店を見に行ってみようと思います", "Where did you find that avatar? It really suits you. I like the colors too. I'm thinking of checking out the same shop sometime", sent.clone(), ok());
    core.run(200, "/run/audio_device_switched", json!({ "source": "mic", "old_device": { "name": "USB マイク" }, "new_device": { "name": "ヘッドセット" } }));
    line(core, "mic", 7, "聞こえますか", "", json!({ "chatbox": { "state": "superseded", "at_ms": null } }), ("not_delivered", json!("superseded")));
    line(core, "mic", 8, "もしもし", "Hello?", json!({ "chatbox": { "state": "failed", "at_ms": null } }), ok());
    line(core, "speaker", 9, "Yep, loud and clear", "うん、よく聞こえるよ", json!({}), ok());
    line(core, "mic", 10, "よかった", "", Value::Null, ("", Value::Null));
}

/// The names of the rows in view, without their times.
fn rows(stage: &Stage<SettingsApp>) -> Vec<String> {
    let clock = |label: &str| label.len() > 8 && label.as_bytes()[2] == b':' && label.as_bytes()[5] == b':';
    stage.labels(Role::Button).into_iter().filter(|label| clock(label)).map(|label| label[10..].to_owned()).collect()
}

fn row(stage: &Stage<SettingsApp>, words: &str) -> String {
    stage.labels(Role::Button).into_iter().find(|label| label.contains(words)).unwrap_or_else(|| panic!("no row says {words}"))
}

fn open(stage: &mut Stage<SettingsApp>) {
    stage.click(Role::Button, &ng::sidebar::LOG.to_string());
}

/// A toggle's or a button's name on screen, whatever its role.
fn press(stage: &mut Stage<SettingsApp>, name: &str) {
    let role = stage
        .ctx
        .accessibility()
        .nodes
        .into_iter()
        .find(|(_, n)| n.label() == Some(name) && n.role() != Role::Label)
        .unwrap_or_else(|| panic!("nothing is named {name}"))
        .1
        .role();
    stage.click(role, name);
}

fn shot(stage: &Stage<SettingsApp>, name: &str) {
    let Ok(dir) = std::env::var("ASTAROT_GRAPH_SHOT_DIR") else { return };
    std::fs::create_dir_all(&dir).expect("create screenshot dir");
    let snap = stage.target.snapshot();
    let pixels = snap.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 0xff]).collect();
    let picture = image::RgbaImage::from_raw(snap.width, snap.height, pixels).expect("a picture");
    picture.save(std::path::Path::new(&dir).join(name)).expect("the picture is written");
}

/// Whether the row that has the keyboard shows it: its left edge is another color than its inside.
fn ringed(stage: &Stage<SettingsApp>) -> bool {
    let (role, name) = stage.focused().expect("something has the keyboard");
    let row = stage.node(role, &name).bounds().expect("the row's place");
    let snap = stage.target.snapshot();
    let at = |x: f64| snap.pixels[(f64::midpoint(row.y0, row.y1) as u32 * snap.width + (row.x0 + x) as u32) as usize] & 0xff_ffff;
    at(1.) != at(5.)
}

#[test]
fn what_went_in_and_out_is_logged_before_the_page_is_opened_and_can_be_narrowed_by_kind() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    open(&mut stage);
    assert!(stage.says(&words::EMPTY.to_string()));
    shot(&stage, "log-empty.png");
    press(&mut stage, &io_flow::FILE_MIC.to_string());
    press(&mut stage, &words::CLEAR_FILTER.to_string());
    assert!(stage.says(&words::EMPTY.to_string()));
    stage.key(Key::Escape);

    // The page is closed while these come.
    said(run.core(), "おはよう", "Good morning");
    heard(run.core(), "Hello there");
    typed(run.core(), "m-1", "よろしく", json!({ "chatbox": { "state": "sent", "at_ms": 11 } }));
    run.core().notify_error(
        "/run/message_output_error",
        ErrorReply::new(UiErrorCode::MessageOutputFailed, json!({ "id": null, "source": "mic", "output": "websocket" })),
    );
    stage.frames(3);
    open(&mut stage);
    let listed = rows(&stage);
    assert_eq!(listed.len(), 4, "{listed:?}");
    assert_eq!(listed[0], "マイク  おはよう  Good morning");
    assert_eq!(listed[1], "聞き取り  Hello there  ");
    assert_eq!(listed[2], "手入力  よろしく    送信済み  11 ms");
    assert!(listed[3].starts_with("通知  "));
    assert!(stage.says("4件"));
    shot(&stage, "log-few.png");

    press(&mut stage, &io_flow::FILE_MIC.to_string());
    assert_eq!(rows(&stage), ["マイク  おはよう  Good morning"]);
    assert!(stage.says("1件"));
    press(&mut stage, &io_flow::FILE_SPEAKER.to_string());
    assert_eq!(rows(&stage).len(), 2, "a second kind is added to the first");
    shot(&stage, "log-filtered.png");
    press(&mut stage, &io_flow::FILE_MIC.to_string());
    assert_eq!(rows(&stage), ["聞き取り  Hello there  "]);
    press(&mut stage, &io_flow::FILE_SPEAKER.to_string());
    assert_eq!(rows(&stage).len(), 4, "with no kind chosen, all are listed");
    press(&mut stage, &io_flow::FILE_OCR.to_string());
    assert!(rows(&stage).is_empty());
    assert!(stage.says("記録はまだありません（チャット読み取り）"));
    press(&mut stage, &words::ALL.to_string());
    assert_eq!(rows(&stage).len(), 4);
}

/// Whether something to press has the name.
fn offers(stage: &Stage<SettingsApp>, name: &str) -> bool {
    stage.ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(name) && n.role() != Role::Label)
}

#[test]
fn the_answers_of_talk_ai_are_listed_and_their_kind_is_offered_while_there_is_use_for_it() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let talk = side_menu_labels::TALK_AI.to_string();
    let tells = |stage: &Stage<SettingsApp>| {
        let note = words::KEPT_TALK_AI.to_string();
        stage.ctx.accessibility().nodes.iter().any(|(_, n)| n.description().is_some_and(|text| text.contains(&note)))
    };
    {
        let run = Run::start(100);
        let mut stage = run.stage(1280.0, 720.0);
        open(&mut stage);
        assert!(!offers(&stage, &talk) && !tells(&stage), "Talk AI is off");
        // Answers from before it was turned off stay, and so does the way to list them alone.
        heard(run.core(), "Hello there");
        answered(run.core(), 1, "雨は夕方にはやみそうです。", false);
        stage.frames(3);
        assert_eq!(rows(&stage), ["聞き取り  Hello there  ", "おしゃべりAI  雨は夕方にはやみそうです。  "]);
        press(&mut stage, &talk);
        assert_eq!(rows(&stage), ["おしゃべりAI  雨は夕方にはやみそうです。  "]);
        // The answer is stopped while it plays.
        answered(run.core(), 1, "雨は夕方にはやみそうです。", true);
        stage.frames(3);
        assert_eq!(rows(&stage), ["おしゃべりAI  雨は夕方にはやみそうです。    途中まで"]);
        // As many other entries as the log keeps take its place, and the list is not left empty.
        for i in 0..astarot_ui::io_log::KEEP {
            heard(run.core(), &i.to_string());
            if i % 100 == 99 {
                stage.app.sync_voice();
            }
        }
        stage.frames(3);
        assert!(!offers(&stage, &talk));
        assert!(stage.says("500件") && !rows(&stage).is_empty());
    }
    let run = Run::with_talk_ai(100, true);
    let mut stage = run.stage(1280.0, 720.0);
    open(&mut stage);
    assert!(offers(&stage, &talk) && tells(&stage), "it is offered before the first answer");
    evening(run.core());
    answered(run.core(), 1, "このワールドは、塔の上から街全体を見渡せるのが特徴です。夜は花火が上がることもあります。", false);
    answered(run.core(), 2, "ほかにおすすめするなら、", true);
    stage.frames(3);
    let cut = row(&stage, "ほかにおすすめ");
    stage.click(Role::Button, &cut);
    assert!(stage.says(&words::CUT_SHORT.to_string()));
    shot(&stage, "log-talk-ai.png");
}

#[test]
fn all_that_comes_while_no_window_is_drawn_is_logged_in_its_order() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    // More than the link to the core keeps, over two turns of the app without a frame.
    for turn in 0..2 {
        for i in 0..200 {
            said(run.core(), &format!("{turn}-{i}"), "");
        }
        stage.app.sync_voice();
    }
    run.core().notify_error(
        "/run/message_output_error",
        ErrorReply::new(UiErrorCode::MessageOutputFailed, json!({ "id": null, "source": "mic", "output": "websocket" })),
    );
    said(run.core(), "おはよう", "");
    stage.app.sync_voice();
    open(&mut stage);
    assert!(stage.says("402件"));
    let listed = rows(&stage);
    let [.., before, notice, last] = listed.as_slice() else { panic!("{listed:?}") };
    assert!(before.contains("1-199") && notice.starts_with("通知  ") && last.contains("おはよう"), "{listed:?}");
}

#[test]
fn a_row_opens_and_closes_without_the_pointer_and_escape_goes_back_one_step_at_a_time() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    evening(run.core());
    open(&mut stage);
    shot(&stage, "log-evening.png");
    assert!(row(&stage, "よかった").ends_with("処理中…"));
    // Tab enters the list at its newest row, and the arrows go on from there.
    let newest = row(&stage, "よかった");
    stage.tab_to(Role::Button, &newest);
    for _ in 0..3 {
        stage.key(Key::Up);
    }
    let failed = row(&stage, "聞こえますか");
    assert_eq!(stage.focused(), Some((Role::Button, failed.clone())));
    stage.key(Key::Enter);
    assert!(stage.says("新しいメッセージを先に送ったため送信しませんでした"));
    assert!(!stage.says(&io_flow::state::SUPERSEDED.to_string()), "the reason is said once");
    shot(&stage, "log-details-reason.png");
    stage.key(Key::Home);
    assert_eq!(stage.focused().unwrap().1, row(&stage, "first time in this world"));
    shot(&stage, "log-focus.png");
    stage.key(Key::Escape);
    assert!(!stage.says(&words::CLOSE_DETAILS.to_string()), "the first Escape closes the details");
    assert_eq!(stage.focused().unwrap().1, row(&stage, "first time in this world"), "and leaves the keyboard where it is");
    assert!(stage.says(&words::TITLE.to_string()));
    stage.key(Key::Escape);
    assert!(!stage.says(&words::AT_LATEST.to_string()), "the second leaves the page");
    assert_eq!(stage.focused(), Some((Role::Button, ng::sidebar::LOG.to_string())));

    open(&mut stage);
    let long = row(&stage, "そのアバター");
    stage.click(Role::Button, &long);
    assert!(stage.says("I'm thinking of checking out the same shop sometime"));
    shot(&stage, "log-details.png");
}

#[test]
fn the_reason_for_one_output_leaves_the_other_its_own() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    open(&mut stage);
    let failed = json!({ "state": "failed", "at_ms": null });
    typed(run.core(), "m-1", "ひとつめ", json!({ "chatbox": failed, "speech": { "state": "not_spoken" } }));
    typed(run.core(), "m-2", "ふたつめ", json!({ "chatbox": { "state": "sent", "at_ms": 11 }, "speech": failed }));
    stage.frames(4);
    stage.click(Role::Button, &row(&stage, "ひとつめ"));
    assert!(stage.says(&words::SEND_FAILED.to_string()));
    let lanes = |stage: &Stage<SettingsApp>| stage.node(Role::Image, &words::TIME_HINT.to_string()).description().unwrap().to_owned();
    assert_eq!(lanes(&stage), "出力へ渡す：12 ms\n読み上げ：読み上げなし");
    stage.click(Role::Button, &row(&stage, "ふたつめ"));
    assert!(stage.says(&words::SENT_NOT_SPOKEN.to_string()));
    assert_eq!(lanes(&stage), "チャットボックス：出力へ渡す 12 ms、11 ms で送信");
}

/// From where to where `color` is seen in `area` of the screen, from its left edge.
fn drawn(stage: &Stage<SettingsApp>, area: cpui::accesskit::Rect, color: Color) -> Option<(f64, f64)> {
    let snap = stage.target.snapshot();
    let channel = |part: f32| (part * 255.).round() as u32;
    let color = channel(color.r) << 16 | channel(color.g) << 8 | channel(color.b);
    let seen: Vec<u32> = (area.x0 as u32..area.x1 as u32)
        .filter(|x| (area.y0 as u32..area.y1 as u32).any(|y| snap.pixels[(y * snap.width + x) as usize] & 0xff_ffff == color))
        .collect();
    Some((f64::from(*seen.first()?) - area.x0, f64::from(seen.last()? + 1) - area.x0))
}

#[test]
fn the_times_of_a_message_are_drawn_on_one_axis_and_grow_with_speech_that_starts_later() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    let palette = segal_cpui::SegalTheme::default().palette;
    open(&mut stage);
    heard(run.core(), "Hello there");
    let stages = json!({ "wait": 100, "translate": 400, "deliver": 20 });
    let sent = json!({ "state": "sent", "at_ms": 515 });
    traced(run.core(), "m-1", "おまたせしました", stages.clone(), json!({ "chatbox": sent, "speech": { "state": "queued" } }));
    traced(run.core(), "m-2", "すぐ行きます", json!({ "translate": 200 }), json!({ "chatbox": { "state": "off" } }));
    stage.frames(4);

    // The rows share an axis, so that the longer of two messages has the longer bar.
    let bar = |stage: &Stage<SettingsApp>, words: &str| {
        let row = stage.node(Role::Button, &row(stage, words)).bounds().unwrap();
        drawn(stage, row, palette.speaker_c).map(|(from, to)| to - from)
    };
    let (long, short) = (bar(&stage, "おまたせ").unwrap(), bar(&stage, "すぐ行きます").unwrap());
    assert!((long / short - 2.).abs() < 0.2, "{long} and {short} for 400 and 200 ms");
    assert_eq!(bar(&stage, "Hello there"), None);
    assert!(row(&stage, "おまたせ").ends_with("  515 ms"));

    stage.click(Role::Button, &row(&stage, "おまたせ"));
    assert!(bar(&stage, "おまたせ").is_none(), "an open row has the whole chart in place of the small one");
    let node = |stage: &Stage<SettingsApp>| stage.node(Role::Image, &words::TIME_HINT.to_string());
    let chart = |stage: &Stage<SettingsApp>| node(stage).bounds().unwrap();
    let said = |stage: &Stage<SettingsApp>| node(stage).description().unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(
        said(&stage),
        [
            "翻訳：待ち 100 ms、400 ms（100 ms から）",
            "チャットボックス：出力へ渡す 20 ms（500 ms から）、515 ms で送信",
            "読み上げ：読み上げ待ち",
        ]
    );
    let (from, to) = drawn(&stage, chart(&stage), palette.speaker_c).unwrap();
    let per_ms = (to - from) / 400.;
    shot(&stage, "log-times-queued.png");

    // The speech starts, through the voice changer.
    let speech = json!({ "state": "playing", "at_ms": 900, "asked_ms": 505, "synthesis_ms": 300, "converted": true, "conversion_ms": 100 });
    traced(run.core(), "m-1", "おまたせしました", stages, json!({ "chatbox": sent, "speech": speech }));
    stage.frames(4);
    assert!(row(&stage, "おまたせ").ends_with("  900 ms"), "the guide is no part of it");
    assert_eq!(
        said(&stage)[2..],
        ["読み上げ：読み上げ待ち 95 ms（505 ms から）、音声合成 300 ms（600 ms から）、900 ms で再生開始", "ボイスチェンジャー：目安 100 ms（900 ms から）"]
    );
    let (translation, synthesis) = (drawn(&stage, chart(&stage), palette.speaker_c).unwrap(), drawn(&stage, chart(&stage), palette.primary).unwrap());
    let now_per_ms = (translation.1 - translation.0) / 400.;
    assert!(now_per_ms < per_ms, "the axis holds what came later");
    assert!((translation.0 - from).abs() < 100. * per_ms, "the names stay where they are");
    assert!(((synthesis.0 - translation.0) / now_per_ms - 500.).abs() < 6., "it began 500 ms after the translation: {translation:?}, {synthesis:?}");
    assert!(((synthesis.1 - synthesis.0) / now_per_ms - 300.).abs() < 6.);
    let hint = stage.node(Role::Button, &words::TIME_HINT.to_string());
    let hint: Vec<_> = hint.description().unwrap().lines().map(str::to_owned).collect();
    assert_eq!(hint, [io_flow::origin::SEND, words::TIME_READ, words::TIME_GUIDE].map(|key| key.to_string()));
    shot(&stage, "log-times.png");
}

#[test]
fn what_others_said_and_wrote_has_its_times_too() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    open(&mut stage);
    evening(run.core());
    stage.frames(6);
    let mut times = |line: &str, took: &str| {
        let name = row(&stage, line);
        assert!(name.ends_with(took), "{name}");
        stage.click(Role::Button, &name);
        let chart = stage.node(Role::Image, &words::TIME_HINT.to_string());
        let lanes = chart.description().unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
        shot(&stage, &format!("log-times-{}.png", line.split(' ').next().unwrap()));
        stage.click(Role::Button, &name);
        lanes
    };
    assert_eq!(times("gonna grab", "  234 ms"), ["文字の読み取り：86 ms", "翻訳：142 ms（86 ms から）", "出力へ渡す：6 ms（228 ms から）"]);
    assert_eq!(times("Nice!", "  195 ms"), ["翻訳：待ち 2 ms、184 ms（2 ms から）", "出力へ渡す：9 ms（186 ms から）"]);
}

#[test]
fn the_row_the_keyboard_is_on_is_marked_after_every_key_even_when_it_was_out_of_view() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    open(&mut stage);
    for n in 1..=60 {
        said(run.core(), &format!("{n}番目"), "");
    }
    stage.frames(6);
    stage.tab_to(Role::Button, &row(&stage, "  60番目"));
    assert!(ringed(&stage), "Tab");
    for (key, name) in [
        (Key::Up, "  59番目"),
        (Key::Home, "  1番目"),
        (Key::End, "  60番目"),
        (Key::PageUp, "  50番目"),
        (Key::PageUp, "  40番目"),
        (Key::PageUp, "  30番目"),
        (Key::PageDown, "  40番目"),
        (Key::Enter, "  40番目"),
        (Key::Enter, "  40番目"),
        (Key::Space, "  40番目"),
        (Key::Escape, "  40番目"),
        (Key::Down, "  41番目"),
    ] {
        stage.key(key);
        stage.frames(3);
        assert_eq!(stage.focused(), Some((Role::Button, row(&stage, name))), "{key:?}");
        assert!(ringed(&stage), "{key:?} to {name}");
    }
}

#[test]
fn a_row_with_the_keyboard_keeps_it_while_new_entries_come() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    open(&mut stage);
    for n in 1..=40 {
        said(run.core(), &format!("{n}番目"), "");
    }
    stage.frames(6);
    let newest = row(&stage, "  40番目");
    stage.tab_to(Role::Button, &newest);
    let place = stage.node(Role::Button, &newest).bounds();
    for n in 41..=70 {
        said(run.core(), &format!("{n}番目"), "");
        stage.frames(2);
    }
    assert_eq!(stage.focused(), Some((Role::Button, newest.clone())));
    assert_eq!(stage.node(Role::Button, &newest).bounds(), place, "what the user is at stays put");
    assert!(ringed(&stage));
    let new = tr!(words::LATEST_NEW, count = 30).to_string();
    assert!(stage.says(&new), "the way to the end says how many came: {:?}", stage.labels(Role::Button));
    shot(&stage, "log-new.png");
    stage.key(Key::Down);
    assert_eq!(stage.focused().unwrap().1, row(&stage, "  41番目"));
    stage.click(Role::Button, &new);
    assert!(rows(&stage).last().unwrap().contains("  70番目"));
    assert!(!stage.says("新着"));
}

#[test]
fn an_open_entry_that_gives_way_leaves_the_page_as_if_it_was_closed() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    open(&mut stage);
    said(run.core(), "最初の一言", "");
    stage.frames(4);
    let first = row(&stage, "最初の一言");
    stage.click(Role::Button, &first);
    assert!(stage.says(&words::CLOSE_DETAILS.to_string()));
    for n in 1..=astarot_ui::io_log::KEEP {
        said(run.core(), &format!("{n}番目"), "");
        if n % 50 == 0 {
            stage.frames(1);
        }
    }
    stage.frames(4);
    assert!(stage.says(&tr!(words::COUNT, count = astarot_ui::io_log::KEEP).to_string()));
    assert!(!stage.says("最初の一言") && !stage.says(&words::CLOSE_DETAILS.to_string()));
    stage.key(Key::Escape);
    assert_eq!(stage.focused(), Some((Role::Button, ng::sidebar::LOG.to_string())), "Escape has only the page to leave");
}

/// The bounds of the buttons of the sidebar's pages, from the top.
fn page_buttons(stage: &Stage<SettingsApp>) -> [cpui::accesskit::Rect; 5] {
    [ng::sidebar::LOG, ng::sidebar::MODELS, astarot_ui::settings_frame::PageId::Hotkeys.label(), ng::sidebar::RESOURCES, ng::sidebar::SETTINGS]
        .map(|key| stage.node(Role::Button, &key.to_string()).bounds().expect("bounds"))
}

#[test]
fn the_sidebar_keeps_its_page_buttons_in_one_column_on_every_page_and_in_both_widths() {
    let _lang = astarot_i18n::testing::use_language("ja");
    for scale in [100, 200] {
        let run = Run::start(scale);
        let mut stage = run.stage(1280.0, 720.0);
        let wide = page_buttons(&stage);
        for pair in wide.windows(2) {
            assert!(pair[0].x0 == pair[1].x0 && pair[0].x1 == pair[1].x1, "one column: {wide:?}");
            assert!(pair[0].height() == pair[1].height() && pair[0].y1 < pair[1].y0, "one above the other: {wide:?}");
        }
        for (page, name) in [(ng::sidebar::LOG, "log"), (ng::sidebar::RESOURCES, "resources")] {
            stage.click(Role::Button, &page.to_string());
            if page == ng::sidebar::RESOURCES {
                assert!(stage.labels(Role::Dialog).contains(&page.to_string()));
                stage.key(Key::Escape);
                assert_eq!(page_buttons(&stage), wide);
                continue;
            }
            let selected = |stage: &Stage<SettingsApp>| stage.node(Role::Button, &page.to_string()).description() == Some(ng::sidebar::SELECTED.to_string().as_str());
            assert!(selected(&stage), "{name} at {scale}%");
            assert_eq!(page_buttons(&stage), wide, "{name} at {scale}%");
            stage.click(Role::Button, &ng::sidebar::COLLAPSE.to_string());
            // Folding takes the names away and moves none of the buttons.
            assert_eq!(page_buttons(&stage).map(|page| (page.y0, page.y1)), wide.map(|page| (page.y0, page.y1)), "{name} at {scale}%, folded");
            assert!(selected(&stage), "{name} at {scale}%, folded");
            stage.click(Role::Button, &ng::sidebar::MODELS.to_string());
            assert!(stage.labels(Role::Dialog).contains(&ng::sidebar::MODELS.to_string()));
            stage.key(Key::Escape);
            assert!(selected(&stage), "closing Models returns to the log at {scale}%");
            shot(&stage, &format!("sidebar-{name}-{scale}-folded.png"));
            stage.click(Role::Button, &ng::sidebar::EXPAND.to_string());
            stage.key(Key::Escape);
            assert!(!selected(&stage), "{name} at {scale}%");
        }
    }
}

#[test]
fn the_list_follows_new_entries_until_the_reader_goes_back_or_opens_one() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = Run::start(100);
    let mut stage = run.stage(1280.0, 720.0);
    let say = |stage: &mut Stage<SettingsApp>, n: usize| {
        said(run.core(), &format!("{n}番目"), "");
        stage.frames(4);
    };
    for n in 1..=60 {
        said(run.core(), &format!("{n}番目"), "");
    }
    open(&mut stage);
    let sees = |stage: &Stage<SettingsApp>, n: usize| rows(stage).iter().any(|row| row.contains(&format!("  {n}番目")));
    assert!(sees(&stage, 60) && !sees(&stage, 1), "the page opens at the newest entry");
    said(run.core(), "61番目", "");
    for _ in 0..6 {
        stage.frames(1);
        assert!(!stage.says("新着"), "an entry that is followed is not said to be new");
    }
    assert!(sees(&stage, 61));

    let top = row(&stage, "  61番目");
    stage.tab_to(Role::Button, &top);
    stage.key(Key::Home);
    assert!(sees(&stage, 1));
    say(&mut stage, 62);
    assert!(sees(&stage, 1) && !sees(&stage, 62), "a new entry does not take the reader away");
    shot(&stage, "log-back.png");
    stage.click(Role::Button, &tr!(words::LATEST_NEW, count = 1).to_string());
    assert!(sees(&stage, 62));

    // An open entry stays where it is read.
    let read = row(&stage, "  60番目");
    stage.click(Role::Button, &read);
    let place = stage.node(Role::Button, &read).bounds().unwrap();
    for n in 63..=70 {
        say(&mut stage, n);
    }
    assert_eq!(stage.node(Role::Button, &read).bounds().unwrap(), place);
    // A second press closes it, and pressing twice in one breath leaves it as it was.
    stage.click(Role::Button, &read);
    assert!(!stage.says(&words::CLOSE_DETAILS.to_string()));
    stage.click(Role::Button, &read);
    stage.click(Role::Button, &read);
    assert!(!stage.says(&words::CLOSE_DETAILS.to_string()));
}

#[test]
fn every_part_of_the_page_stays_inside_it_at_each_size_and_language() {
    for (name, lang, width, height, scale, talk_ai) in [
        ("1280-200", "ja", 1280., 720., 200, false),
        ("1280-en", "en", 1280., 720., 100, false),
        ("1280-en-200", "en", 1280., 720., 200, true),
        ("800", "ja", 800., 600., 100, false),
        ("800-talk", "ja", 800., 600., 100, true),
        ("640", "ja", 640., 720., 100, true),
        ("640-200", "ja", 640., 720., 200, true),
        ("400", "ja", 400., 400., 100, false),
        ("400-talk", "ja", 400., 400., 100, true),
        ("400-200", "ja", 400., 400., 200, true),
        ("1920", "ja", 1920., 1080., 100, false),
    ] {
        let _lang = astarot_i18n::testing::use_language(lang);
        let run = Run::with_talk_ai(scale, talk_ai);
        let mut stage = run.stage(width, height);
        open(&mut stage);
        shot(&stage, &format!("log-{name}-empty.png"));
        evening(run.core());
        stage.frames(4);
        // The device switch is told in the bottom bar and covers nothing of the page.
        stage.frames(30);
        shot(&stage, &format!("log-{name}.png"));
        let page = stage.ctx.accessibility();
        let title = page.nodes.iter().find(|(_, n)| n.label() == Some(&words::TITLE.to_string()) && n.role() != Role::Button)
            .and_then(|(_, n)| n.bounds()).expect("the title");
        let tools: Vec<_> = [words::ALL, io_flow::FILE_MIC, io_flow::FILE_CHAT, io_flow::FILE_SPEAKER, io_flow::FILE_OCR, ng::NOTIFICATIONS, words::LATEST]
            .iter()
            .chain(talk_ai.then_some(&side_menu_labels::TALK_AI))
            .map(|key| {
                let name = key.to_string();
                page.nodes.iter().find(|(_, n)| n.label() == Some(&name) && n.role() != Role::Label && n.bounds().is_some_and(|b| b.x0 >= title.x0 - 9.))
                    .and_then(|(_, n)| n.bounds()).unwrap_or_else(|| panic!("{name} at {width}x{height}, {scale}%"))
            })
            .collect();
        for tool in &tools {
            assert!(tool.x1 <= f64::from(width) - 12. && tool.y0 >= title.y0 - 24. && tool.y1 <= f64::from(height), "{name}: {tool:?}");
        }
        let lines: Vec<_> = stage.labels(Role::Button).into_iter().filter(|l| l.as_bytes().get(2) == Some(&b':'))
            .map(|l| stage.node(Role::Button, &l).bounds().unwrap()).collect();
        assert!(!lines.is_empty(), "{name}: no row is in view");
        let below = tools.iter().map(|tool| tool.y1).fold(0., f64::max);
        for line in &lines {
            assert!(line.x0 >= title.x0 - 12. && line.x1 <= f64::from(width) - 12., "{name}: {line:?}");
        }
        assert!(lines.last().unwrap().y1 > below, "{name}: the newest row is in view");
        if height >= 600. {
            let failed = row(&stage, "もしもし");
            stage.click(Role::Button, &failed);
            shot(&stage, &format!("log-{name}-details.png"));
            stage.key(Key::End);
            stage.key(Key::Enter);
            // Its details open below the end of the list, which moves up to show them.
            let told = stage.ctx.accessibility().nodes.into_iter()
                .filter(|(_, n)| n.role() != Role::Button && n.value().or(n.label()).is_some_and(|text| text.contains("よかった")))
                .filter_map(|(_, n)| n.bounds()).map(|b| b.y1).fold(0., f64::max);
            assert!(told > below && told <= f64::from(height) - 64., "{name}: the details end at {told}");
        }
    }
}
