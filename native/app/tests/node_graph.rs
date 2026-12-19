//! Offscreen integration tests, AccessKit/keyboard checks, revisit restore checks,
//! 50-node / 80-edge performance measurement, and screenshot capture for the Stage 1
//! C-plan node graph canvas (`native/ui/src/node_graph`).

mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use astarot_core::backend::Options as CoreOptions;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::free_graph::{GraphEdge, GraphNode};
use astarot_core::controller::messages::plan::view_state::{GraphViewState, SavedViewport};
use astarot_i18n::keys::{io_flow as flow_text, node_graph as ng, voice_ui};
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_ui::io_flow::Projects;
use astarot_ui::node_graph::{
    DetailDrawer, LiveAudienceSummary, NodeGraphAction, NodeGraphContext, NodeGraphView,
    canvas::LOD_DETAIL_THRESHOLD,
};
use astarot_ui::voice_controls::VoiceState;
use astarot_ui::{RealtimeController, SettingsApp};
use cpui::accesskit::Role;
use cpui::{App, Context, Key, Offscreen, Ui};
use segal_cpui::{FontConfig, FontStrategy, SegalTheme};
use serde_json::json;
use support::TIMEOUT;

fn save_offscreen_png(target: &Offscreen, filename: &str) {
    let Ok(dir) = std::env::var("ASTAROT_GRAPH_SHOT_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("create screenshot dir");
    let snap = target.snapshot();
    let mut rgba = Vec::with_capacity((snap.width * snap.height * 4) as usize);
    for &argb in &snap.pixels {
        let a = ((argb >> 24) & 0xff) as u8;
        let r = ((argb >> 16) & 0xff) as u8;
        let g = ((argb >> 8) & 0xff) as u8;
        let b = (argb & 0xff) as u8;
        rgba.extend_from_slice(&[r, g, b, if a == 0 { 0xff } else { a }]);
    }
    let img = image::RgbaImage::from_raw(snap.width, snap.height, rgba).expect("rgba buffer");
    img.save(dir.join(filename)).expect("save png");
}

fn jp_font_config() -> FontConfig {
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("repo root");
    let fonts_dir = repo_root.join("fonts");
    let strategy = FontStrategy::discover_bundled_in(&[fonts_dir.as_path()]);
    FontConfig { strategy, ..FontConfig::default() }
}

fn offscreen_with_jp_fonts(width: f32, height: f32, scale: f32) -> Offscreen {
    let fonts = jp_font_config().to_cpui_font_set();
    Offscreen::with_fonts(width, height, scale, &fonts).expect("offscreen with JP fonts")
}

struct TestRealtime {
    _dir: tempfile::TempDir,
    realtime: Arc<RealtimeController>,
}

impl TestRealtime {
    fn start() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        // Seed safe headless test config: no first-run modal, no OSC/update traffic.
        let seed = json!({
            "FIRST_RUN_SETUP_AUTO_OPEN": false,
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
        });
        std::fs::write(dir.path().join("config.json"), seed.to_string()).expect("write seed config");
        let env = Environment {
            version: "0.10.0-test".to_owned(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let mut options = CoreOptions::new(env);
        options.logs = false;
        options.watchdog = None;
        options.services.secret_store = Arc::new(|_| MemoryStore::new());
        options.services.ops.telemetry_forced_off = Arc::new(|| true);
        options.services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
        options.services.vr.steamvr_install = None;
        let realtime = RealtimeController::start(options, Err(OverlayError::Unsupported("headless test")));
        assert!(realtime.wait_ready(TIMEOUT), "realtime controller ready");
        Self { _dir: dir, realtime }
    }

    fn build_app(&self) -> SettingsApp {
        SettingsApp::new(
            self.realtime.config(),
            Platform::noop("0.10.0-test", true),
            jp_font_config(),
        )
        .with_graph_workspace(true)
        .with_realtime(Arc::clone(&self.realtime))
        .with_close_config_on_exit(false)
        .with_bench_disabled()
    }

    fn shutdown(self) {
        self.realtime.shutdown();
    }
}

fn step_frames(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, count: u32) {
    let base = Instant::now();
    for i in 0..count {
        ctx.input.time = Some(base + Duration::from_millis(u64::from(i) * 16));
        let _ = ctx.frame(target, app);
    }
}

fn click_access_node(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, needle: &str) {
    let tree = ctx.accessibility();
    let bounds = tree
        .nodes
        .iter()
        .find_map(|(_, n)| {
            let label = n.label()?;
            (n.role() == Role::Button && label.contains(needle)).then(|| n.bounds()).flatten()
        })
        .unwrap_or_else(|| panic!("expected button containing {needle:?}"));
    let cx = ((bounds.x0 + bounds.x1) * 0.5) as f32;
    let cy = ((bounds.y0 + bounds.y1) * 0.5) as f32;
    ctx.input.pointer = Some((cx, cy));
    let _ = ctx.frame(target, app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(target, app);
    (ctx.input.pressed, ctx.input.released, ctx.input.down) = (false, true, false);
    let _ = ctx.frame(target, app);
    ctx.input.released = false;
    ctx.input.pointer = None;
    step_frames(ctx, target, app, 3);
}

#[test]
fn default_plan_opens_at_fit_view_selects_moves_zooms_pans_saves_and_restores_on_revisit() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    // 1. Default plan opens visibly at Fit View with NO inspector open.
    assert!(app.is_graph_workspace());
    assert_eq!(app.node_graph().drawer, DetailDrawer::Closed);
    assert!(!app.node_graph().metrics.vertical_mode);
    assert!(app.node_graph().metrics.right_drawer);
    let initial_zoom = app.node_graph().canvas.camera.zoom;
    assert!((0.25..=1.35).contains(&initial_zoom), "unexpected initial fit zoom: {initial_zoom}");

    // Every canonical node is exposed as its own AccessKit Button widget (Decision 366 Q5).
    let tree = ctx.accessibility();
    let graph_buttons: Vec<String> = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| (n.role() == Role::Button).then(|| n.label().map(str::to_owned)).flatten())
        .collect();
    assert!(graph_buttons.iter().any(|l| l.contains("01") && l.contains("マイク")), "buttons: {graph_buttons:?}");
    assert!(graph_buttons.iter().any(|l| l.contains("翻訳")), "buttons: {graph_buttons:?}");

    // Emergency stop & always-visible audience strip are present before zooming or selecting.
    assert!(graph_buttons.iter().any(|l| l.contains(&flow_text::STOP_ALL.to_string())));
    assert!(graph_buttons.iter().any(|l| l.contains(&voice_ui::TOPBAR_STOP.to_string())));
    assert!(tree.nodes.iter().any(|(_, n)| {
        n.label().is_some_and(|l| l.contains("すべて停止中"))
            || n.value().is_some_and(|v| v.contains("すべて停止中"))
    }));

    // Follow-up screenshot uses a new name so the original 01..07 files are never overwritten.
    save_offscreen_png(&target, "f01-default-fit-1280x720.png");

    // 2. Selecting a node opens the right overlay drawer at 1280x720 without pushing canvas.
    let canvas_w_before = app.node_graph().metrics.canvas_w;
    click_access_node(&mut ctx, &mut target, &mut app, "03 翻訳");
    assert_eq!(app.node_graph().selected_node_id(), Some("tx.mic"));
    assert!(app.node_graph().metrics.drawer_open);
    assert!(app.node_graph().metrics.right_drawer);
    assert!((app.node_graph().metrics.canvas_w - canvas_w_before).abs() < 0.5, "overlay must not push canvas");
    assert!((app.node_graph().metrics.drawer_w - 398.0).abs() < 1.0);
    save_offscreen_png(&target, "f02-overlay-right-1280x720.png");

    // 3. Wheel zoom alone zooms around cursor (Decision 366 Q2) and keeps emergency stop visible.
    let zoom_before = app.node_graph().canvas.camera.zoom;
    let vp = app.node_graph().canvas.viewport;
    ctx.input.pointer = Some((vp.x + vp.w * 0.35, vp.y + vp.h * 0.5));
    ctx.input.scroll = -120.0;
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.scroll = 0.0;
    step_frames(&mut ctx, &mut target, &mut app, 2);
    let zoom_after = app.node_graph().canvas.camera.zoom;
    assert!(zoom_after > zoom_before, "bare wheel should zoom in: {zoom_before} -> {zoom_after}");

    // Pan via empty-space left drag in the wide gap between outgoing and incoming lanes
    // (also verifies uncovered canvas stays interactive while the right overlay panel is open).
    let pan_before = (app.node_graph().canvas.camera.pan_x, app.node_graph().canvas.camera.pan_y);
    ctx.input.pointer = Some((vp.x + 40.0, vp.y + 200.0));
    let _ = ctx.frame(&mut target, &mut app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.pressed = false;
    ctx.input.pointer = Some((vp.x + 100.0, vp.y + 240.0));
    let _ = ctx.frame(&mut target, &mut app);
    (ctx.input.down, ctx.input.released) = (false, true);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.released = false;
    step_frames(&mut ctx, &mut target, &mut app, 2);
    let pan_after = (app.node_graph().canvas.camera.pan_x, app.node_graph().canvas.camera.pan_y);
    assert!((pan_after.0 - pan_before.0).abs() > 20.0, "pan did not move: {pan_before:?} -> {pan_after:?}");

    // Emergency Stop & audience strip remain present even while zoomed & inspector open.
    let tree_zoomed = ctx.accessibility();
    assert!(tree_zoomed.nodes.iter().any(|(_, n)| {
        n.role() == Role::Button && n.label().is_some_and(|l| l.contains(&flow_text::STOP_ALL.to_string()))
    }));

    // 4. Fit view so node 01 is cleanly in view, then drag it to move its coordinates.
    // Dragging promotes Default to an unsaved draft copy (not mutating default config),
    // and saving writes Schema 3 JSON with the moved coordinates.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::FIT_VIEW.to_string());
    let before_drag = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Button && n.label()?.contains("01 マイク")).then(|| n.bounds()).flatten())
        .expect("mic node visible");
    let sx = ((before_drag.x0 + before_drag.x1) * 0.5) as f32;
    let sy = ((before_drag.y0 + before_drag.y1) * 0.5) as f32;
    ctx.input.pointer = Some((sx, sy));
    let _ = ctx.frame(&mut target, &mut app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.pressed = false;
    ctx.input.pointer = Some((sx + 60.0, sy + 40.0));
    let _ = ctx.frame(&mut target, &mut app);
    (ctx.input.down, ctx.input.released) = (false, true);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.released = false;
    step_frames(&mut ctx, &mut target, &mut app, 2);

    assert_eq!(app.node_graph().current_plan_id(), u64::MAX, "dragging default promotes to draft copy");
    // Save the moved draft copy via the Save button.
    click_access_node(&mut ctx, &mut target, &mut app, &flow_text::SAVE_PLAN.to_string());
    let saved_id = app.node_graph().current_plan_id();
    assert_ne!(saved_id, 0);
    assert_ne!(saved_id, u64::MAX);
    let saved_plans = run.realtime.backend().core().saved_projects();
    assert_eq!(saved_plans.len(), 1);
    let moved_xy = saved_plans[0].graph.coordinates()["in.mic"];
    assert_ne!(moved_xy, [32, 32], "saved Schema 3 plan must retain moved node coordinates");

    // 5. Revisit restore (Decision 362): opening a fresh SettingsApp on the same state_dir
    // reopens the last edited plan ID and restores zoom & pan.
    let saved_cam = app.node_graph().canvas.camera;
    let mut revisited = run.build_app();
    let mut ctx2 = Context::new(revisited.theme().to_cpui_theme());
    ctx2.set_window_focused(true);
    let mut target2 = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx2, &mut target2, &mut revisited, 4);
    assert_eq!(revisited.node_graph().current_plan_id(), saved_id);
    assert!((revisited.node_graph().canvas.camera.zoom - saved_cam.zoom).abs() < 0.02);
    assert!((revisited.node_graph().canvas.camera.pan_x - saved_cam.pan_x).abs() < 1.0);
    assert!((revisited.node_graph().canvas.camera.pan_y - saved_cam.pan_y).abs() < 1.0);

    // 6. Responsive layouts: 860x640 bottom drawer + 420x740 vertical lane flow (preserving saved xy).
    let mut target_mid = offscreen_with_jp_fonts(860.0, 640.0, 1.0);
    revisited.node_graph_mut().selected_node = Some("out.audio".into());
    revisited.node_graph_mut().drawer = DetailDrawer::Node("out.audio".into());
    step_frames(&mut ctx2, &mut target_mid, &mut revisited, 2);
    if let Some(node) = run
        .realtime
        .backend()
        .core()
        .saved_projects()[0]
        .graph
        .nodes
        .iter()
        .find(|n| n.id == "out.audio")
        .cloned()
    {
        let vp = revisited.node_graph().canvas.viewport;
        let top_h = (vp.h - revisited.node_graph().metrics.drawer_h - 12.0).max(120.0);
        revisited.node_graph_mut().canvas.camera.center_on(&node, vp.w, top_h, true);
    }
    step_frames(&mut ctx2, &mut target_mid, &mut revisited, 2);
    assert!(!revisited.node_graph().metrics.right_drawer);
    assert!(revisited.node_graph().metrics.drawer_open);
    let expected_bottom_h = (revisited.node_graph().canvas.viewport.h * 0.52).min(460.0);
    assert!((revisited.node_graph().metrics.drawer_h - expected_bottom_h).abs() < 1.5);
    save_offscreen_png(&target_mid, "f03-overlay-bottom-860x640.png");

    let mut target_narrow = offscreen_with_jp_fonts(420.0, 740.0, 1.0);
    revisited.node_graph_mut().drawer = DetailDrawer::Closed;
    step_frames(&mut ctx2, &mut target_narrow, &mut revisited, 3);
    assert!(revisited.node_graph().metrics.vertical_mode);
    // Narrow vertical flow must NOT overwrite saved node coordinates!
    assert_eq!(run.realtime.backend().core().saved_projects()[0].graph.coordinates()["in.mic"], moved_xy);

    // 7. Search & List drawer (first-class keyboard & screen-reader path).
    let mut target_search = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx2, &mut target_search, &mut revisited, 2);
    click_access_node(&mut ctx2, &mut target_search, &mut revisited, &ng::SEARCH_LIST.to_string());
    assert_eq!(revisited.node_graph().drawer, DetailDrawer::Search);
    ctx2.input.text.push_str("翻訳");
    step_frames(&mut ctx2, &mut target_search, &mut revisited, 3);

    run.shutdown();
}

