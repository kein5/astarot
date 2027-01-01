//! The setup card of the open sidebar: an icon, a bar, a count and an arrow, which unfold what to
//! do next.
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::{Condvar, Mutex};

use super::*;
use astarot_core::config::keys;
use astarot_i18n::keys::model_downloads as download_text;
use astarot_ops::downloads::catalog::{Artifact, Model};
use astarot_ops::downloads::transport::{Body, Transport};
use astarot_ops::downloads::{self, Downloads};
use astarot_ui::setup_progress::ReadinessSource;
use cpui::accesskit::{Node, Rect, Toggled};
use support::Stage;

/// The arrow of the card, the only button that is named after how far the setup is.
fn node(ctx: &Context) -> Option<Node> {
    let name = tr!(astarot_i18n::keys::cpui::first_run::PROGRESS, done = "", total = "").to_string();
    let name = name.trim_end_matches('/');
    ctx.accessibility().nodes.iter().map(|(_, n)| n).find(|n| n.role() == Role::Button && n.label().is_some_and(|label| label.starts_with(name))).cloned()
}

/// Where the arrow stands, and whether the card is open. None without a card in the open sidebar.
pub(super) fn arrow(ctx: &Context) -> Option<(Rect, bool)> {
    node(ctx).map(|n| (n.bounds().unwrap(), n.toggled() == Some(Toggled::True)))
}

pub(super) fn name(ctx: &Context) -> String {
    node(ctx).expect("the setup card").label().unwrap().to_owned()
}

/// Opens the card if there is one and it is folded.
pub(super) fn unfold(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    if let Some((at, false)) = arrow(ctx) {
        press(ctx, target, app, at);
        assert_eq!(arrow(ctx).map(|arrow| arrow.1), Some(true));
    }
}

fn press(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, at: Rect) {
    click_at(ctx, target, app, ((at.x0 + at.x1) / 2.) as f32, ((at.y0 + at.y1) / 2.) as f32);
    step_frames(ctx, target, app, 3);
}

fn button(ctx: &Context, key: astarot_i18n::Key) -> Option<Rect> {
    let name = key.to_string();
    ctx.accessibility().nodes.iter().find_map(|(_, n)| (n.role() == Role::Button && n.label() == Some(&name)).then(|| n.bounds()).flatten())
}

fn meter(ctx: &Context) -> Rect {
    ctx.accessibility().nodes.iter().find_map(|(_, n)| (n.role() == Role::ProgressIndicator).then(|| n.bounds()).flatten()).expect("the bar")
}

/// The middle of what is drawn left of `x` and as high as `row`, on the ground at its left end.
fn icon_center(target: &Offscreen, row: Rect, x: f64) -> f32 {
    let snap = target.snapshot();
    let (top, bottom) = (row.y0.ceil() as usize + 4, row.y1 as usize - 4);
    let differs = |x: usize, y: usize| {
        let (a, b) = (snap.pixels[y * snap.width as usize + x], snap.pixels[y * snap.width as usize + 26]);
        [16, 8, 0].iter().any(|shift| ((a >> shift) & 0xff).abs_diff((b >> shift) & 0xff) > 12)
    };
    let inked: Vec<_> = (26..x as usize).filter(|&x| (top..bottom).any(|y| differs(x, y))).collect();
    let (first, last) = (inked.first().expect("an icon"), inked.last().unwrap());
    (first + last + 1) as f32 / 2.
}

/// The app with `workflows` of the user's, a missing speech model and the first-run dialog closed.
fn stage(run: &TestRealtime, workflows: usize, scale: i64, height: f32) -> (SettingsApp, Context, Offscreen) {
    let core = run.realtime.backend().core();
    core.config().set("UI_SCALING", json!(scale)).unwrap();
    core.config().set("WORKFLOW_SIDEBAR_WIDTH", json!(274)).unwrap();
    for i in 1..=workflows {
        core.save_project(core.default_project().duplicate(format!("配信用の字幕 {i}"))).unwrap();
    }
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., height, 1.);
    step_frames(&mut ctx, &mut target, &mut app, 8);
    if app.first_run_mut().is_open() {
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 4);
    }
    readiness(&mut app, false);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    (app, ctx, target)
}

fn readiness(app: &mut SettingsApp, ready: bool) {
    let mic = if ready { json!({"ready": true}) } else { json!({"ready": false, "reason": "asr_models"}) };
    let others = json!({"ready": true});
    let all = json!({"transcription_send": mic, "transcription_receive": others, "translation": others});
    app.setup_monitor_mut().set_for_test(ReadinessSource::Loaded(all), None);
}

const INSIDE: [astarot_i18n::Key; 3] = [ng::SETUP_ASR_MODELS, ng::sidebar::CHECKLIST, ng::sidebar::CLOSE_SETUP];

#[test]
fn the_card_starts_as_an_icon_a_bar_a_count_and_an_arrow_and_unfolds_what_to_do_next() {
    let _lang = astarot_i18n::testing::use_language("ja");
    for (workflows, scale) in [(1, 100), (0, 100), (1, 150), (1, 200)] {
        let run = TestRealtime::isolated(false, |_| {});
        let (mut app, mut ctx, mut target) = stage(&run, workflows, scale, 720.);
        save_offscreen_png(&target, &format!("setup-folded-{workflows}-{scale}.png"));
        let at = format!("{workflows} workflows, {scale}%");
        let (folded, open) = arrow(&ctx).unwrap();
        assert!(!open && INSIDE.iter().all(|&key| button(&ctx, key).is_none()), "{at}");
        // What the bar is of stands in the hint alone.
        let word = ng::SETUP_SHORT.to_string();
        assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(&word) || n.label() == Some(&word)), "{at}");
        let bar = meter(&ctx);
        let (list, log) = (button(&ctx, ng::sidebar::FOLD_LIST).unwrap(), button(&ctx, astarot_ui::settings_frame::PageId::Hotkeys.label()).unwrap());
        assert!((folded.x0 - list.x0).abs() < 1. && bar.x1 <= folded.x0 && folded.y1 <= log.y0, "{at}: {bar:?} {folded:?} {list:?}");

        // The icon stands over those of the screens, which are as far from their names.
        let icons = [bar, log].map(|row| icon_center(&target, row, bar.x0 - 2.));
        assert!((icons[0] - icons[1]).abs() <= 1., "{at}: {icons:?}");

        // The bar takes the press as the arrow does.
        press(&mut ctx, &mut target, &mut app, bar);
        save_offscreen_png(&target, &format!("setup-open-{workflows}-{scale}.png"));
        let (head, open) = arrow(&ctx).unwrap();
        assert!(open, "{at}");
        let [next, checklist, close] = INSIDE.map(|key| button(&ctx, key).unwrap_or_else(|| panic!("{at}: no {key}")));
        assert!(close.x1 <= head.x0 && (close.y0 - head.y0).abs() < 1. && meter(&ctx).x1 <= close.x0, "{at}: {close:?} {head:?}");
        assert!(head.y1 <= next.y0 && next.y1 <= checklist.y0 && checklist.y1 <= log.y0, "{at}: {head:?} {next:?} {checklist:?} {log:?}");
        // The screens' buttons keep their places.
        assert_eq!(button(&ctx, astarot_ui::settings_frame::PageId::Hotkeys.label()), Some(log), "{at}");

        // The arrow keeps the keyboard and folds the card again.
        assert_eq!(focused_label(&ctx), name(&ctx), "{at}");
        for open in [false, true, false] {
            ctx.input.push_key(Key::Enter);
            step_frames(&mut ctx, &mut target, &mut app, 3);
            assert_eq!(arrow(&ctx).unwrap().1, open, "{at}");
            assert_eq!(focused_label(&ctx), name(&ctx), "{at}");
        }
        assert_eq!(arrow(&ctx).unwrap().0, folded, "{at}");
        run.shutdown();
    }
}