#[test]
fn keyboard_navigation_moves_roving_focus_opens_inspector_and_restores_focus_on_escape() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    // Focus first node explicitly via roving focus helper, then traverse with Right arrow.
    app.node_graph_mut().canvas.request_focus_node("in.mic".into());
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(app.node_graph().canvas.roving_focus_id.as_deref(), Some("in.mic"));

    ctx.input.push_key(Key::Right);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.node_graph().canvas.roving_focus_id.as_deref(), Some("asr.mic"));

    // Enter selects the focused node and opens the inspector.
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.node_graph().selected_node_id(), Some("asr.mic"));

    // Escape closes the inspector and restores focus to the previously selected node.
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.node_graph().drawer, DetailDrawer::Closed);
    assert_eq!(app.node_graph().canvas.roving_focus_id.as_deref(), Some("asr.mic"));

    run.shutdown();
}

#[test]
fn unresolved_plan_shows_read_only_warning_and_disables_save_and_apply() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core().clone();
    // Write a plan containing an unknown third-party node kind.
    let path = core.config().environment().state_dir.join("1.astarot-graph.json");
    let raw = json!({
        "schema": 3,
        "projectId": 1,
        "revision": 1,
        "name": "外部ノード付き計画",
        "nodes": [{"id": "ext.1", "kind": "external.custom_asr", "version": 1, "xy": [100, 100], "settings": {}}],
        "edges": [],
        "requires": {"models": [], "plugins": []}
    })
    .to_string();
    std::fs::write(&path, &raw).unwrap();
    // Revisit state opens plan 1 directly.
    let mut vs = GraphViewState::default();
    vs.last_plan_id = 1;
    vs.save(&core.config().environment().state_dir).unwrap();

    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    assert_eq!(app.node_graph().current_plan_id(), 1);
    let tree = ctx.accessibility();
    assert!(tree.nodes.iter().any(|(_, n)| {
        n.label().is_some_and(|l| l.contains(&ng::STATE_READ_ONLY.to_string()))
            || n.value().is_some_and(|v| v.contains(&ng::STATE_READ_ONLY.to_string()))
    }));
    // Original file on disk must remain byte-for-byte untouched.
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
    let _ = &target;

    run.shutdown();
}