#[test]
fn two_presses_at_one_place_never_put_the_card_away() {
    let _lang = astarot_i18n::testing::use_language("ja");
    // With nothing left to prepare the open card has one line less.
    for ready in [false, true] {
        let run = TestRealtime::isolated(false, |_| {});
        let (mut app, mut ctx, mut target) = stage(&run, 1, 100, 720.);
        readiness(&mut app, ready);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        let (at, _) = arrow(&ctx).unwrap();
        press(&mut ctx, &mut target, &mut app, at);
        assert_eq!(button(&ctx, ng::SETUP_ASR_MODELS).is_none(), ready);
        press(&mut ctx, &mut target, &mut app, at);
        assert!(arrow(&ctx).is_some_and(|arrow| arrow.1), "ready {ready}");
        assert!(!run.realtime.config().read(keys::WORKFLOW_CARD_DISMISSED), "ready {ready}");
        run.shutdown();
    }
}

#[test]
fn whole_rows_stay_above_the_card_at_double_scale() {
    let _lang = astarot_i18n::testing::use_language("ja");
    // At 200% the graph button, separator and gaps take about another 52 px.
    // Keep the original 720 px case and check the next complete row as well.
    for (height, folded, expanded) in [(720., 3, 2), (764., 3, 2), (816., 4, 3)] {
        let run = TestRealtime::isolated(false, |_| {});
        let (mut app, mut ctx, mut target) = stage(&run, 6, 200, height);
        for (open, expected) in [(false, folded), (true, expanded)] {
            if open {
                unfold(&mut ctx, &mut target, &mut app);
            }
            save_offscreen_png(&target, &format!("setup-rows-at-double-scale-{height}-{open}.png"));
            let (head, _) = arrow(&ctx).unwrap();
            let rows: Vec<_> = ctx.accessibility().nodes.iter().filter_map(|(_, n)|
                (n.role() == Role::Button && n.label()?.contains(" / 7  ")).then(|| n.bounds()).flatten()
            ).collect();
            let whole = whole_workflow_rows(&rows, head.y0);
            assert_eq!(whole, expected, "height {height}, open {open}: {rows:?} {head:?}");
        }
        run.shutdown();
    }
}

/// Downloads of a recognition model and a VAD model. Each waits before its first byte, and before
/// it is applied, until the test lets it through.
#[derive(Clone, Default)]
struct Held(Arc<(Mutex<Gates>, Condvar)>);

#[derive(Default)]
struct Gates {
    reached: Vec<&'static str>,
    open: Vec<&'static str>,
}

impl Held {
    fn let_through(&self, gate: &'static str) {
        self.0.0.lock().unwrap().open.push(gate);
        self.0.1.notify_all();
    }

    fn wait_at(&self, gate: &'static str) {
        let (gates, told) = &*self.0;
        let mut gates = gates.lock().unwrap();
        gates.reached.push(gate);
        drop(told.wait_while(gates, |gates| !gates.open.contains(&gate)).unwrap());
    }

    fn has_reached(&self, gate: &'static str) -> bool {
        self.0.0.lock().unwrap().reached.contains(&gate)
    }

    fn downloads(&self, root: &Path) -> Result<Downloads, downloads::Error> {
        let models = ["asr", "vad"].map(|target| Model {
            id: format!("test-{target}"),
            target: target.into(),
            name: format!("Test {target}"),
            provider: "Test".into(),
            repo: format!("test/{target}"),
            revision: "0123456789abcdef0123456789abcdef01234567".into(),
            license: "MIT".into(),
            licenses: vec!["https://example.invalid/LICENSE".into()],
            notice: if target == "vad" { "silero" } else { "test" }.into(),
            artifacts: vec![Artifact {
                filename: format!("{target}.gguf"),
                size: 64,
                sha256: "b5b15e9ef45baba45ea245a6986c481a123459e7d328ec8723b1f555d3584bbe".into(),
                role: "model".into(),
                remote: None,
            }],
        });
        let held = self.clone();
        let transport: Arc<dyn Transport> = Arc::new(move |url: &str| {
            let target = if url.contains("vad.gguf") { "vad" } else { "asr" };
            let bytes = Cursor::new([b"GGUF".as_slice(), &[b'x'; 60]].concat());
            Ok(Box::new(HeldBody { held: held.clone(), target, bytes }) as Box<dyn Body>)
        });
        Downloads::with(root, models.to_vec(), transport, downloads::Options { reserve_bytes: 0, free_space: Arc::new(|_| Ok(1 << 40)) })
    }
}

struct HeldBody {
    held: Held,
    target: &'static str,
    bytes: Cursor<Vec<u8>>,
}

impl Read for HeldBody {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.held.wait_at(self.target);
        self.bytes.read(buf)
    }
}

impl Body for HeldBody {}

/// The setup card of a new installation that runs captions alone, beside the recognition page and
/// over the core's own downloads.
fn first_download(held: &Held) -> (TestRealtime, Stage<SettingsApp>) {
    let (source, apply) = (held.clone(), held.clone());
    let run = TestRealtime::isolated(false, |options| {
        options.services.ops.model_downloads = Arc::new(move |root| source.downloads(root));
        options.services.ops.model_target_idle = Arc::new(move |_| {
            apply.wait_at("apply");
            true
        });
    });
    let core = run.realtime.backend().core();
    let mut captions = core.default_project().duplicate("字幕だけ".into());
    captions.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
    captions.graph.set_node_enabled("tpl.tx", false).unwrap();
    let captions = core.save_project(captions).unwrap();
    assert!(core.select_project(captions, core.delivery_epoch()));
    let app = run.build_app().with_core_link(run.realtime.link().clone());
    let theme = app.theme().to_cpui_theme();
    let mut stage = Stage::new(app, theme, 1280., 900.);
    stage.frames_until("the setup opens", |stage| stage.app.first_run_mut().is_open());
    stage.key(Key::Escape);
    stage.app.open_common_settings();
    stage.app.settings_frame_mut().open_setting(DOWNLOADS);
    stage.frames_until("the core answers the card", |stage| says(stage, CHOOSE));
    (run, stage)
}

/// The step the open card is at, and what the link above the checklist's says and why.
fn card(stage: &mut Stage<SettingsApp>) -> Option<[String; 3]> {
    unfold(&mut stage.ctx, &mut stage.target, &mut stage.app);
    let step = node(&stage.ctx)?.description()?.to_owned();
    let checklist = ng::sidebar::CHECKLIST.to_string();
    let buttons: Vec<_> = stage.ctx.accessibility().nodes.into_iter().map(|(_, n)| n).filter(|n| n.role() == Role::Button).collect();
    let link = &buttons[buttons.iter().position(|n| n.label() == Some(&checklist))?.checked_sub(1)?];
    Some([step, link.label()?.to_owned(), link.description()?.to_owned()])
}

fn says(stage: &mut Stage<SettingsApp>, expected: [&str; 3]) -> bool {
    card(stage).is_some_and(|told| told == expected)
}

/// Agrees to the download of a model of the page and starts it.
fn download(stage: &mut Stage<SettingsApp>, model: &str) {
    let review = tr!(astarot_i18n::keys::model_catalog::REVIEW_NAMED, name = model).to_string();
    stage.frames_until("the page lists the model", |stage| stage.find(Role::Button, &review).is_some_and(|n| !n.is_disabled()));
    stage.click(Role::Button, &review);
    stage.click(Role::CheckBox, &download_text::CONSENT.to_string());
    stage.click(Role::Button, &download_text::START.to_string());
    let cancel = tr!(download_text::CANCEL_NAMED, name = model).to_string();
    stage.frames_until("the download runs", |stage| stage.find(Role::Button, &cancel).is_some());
}