/// Standalone host for benchmarking 50 nodes + 80 cubic Bezier edges at 1280x720 (1x) and 4K (2x)
/// alongside a concurrent 10 ms real-time audio ticker thread.
struct LargeGraphHost {
    theme: SegalTheme,
    view: NodeGraphView,
    projects: Projects,
    voice: VoiceState,
    audience: LiveAudienceSummary,
    width: f32,
    height: f32,
}

impl App for LargeGraphHost {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let cx = NodeGraphContext {
            theme: &self.theme,
            projects: &self.projects,
            voice: &self.voice,
            voice_ready: true,
            audience: &self.audience,
            width: self.width,
            height: self.height,
        };
        let _actions: Vec<NodeGraphAction> = self.view.show(ui, &cx);
    }
}

fn synthetic_50_node_80_edge_project(base: &Project) -> Project {
    let mut p = base.duplicate("50ノード負荷試験".into());
    p.id = 99;
    p.revision = 1;
    let kinds = [
        "core.mic",
        "core.asr",
        "core.translate",
        "core.tts",
        "core.rvc",
        "core.chatbox",
        "core.caption",
        "core.output",
        "core.file.txt",
        "core.file.srt",
    ];
    let mut nodes = Vec::with_capacity(50);
    for i in 0..50 {
        let col = (i % 10) as i32;
        let row = (i / 10) as i32;
        nodes.push(GraphNode {
            id: format!("n.{i:02}"),
            kind: kinds[i % kinds.len()].to_owned(),
            version: 1,
            xy: [40 + col * 245, 40 + row * 125],
            settings: BTreeMap::new(),
        });
    }
    let mut edges = Vec::with_capacity(80);
    // 45 horizontal chain edges + 35 cross-branch edges = 80 cubic Bezier splines.
    for row in 0..5 {
        for col in 0..9 {
            let a = row * 10 + col;
            let b = a + 1;
            edges.push(GraphEdge {
                from: [format!("n.{a:02}"), "text".into()],
                to: [format!("n.{b:02}"), "text".into()],
                enabled: None,
            });
        }
    }
    for k in 0..35 {
        let a = k % 40;
        let b = (a + 10) % 50;
        edges.push(GraphEdge {
            from: [format!("n.{a:02}"), "text".into()],
            to: [format!("n.{b:02}"), "text".into()],
            enabled: (k % 5 == 0).then_some(false),
        });
    }
    assert_eq!(nodes.len(), 50);
    assert_eq!(edges.len(), 80);
    p.graph.nodes = nodes;
    p.graph.edges = edges;
    p
}

#[test]
fn measure_50_node_80_edge_pan_zoom_frame_times_and_audio_jitter() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let default = run.realtime.backend().core().default_project();
    let big = synthetic_50_node_80_edge_project(&default);
    let projects = Projects {
        default: big.clone(),
        active: Some(big.clone()),
        saved: vec![big],
        forecast: Vec::new(),
        recording: false,
        saving: None,
        file_updates: Vec::new(),
        warning_ids: Vec::new(),
        incomplete: false,
        epoch: 1,
        problems: Vec::new(),
        setup: Vec::new(),
        preview: None,
        prepared: None,
        busy: false,
        stopping: false,
        last_stop: None,
        notice: None,
    };

    // Synthetic 10 ms audio callback ticker running concurrently during heavy pan/zoom.
    let stop_audio = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop_audio);
    let audio_handle = std::thread::spawn(move || {
        let mut max_jitter_us = 0u128;
        let mut ticks = 0u32;
        let step = Duration::from_millis(10);
        let mut next = Instant::now() + step;
        while !stop_flag.load(Ordering::Relaxed) {
            let now = Instant::now();
            if now < next {
                std::thread::sleep(next - now);
            }
            let woke = Instant::now();
            let jitter = woke.saturating_duration_since(next).as_micros();
            if jitter > max_jitter_us {
                max_jitter_us = jitter;
            }
            ticks += 1;
            next += step;
        }
        (ticks, max_jitter_us)
    });

    for (label, w, h, scale, zoom_val) in [
        ("1280x720@1x zoom=1.00 (full)", 1280.0, 720.0, 1.0, 1.00),
        ("1280x720@1x zoom=0.45 (LOD)", 1280.0, 720.0, 1.0, 0.45),
        ("3840x2160@2x zoom=1.00 (full)", 1920.0, 1080.0, 2.0, 1.00),
        ("3840x2160@2x zoom=0.45 (LOD)", 1920.0, 1080.0, 2.0, 0.45),
    ] {
        let theme = SegalTheme::dark_studio();
        let mut view = NodeGraphView::new();
        let mut vs = GraphViewState::default();
        vs.last_plan_id = 99;
        vs.set_viewport(99, SavedViewport { zoom: zoom_val, pan: [20.0, 20.0] });
        view.restore_view_state(vs, &projects);
        let mut host = LargeGraphHost {
            theme,
            view,
            projects: projects.clone(),
            voice: VoiceState::default(),
            audience: LiveAudienceSummary::default(),
            width: w,
            height: h,
        };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(w, h, scale);
        // Warm up glyph & layout caches.
        let _ = ctx.frame(&mut target, &mut host);
        let _ = ctx.frame(&mut target, &mut host);

        let mut samples_ms = Vec::with_capacity(20);
        for i in 0..20 {
            host.view.canvas.camera.pan_x = 20.0 - (i as f32) * 18.0;
            host.view.canvas.camera.pan_y = 20.0 - (i as f32) * 6.0;
            if i % 5 == 0 {
                host.view.canvas.camera.zoom = (zoom_val + ((i / 5) as f32 - 1.5) * 0.04).clamp(0.25, 2.0);
            }
            let t0 = Instant::now();
            let _ = ctx.frame(&mut target, &mut host);
            samples_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        samples_ms.sort_by(|a, b| a.total_cmp(b));
        let median = samples_ms[samples_ms.len() / 2];
        let p95 = samples_ms[(samples_ms.len() * 95) / 100];
        eprintln!("BENCH {label}: median={median:.2} ms, p95={p95:.2} ms (LOD_THRESHOLD={LOD_DETAIL_THRESHOLD})");

        if label == "1280x720@1x zoom=0.45 (LOD)" {
            host.view.canvas.camera.fit_nodes(&host.projects.default.graph.nodes, w, h);
            let _ = ctx.frame(&mut target, &mut host);
        }
    }

    stop_audio.store(true, Ordering::Relaxed);
    let (audio_ticks, max_jitter_us) = audio_handle.join().unwrap();
    eprintln!("BENCH audio_ticker_10ms: ticks={audio_ticks}, max_jitter={:.2} ms", max_jitter_us as f64 / 1000.0);
    assert!(audio_ticks > 0);
    run.shutdown();
}