const DOWNLOADS: &str = "transcription.downloads";
const CHOOSE: [&str; 3] = ["モデル取得  未設定", "音声認識エンジンを選ぶ", "音声認識エンジンが未選択です。"];
const WAIT: [&str; 3] = ["モデル取得  確認中…", "認識モデルの取得状況を見る", "音声認識に使うモデルを取得中です…"];

#[test]
fn the_card_waits_for_the_recognition_models_the_user_agreed_to() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let held = Held::default();
    let (run, mut stage) = first_download(&held);
    assert_eq!(card(&mut stage).unwrap(), CHOOSE);

    download(&mut stage, "Test asr");
    assert_eq!(card(&mut stage).unwrap(), WAIT);
    save_offscreen_png(&stage.target, "setup-recognition-download.png");
    stage.app.open_graph_workspace();
    stage.frames(3);
    stage.click(Role::Button, WAIT[1]);
    assert_eq!(stage.app.settings_frame().revealed_setting().map(|entry| entry.id), Some(DOWNLOADS));

    held.let_through("asr");
    stage.frames_until("the recognizer is applied", |stage| {
        assert_eq!(card(stage).unwrap(), WAIT);
        held.has_reached("apply")
    });
    for _ in 0..3 {
        stage.frames(1);
        assert_eq!(card(&mut stage).unwrap(), WAIT);
    }

    // The VAD model of the same consent is still to come.
    held.let_through("apply");
    let vad = tr!(download_text::CANCEL_NAMED, name = "Test vad").to_string();
    stage.frames_until("the VAD model downloads", |stage| {
        assert_eq!(card(stage).unwrap(), WAIT);
        let block = stage.app.setup_monitor_mut().readiness().recognition_block();
        block.is_some_and(|block| block.reason == "asr_models") && stage.find(Role::Button, &vad).is_some()
    });
    stage.frames(2);
    assert_eq!(card(&mut stage).unwrap(), WAIT);

    held.let_through("vad");
    stage.frames_until("speech recognition is prepared", |stage| card(stage).is_some_and(|told| !told[1].contains("認識")));
    assert_eq!(run.realtime.backend().core().feature_readiness()["transcription_send"]["ready"], true);
    run.shutdown();
}

#[test]
fn the_card_keeps_asking_when_a_download_leaves_something_to_choose() {
    let _lang = astarot_i18n::testing::use_language("ja");
    // A VAD model alone does not say which recognizer to use.
    let held = Held::default();
    let (run, mut stage) = first_download(&held);
    download(&mut stage, "Test vad");
    assert_eq!(card(&mut stage).unwrap(), CHOOSE);
    held.let_through("vad");
    run.shutdown();

    // Nor does a recognizer whose download is given up.
    let held = Held::default();
    let (run, mut stage) = first_download(&held);
    download(&mut stage, "Test asr");
    assert_eq!(card(&mut stage).unwrap(), WAIT);
    stage.click(Role::Button, &tr!(download_text::CANCEL_NAMED, name = "Test asr").to_string());
    stage.click(Role::Button, &astarot_i18n::keys::cpui::safeguard::STOP_DOWNLOAD.to_string());
    held.let_through("asr");
    stage.frames_until("the card asks again", |stage| says(stage, CHOOSE));
    run.shutdown();
}

/// What the recognition page says of the engine and of Silero VAD, in its order.
fn page_says(stage: &mut Stage<SettingsApp>) -> Vec<String> {
    stage.frames(1);
    let told = stage.ctx.accessibility().nodes.into_iter().map(|(_, n)| n).filter(|n| n.role() == Role::Status);
    told.filter_map(|n| n.label().map(str::to_owned)).filter(|words| [NO_ENGINE, NO_MODELS, COMING, LISTENING_DEVICE, LISTENING_MODELS, LISTENING_FILE, NO_VAD, VAD_COMING].contains(&words.as_str())).collect()
}