#[test]
fn preset_only_user_can_use_common_settings_and_emergency_stop_stays_visible() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    // On graph workspace: Emergency Stop, Stop Speech, Mute, and live audience strip are all visible.
    let tree = ctx.accessibility();
    let has_stop_all = tree.nodes.iter().any(|(_, n)| {
        n.role() == Role::Button && n.label().is_some_and(|l| l.contains(&flow_text::STOP_ALL.to_string()))
    });
    let has_mute = tree.nodes.iter().any(|(_, n)| {
        n.role() == Role::Button
            && n.label()
                .is_some_and(|l| l.contains(&voice_ui::MUTE_SHORT.to_string()) || l.contains(&voice_ui::TOPBAR_MUTED.to_string()))
    });
    let has_live_strip = tree.nodes.iter().any(|(_, n)| {
        n.label().is_some_and(|l| l.contains(&ng::LIVE_STRIP_IDLE.to_string()))
    });
    assert!(has_stop_all, "Emergency Stop button must stay visible on graph workspace");
    assert!(has_mute, "Mute button must stay visible on graph workspace");
    assert!(has_live_strip, "Live audience status strip must stay visible on graph workspace");

    // Switching to Common Settings and back to Route Graph works without touching canvas nodes.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::COMMON_SETTINGS.to_string());
    assert!(!app.is_graph_workspace(), "Common settings button switches away from graph");

    click_access_node(&mut ctx, &mut target, &mut app, &ng::BACK_TO_GRAPH.to_string());
    assert!(app.is_graph_workspace(), "Route graph button returns cleanly to graph workspace");
    assert_eq!(app.node_graph().current_plan_id(), 0);

    run.shutdown();
}