const NO_ENGINE: &str = "音声認識エンジンが未選択です。";
const NO_MODELS: &str = "音声認識のモデルが設定されていません。設定の「音声認識（ASR）」→「お使いのPCで動かす（speech.cpp）」で音声認識モデルとSilero VADを取得して適用してください。";
const COMING: &str = "音声認識に使うモデルを取得中です…";
const LISTENING_DEVICE: &str = "聞き取り: 字幕専用の入力にデバイスがありません。以前の版で分けた入力です。設定の「デバイス」で「ここのマイクを使う」か「ここのスピーカーを使う」を押してください。";
const LISTENING_MODELS: &str = "聞き取り: 音声認識のモデルが設定されていません。設定の「音声認識（ASR）」→「お使いのPCで動かす（speech.cpp）」で音声認識モデルとSilero VADを取得して適用してください。";
const LISTENING_FILE: &str = "聞き取り: 音声認識のモデルファイルを使えません。設定の「音声認識（ASR）」でモデルとSilero VADのファイルを確認してください。";
const NO_VAD: &str = "発話区間検出（Silero VAD）がまだ設定されていません。ローカルの音声認識を使うには、下の「発話区間の検出（VAD）」から取得して適用してください。";
const VAD_COMING: &str = "発話区間検出（Silero VAD）は、このあと自動で設定されます。";

#[test]
fn the_recognition_page_asks_for_nothing_that_is_on_its_way() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let held = Held::default();
    let (run, mut stage) = first_download(&held);
    assert_eq!(page_says(&mut stage), [NO_ENGINE, NO_VAD]);
    let start = |stage: &Stage<SettingsApp>| {
        let button = stage.node(Role::Button, &astarot_i18n::keys::cpui::settings::voice_route::START.to_string());
        (button.is_disabled(), button.description().unwrap_or_default().to_owned())
    };
    assert_eq!(start(&stage), (true, NO_ENGINE.to_owned()));

    download(&mut stage, "Test asr");
    assert_eq!(page_says(&mut stage), [COMING, VAD_COMING]);
    assert_eq!(start(&stage), (true, COMING.to_owned()));
    save_offscreen_png(&stage.target, "recognition-page-download.png");
    held.let_through("asr");
    held.let_through("apply");
    // Given up, Silero VAD has to be asked for again.
    cancel(&mut stage, "Test vad", |stage| assert_eq!(page_says(stage), [COMING, VAD_COMING]));
    held.let_through("vad");
    stage.frames_until("the page asks for Silero VAD", |stage| page_says(stage) == [NO_MODELS, NO_VAD]);
    run.shutdown();
}

/// Cancels the download of a model of the page once its button stands still.
fn cancel(stage: &mut Stage<SettingsApp>, model: &str, mut each_frame: impl FnMut(&mut Stage<SettingsApp>)) {
    let button = tr!(download_text::CANCEL_NAMED, name = model).to_string();
    let mut stood = None;
    stage.frames_until("Cancel stands still", |stage| {
        each_frame(stage);
        let stands = stage.find(Role::Button, &button).and_then(|n| n.bounds());
        stands.is_some() && std::mem::replace(&mut stood, stands) == stands
    });
    stage.click(Role::Button, &button);
    stage.click(Role::Button, &astarot_i18n::keys::cpui::safeguard::STOP_DOWNLOAD.to_string());
}

/// Agrees to a download in the list of a node and starts it. The app reads that list also while
/// another page is shown, but not in a frame, so the test does with what this returns.
fn download_from_node(run: &TestRealtime, stage: &mut Stage<SettingsApp>, id: &str) -> impl Fn(&mut Stage<SettingsApp>) + use<> {
    let (link, config) = (run.realtime.link().clone(), Arc::clone(run.realtime.backend().core().config()));
    let (start, chosen) = (link.clone(), Arc::clone(&config));
    let read = move |stage: &mut Stage<SettingsApp>| { stage.app.downloads_mut().poll_with(&link, Some(&config), Instant::now()); };
    stage.frames_until("the node lists the model", |stage| {
        read(stage);
        !stage.app.downloads_mut().models().is_empty()
    });
    let list = stage.app.downloads_mut();
    assert!(list.prepare_review(id, Some(&chosen)));
    list.tick_for_test(true, &[]);
    assert!(list.start_reviewed(&start, Instant::now()));
    read
}