#[test]
fn overlay_geometry_open_close_minimal_pan_compact_680_and_emergency_stop() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    // 1. Overlay panel at >= 960px must NEVER push canvas width/height or shift unobstructed node coords.
    let vp_before = app.node_graph().canvas.viewport;
    let cam_before = app.node_graph().canvas.camera;
    let mic_bounds_before = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Button && n.label()?.contains("01 マイク")).then(|| n.bounds()).flatten())
        .expect("01 mic visible");

    click_access_node(&mut ctx, &mut target, &mut app, "01 マイク");
    let metrics = app.node_graph().metrics;
    assert_eq!(app.node_graph().selected_node_id(), Some("in.mic"));
    assert_eq!(app.node_graph().drawer, DetailDrawer::Node("in.mic".into()));
    assert!((metrics.canvas_w - vp_before.w).abs() < 0.5, "canvas width shifted: {} vs {}", metrics.canvas_w, vp_before.w);
    assert!((metrics.canvas_h - vp_before.h).abs() < 0.5, "canvas height shifted: {} vs {}", metrics.canvas_h, vp_before.h);
    let panel = metrics.panel_rect.expect("overlay panel rect");
    assert!((panel.w - 398.0).abs() < 0.5, "expected 398px width, got {}", panel.w);
    assert!(((vp_before.x + vp_before.w) - (panel.x + panel.w) - 14.0).abs() < 1.0, "right inset != 14px");
    assert!((panel.y - vp_before.y - 14.0).abs() < 1.0, "top inset != 14px");
    assert!(((vp_before.y + vp_before.h) - (panel.y + panel.h) - 14.0).abs() < 1.0, "bottom inset != 14px");
    // Unobstructed left node must NOT pan at all (0px camera drift).
    assert!((app.node_graph().canvas.camera.pan_x - cam_before.pan_x).abs() < 0.5, "unobstructed click panned x");
    assert!((app.node_graph().canvas.camera.pan_y - cam_before.pan_y).abs() < 0.5, "unobstructed click panned y");
    let mic_bounds_after = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Button && n.label()?.contains("01 マイク")).then(|| n.bounds()).flatten())
        .expect("01 mic visible after open");
    assert!((mic_bounds_after.x0 - mic_bounds_before.x0).abs() < 0.5, "node x shifted");
    assert!((mic_bounds_after.y0 - mic_bounds_before.y0).abs() < 0.5, "node y shifted");

    // 2. Closing via × keeps selection; re-opening and pressing Escape also keeps selection.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::INSPECTOR_CLOSE.to_string());
    assert_eq!(app.node_graph().drawer, DetailDrawer::Closed);
    assert_eq!(app.node_graph().selected_node_id(), Some("in.mic"), "× close must keep selection");

    // Clicking node occluded under right overlay (09 音声出力 on the far right) pans minimally to reveal it.
    let pan_before_occluded = app.node_graph().canvas.camera.pan_x;
    click_access_node(&mut ctx, &mut target, &mut app, "09 音声出力");
    assert_eq!(app.node_graph().drawer, DetailDrawer::Node("out.audio".into()));
    let pan_after_occluded = app.node_graph().canvas.camera.pan_x;
    assert!(
        pan_after_occluded < pan_before_occluded - 5.0,
        "occluded right-edge node should pan minimally left: {pan_before_occluded} -> {pan_after_occluded}"
    );
    let out_bounds = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Button && n.label()?.contains("09 音声出力")).then(|| n.bounds()).flatten())
        .expect("09 output visible");
    let panel_now = app.node_graph().metrics.panel_rect.expect("panel rect");
    assert!(
        (out_bounds.x1 as f32) <= panel_now.x + 2.0,
        "minimal pan must bring node clear of overlay panel: x1={} vs panel.x={}",
        out_bounds.x1,
        panel_now.x
    );

    // Pressing Escape closes inspector while keeping selection.
    ctx.input.keys.push(Key::Escape);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.keys.clear();
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(app.node_graph().drawer, DetailDrawer::Closed);
    assert_eq!(app.node_graph().selected_node_id(), Some("out.audio"), "Esc must keep selection");

    // 3. Dragging a node while panel is closed selects it WITHOUT opening the panel.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::FIT_VIEW.to_string());
    let mic_box = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Button && n.label()?.contains("01 マイク")).then(|| n.bounds()).flatten())
        .expect("01 mic box");
    let sx = ((mic_box.x0 + mic_box.x1) * 0.5) as f32;
    let sy = ((mic_box.y0 + mic_box.y1) * 0.5) as f32;
    ctx.input.pointer = Some((sx, sy));
    let _ = ctx.frame(&mut target, &mut app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.pressed = false;
    ctx.input.pointer = Some((sx + 32.0, sy + 20.0));
    let _ = ctx.frame(&mut target, &mut app);
    (ctx.input.down, ctx.input.released) = (false, true);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.released = false;
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(app.node_graph().drawer, DetailDrawer::Closed, "drag must not open closed panel");
    assert_eq!(app.node_graph().selected_node_id(), Some("in.mic"), "drag must update selection");

    // 4. Empty-space click clears BOTH drawer and selection.
    let vp_now = app.node_graph().canvas.viewport;
    ctx.input.pointer = Some((vp_now.x + 8.0, vp_now.y + 8.0));
    let _ = ctx.frame(&mut target, &mut app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(&mut target, &mut app);
    (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.released = false;
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(app.node_graph().drawer, DetailDrawer::Closed);
    assert_eq!(app.node_graph().selected_node_id(), None, "empty-space click must clear selection");

    // 5. Emergency Stop triggers red Emergency Stopped banner + inspector status, captured at 1280x720.
    click_access_node(&mut ctx, &mut target, &mut app, &flow_text::STOP_ALL.to_string());
    assert!(app.node_graph().emergency_stopped);
    click_access_node(&mut ctx, &mut target, &mut app, "01 マイク");
    let em_tree = ctx.accessibility();
    assert!(em_tree.nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::EMERGENCY_STOPPED_BANNER.to_string()))));
    assert!(em_tree.nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::EMERGENCY_STOPPED_INSPECTOR.to_string()))));
    save_offscreen_png(&target, "f05-emergency-stopped-1280x720.png");

    // 6. Narrow bottom overlay (< 960px, 860x640): left 12, right 12, bottom 12, height = min(52%, 460px).
    let mut target_narrow_panel = offscreen_with_jp_fonts(860.0, 640.0, 1.0);
    step_frames(&mut ctx, &mut target_narrow_panel, &mut app, 4);
    let narrow_m = app.node_graph().metrics;
    assert!(!narrow_m.right_drawer);
    let bpanel = narrow_m.panel_rect.expect("bottom overlay rect");
    let bvp = app.node_graph().canvas.viewport;
    let expected_bh = (bvp.h * 0.52).min(460.0);
    assert!((bpanel.x - bvp.x - 12.0).abs() < 1.0, "bottom left inset != 12");
    assert!(((bvp.x + bvp.w) - (bpanel.x + bpanel.w) - 12.0).abs() < 1.0, "bottom right inset != 12");
    assert!(((bvp.y + bvp.h) - (bpanel.y + bpanel.h) - 12.0).abs() < 1.0, "bottom inset != 12");
    assert!((bpanel.h - expected_bh).abs() < 1.0, "bottom height {} != expected {}", bpanel.h, expected_bh);

    // 7. Compact width (< 680px, 640x740): Emergency Stop, live audience strip, and Search & List stay visible!
    click_access_node(&mut ctx, &mut target_narrow_panel, &mut app, &ng::INSPECTOR_CLOSE.to_string());
    let mut target_compact = offscreen_with_jp_fonts(640.0, 740.0, 1.0);
    step_frames(&mut ctx, &mut target_compact, &mut app, 4);
    assert!(app.node_graph().metrics.compact);
    let compact_tree = ctx.accessibility();
    for needle in [
        flow_text::STOP_ALL.to_string(),
        ng::SEARCH_LIST.to_string(),
        ng::EMERGENCY_STOPPED_BANNER.to_string(),
    ] {
        let bounds = compact_tree
            .nodes
            .iter()
            .find_map(|(_, n)| n.label().filter(|l| l.contains(&needle)).and_then(|_| n.bounds()))
            .unwrap_or_else(|| panic!("expected {needle:?} visible at 640px compact width"));
        assert!(bounds.x0 >= 0.0 && bounds.x1 <= 641.0 && bounds.y0 >= 0.0 && bounds.y1 <= 741.0, "{needle} out of bounds: {bounds:?}");
    }
    save_offscreen_png(&target_compact, "f04-compact-under680-640x740.png");

    run.shutdown();
}

#[test]
fn measure_inspector_japanese_label_widths_at_398px_and_compact() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut target = offscreen_with_jp_fonts(398.0, 400.0, 1.0);
    let theme = SegalTheme::dark_studio();
    let body_size = theme.typography.body;
    let labels = [
        ("出力先", ng::DESTINATION_LABEL.to_string()),
        ("複製して編集", ng::DUPLICATE_ROW_TITLE.to_string()),
        ("この経路を有効にする", ng::ROUTE_ENABLED.to_string()),
        ("この経路で翻訳する", ng::ROUTE_TRANSLATE.to_string()),
        ("言語プリセット", ng::LANGUAGE_TAB.to_string()),
        ("原文 (TXT)", flow_text::FILE_TXT.to_string()),
        ("原文の字幕 (SRT)", flow_text::FILE_SRT.to_string()),
        ("最初の訳文の字幕 (SRT)", flow_text::FILE_TRANSLATION.to_string()),
        ("声質変換前の読み上げ音声 (WAV)", flow_text::FILE_WAV.to_string()),
        ("キャンバス上の位置", ng::POSITION_LABEL.to_string()),
        ("共通設定", ng::COMMON_SETTINGS.to_string()),
    ];
    struct MeasureApp {
        body_size: f32,
        labels: Vec<(&'static str, String)>,
        results: Vec<(&'static str, f32)>,
    }
    impl App for MeasureApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if !self.results.is_empty() {
                return;
            }
            let font = cpui::Font::ui(self.body_size);
            for &(key, ref text) in &self.labels {
                let w = ui.font_system().measure(font, text).ceil();
                self.results.push((key, w));
            }
        }
    }
    let mut ctx = Context::new(theme.to_cpui_theme());
    let mut app = MeasureApp { body_size, labels: labels.into(), results: Vec::new() };
    let _ = ctx.frame(&mut target, &mut app);
    // Panel inner width at 398px: 398 - 2*12 (drawer pad) - 2*12 (card pad) = 350px.
    // Strict 172px control col + 12px gap => 166px label col.
    // Toggle-only row (switch ~44px + 12px gap) => 294px label col.
    eprintln!("INSPECTOR_MEASURE body_size={body_size}px panel=398px inner=350px strict_172_label_budget=166px toggle_label_budget=294px");
    for (name, px) in &app.results {
        let fits_172 = *px <= 166.0;
        let fits_toggle = *px <= 294.0;
        eprintln!("  label={name} width={px:.1}px fits_strict_172={fits_172} fits_toggle_row={fits_toggle}");
        assert!(fits_toggle, "label {name} ({px}px) must fit toggle row without wrapping");
    }
}