#[test]
fn the_recognition_page_still_asks_for_a_device_that_no_download_brings() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let held = Held::default();
    let (run, mut stage) = first_download(&held);
    let config = run.realtime.backend().core().config();
    config.update("SELECTED_TRANSCRIPTION_ENGINE", |_| "SpeechCpp".into());
    config.update("REALTIME_ASR_SETTINGS", |saved| {
        let mut saved = saved.clone();
        saved["speaker"]["follow_devices"] = false.into();
        saved["speaker"]["follow_default"] = false.into();
        saved
    });
    let read = download_from_node(&run, &mut stage, "test-asr");
    stage.frames_until("the page tells the inputs apart", |stage| {
        read(stage);
        page_says(stage) == [COMING, LISTENING_DEVICE, VAD_COMING]
    });
    held.let_through("asr");
    held.let_through("apply");
    held.let_through("vad");
    run.shutdown();
}

#[test]
fn the_recognition_page_still_asks_for_an_engine_while_silero_vad_alone_downloads() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let held = Held::default();
    let (run, mut stage) = first_download(&held);
    let read = download_from_node(&run, &mut stage, "test-vad");
    assert_eq!(page_says(&mut stage), [NO_ENGINE, VAD_COMING]);

    held.let_through("vad");
    held.let_through("apply");
    // The engine is chosen with it. The recognizer is left to choose.
    stage.frames_until("the page asks for a recognizer", |stage| {
        read(stage);
        page_says(stage) == [NO_MODELS]
    });
    run.shutdown();
}

#[test]
fn the_recognition_page_still_asks_for_a_model_of_listening_that_no_download_brings_back() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let held = Held::default();
    let (run, mut stage) = first_download(&held);
    let folder = tempfile::tempdir().unwrap();
    let mic = folder.path().join("mic.gguf");
    std::fs::write(&mic, b"GGUF").unwrap();
    let config = run.realtime.backend().core().config();
    config.update("SELECTED_TRANSCRIPTION_ENGINE", |_| "SpeechCpp".into());
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut saved = saved.clone();
        saved["profiles"]["asr"]["model"] = mic.to_str().into();
        saved["profiles"]["asr"]["listening_model"] = folder.path().join("gone.gguf").to_str().into();
        saved
    });
    let read = download_from_node(&run, &mut stage, "test-vad");
    stage.frames_until("the page tells the inputs apart", |stage| {
        read(stage);
        page_says(stage) == [COMING, LISTENING_MODELS, VAD_COMING]
    });
    held.let_through("vad");
    held.let_through("apply");
    stage.frames_until("the file of Listening is left to choose", |stage| {
        read(stage);
        page_says(stage) == [LISTENING_FILE]
    });
    run.shutdown();
}

#[test]
fn the_recognition_page_asks_again_while_the_download_of_a_node_is_being_cancelled() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let held = Held::default();
    let (run, mut stage) = first_download(&held);
    let read = download_from_node(&run, &mut stage, "test-asr");
    // The page reads the downloads of other lists when it opens.
    stage.app.settings_frame_mut().open_page(PageId::Device);
    stage.frames(1);
    stage.app.settings_frame_mut().open_setting(DOWNLOADS);
    cancel(&mut stage, "Test asr", |stage| {
        read(stage);
        assert_eq!(page_says(stage), [COMING, VAD_COMING]);
    });
    // The download is held, so it has yet to end.
    stage.frames_until("the page asks for the models", |stage| {
        read(stage);
        page_says(stage) == [NO_ENGINE, NO_VAD]
    });
    held.let_through("asr");
    run.shutdown();
}