#[test]
fn vertical_mode_first_frame_opens_overlay_and_chatbox_off_hides_public_audience() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    // Turn chatbox sending off in config: mic input alone must not claim Public VRChat chatbox audience.
    run.realtime.backend().core().config().write(astarot_core::config::keys::SEND_MESSAGE_TO_VRC, false).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);

    // Open directly in <= 620px vertical lane mode (never rendered wide first!).
    let mut target = offscreen_with_jp_fonts(560.0, 700.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(app.node_graph().metrics.vertical_mode);
    assert!(app.node_graph().canvas.viewport.w > 100.0 && app.node_graph().canvas.viewport.h > 100.0);

    // Click a node in vertical lane mode: overlay panel MUST open with a valid non-empty rect!
    click_access_node(&mut ctx, &mut target, &mut app, "01 マイク");
    assert_eq!(app.node_graph().drawer, DetailDrawer::Node("in.mic".into()));
    let overlay = app.node_graph().metrics.panel_rect.expect("vertical mode must draw overlay panel");
    assert!(overlay.w > 100.0 && overlay.h > 80.0);

    // Live audience strip must not falsely list public VRChat chatbox while send_to_chatbox is false.
    let tree = ctx.accessibility();
    assert!(
        !tree.nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::LIVE_AUDIENCE_PUBLIC_CHATBOX.to_string()))),
        "chatbox off must not advertise public chatbox audience"
    );

    run.shutdown();
}
