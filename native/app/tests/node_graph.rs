//! Offscreen integration tests, Stage 2 wiring/add/delete/consent/safety/emergency-stop tests,
//! AccessKit/keyboard checks, revisit restore checks, 50-node / 80-edge performance measurement
//! (pan/zoom, wire-drag redraw, flow animation cost, concurrent audio jitter), and visual
//! screenshot capture for `native/ui/src/node_graph`.

mod support;
#[path = "node_graph/card_settings.rs"]
mod card_settings;
#[path = "node_graph/idle_cards.rs"]
mod idle_cards;
#[path = "node_graph/two_screens.rs"]
mod two_screens;
#[path = "node_graph/setup_card.rs"]
mod setup_card;
#[path = "node_graph/said_over_graph.rs"]
mod said_over_graph;
#[path = "node_graph/workflow_rows.rs"]
mod workflow_rows;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use astarot_core::backend::Options as CoreOptions;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::runtimes::is_recognition;
use astarot_core::controller::messages::plan::free_graph::{
    ADDABLE_NODE_KINDS, GraphEdge, GraphNode, NodeCategory, PortKind, WorkflowTemplate, category_for_kind,
    requires_consent_kind,
};
use astarot_core::controller::messages::plan::view_state::{GraphViewState, SavedViewport};
use astarot_i18n::keys::{io_flow as flow_text, node_graph as ng, voice_ui};
use astarot_i18n::tr;
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_ui::io_flow::Projects;
use astarot_ui::node_graph::{
    BarIo, DetailDrawer, LiveAudienceSummary, NodeGraphAction, NodeGraphContext, NodeGraphView,
    canvas::{Camera, LOD_DETAIL_THRESHOLD, WireDragState, port_graph_position},
    card_frame::PortDirection,
    catalog::{AddDialogMode, PendingConsent, PluginConsent, display_kind_name, template_name},
};
use astarot_core::plugin::Candidate;
use astarot_ui::settings_frame::PageId;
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
    // Discovery appends "fonts" itself. OS fallback changes Japanese line breaks.
    let strategy = FontStrategy::discover_bundled_in(&[repo_root]);
    assert!(strategy.font_file_path().is_some(), "missing bundled Japanese font");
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
        Self::with_options(|_| {})
    }

    fn with_options(setup: impl FnOnce(&mut CoreOptions)) -> Self {
        Self::isolated(true,setup)
    }

    fn isolated(seed_settings: bool, setup: impl FnOnce(&mut CoreOptions)) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        // Seed safe headless test config: no first-run modal, no OSC/update traffic.
        let seed = json!({
            "FIRST_RUN_SETUP_AUTO_OPEN": false,
            "OSC_QUERY": false,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
        });
        if seed_settings { std::fs::write(dir.path().join("config.json"), seed.to_string()).expect("write seed config"); }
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
        options.services.secret_store = Arc::new(|_| MemoryStore::new());
        options.services.ops.telemetry_forced_off = Arc::new(|| true);
        options.services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
        options.services.vr.steamvr_install = None;
        options.services.gpu_memory = Arc::new(|| Ok(Vec::new()));
        options.services.machine_memory = Arc::new(Default::default);
        setup(&mut options);
        let realtime = RealtimeController::start(options, Err(OverlayError::Unsupported("headless test")));
        assert!(realtime.wait_ready(TIMEOUT), "realtime controller ready");
        Self { _dir: dir, realtime }
    }

    fn build_app(&self) -> SettingsApp {
        self.build_app_with_motion(true)
    }

    fn build_app_with_motion(&self, reduced: bool) -> SettingsApp {
        SettingsApp::new(
            self.realtime.config(),
            Platform::noop("0.10.0-test", reduced),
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
    let base = ctx.input.time.map_or_else(Instant::now, |now| now + Duration::from_millis(16));
    for i in 0..count {
        ctx.input.time = Some(base + Duration::from_millis(u64::from(i) * 16));
        let _ = ctx.frame(target, app);
    }
}

/// Draws the frame after the last one, however long that one took: a move that runs on the clock
/// goes on by one step.
fn next_frame(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    ctx.input.time = ctx.input.time.map(|now| now + Duration::from_millis(16));
    let _ = ctx.frame(target, app);
}

fn click_at(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, x: f32, y: f32) {
    click_at_frame(ctx, target, app, x, y);
}

fn click_at_frame(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, x: f32, y: f32) -> cpui::FrameOutput {
    ctx.input.pointer = Some((x, y));
    let _ = ctx.frame(target, app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(target, app);
    (ctx.input.pressed, ctx.input.released, ctx.input.down) = (false, true, false);
    let release = ctx.frame(target, app);
    ctx.input.released = false;
    ctx.input.pointer = None;
    step_frames(ctx, target, app, 3);
    release
}

fn drag_between(
    ctx: &mut Context,
    target: &mut Offscreen,
    app: &mut SettingsApp,
    from: (f32, f32),
    to: (f32, f32),
) {
    ctx.input.pointer = Some(from);
    let _ = ctx.frame(target, app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(target, app);
    ctx.input.pressed = false;
    let mid = ((from.0 + to.0) * 0.5, (from.1 + to.1) * 0.5);
    ctx.input.pointer = Some(mid);
    let _ = ctx.frame(target, app);
    ctx.input.pointer = Some(to);
    let _ = ctx.frame(target, app);
    (ctx.input.down, ctx.input.released) = (false, true);
    let _ = ctx.frame(target, app);
    ctx.input.released = false;
    ctx.input.pointer = None;
    step_frames(ctx, target, app, 3);
}

fn click_access_node(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, needle: &str) {
    click_access_node_frame(ctx, target, app, needle);
}

fn click_access_node_frame(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, needle: &str) -> cpui::FrameOutput {
    let tree = ctx.accessibility();
    let bounds = tree
        .nodes
        .iter()
        .find_map(|(_, n)| {
            let label = n.label()?;
            (n.role() == Role::Button && label.contains(needle)).then(|| n.bounds()).flatten()
        })
        .unwrap_or_else(|| panic!("expected button containing {needle:?}"));
    // Click near the vertical center-middle of the button (avoids top title/toggle hit zones on node cards).
    let cx = ((bounds.x0 + bounds.x1) * 0.5) as f32;
    let cy = (bounds.y0 + (bounds.y1 - bounds.y0) * 0.58) as f32;
    click_at_frame(ctx, target, app, cx, cy)
}

// The launcher also contains the word "Create". Match the dialog button exactly.
fn click_template_create(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    let label = ng::stage2::TEMPLATE_CREATE_BUTTON.to_string();
    let tree = ctx.accessibility();
    let button = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(label.as_str()))
        .expect("template creation button");
    let (x, y) = middle(button.1.bounds().unwrap());
    click_at(ctx, target, app, x, y);
}

/// Opens the Resources screen and waits for what the workflow uses.
fn open_resources(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    click_access_node(ctx, target, app, &ng::sidebar::RESOURCES.to_string());
    let end = Instant::now() + TIMEOUT;
    while !support::resources_are_in(ctx) {
        assert!(Instant::now() < end, "the Resources screen never said what the workflow uses");
        step_frames(ctx, target, app, 1);
    }
}

/// Presses a button of the Resources screen, wherever it is by then: the memory in use, which
/// comes from off the UI thread too, moves it.
fn press_in_resources(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, name: &str) {
    let tree = ctx.accessibility();
    let (button, _) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(name))
        .unwrap_or_else(|| panic!("expected a button named {name:?}"));
    assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
        action: cpui::accesskit::Action::Click,
        target_tree: cpui::accesskit::TreeId::ROOT, target_node: *button, data: None,
    }));
    step_frames(ctx, target, app, 6);
}

/// Advances the synthetic CPUI frame clock so timed inline confirmations can be tested deterministically.
fn advance_time(ctx: &mut Context, delta: Duration) {
    let base = ctx.input.time.unwrap_or_else(Instant::now);
    ctx.input.time = Some(base + delta);
}

/// The description of the inline Stop all confirmation button while armed (and ensures no modal
/// dialog opened for it).
fn stop_question(ctx: &Context) -> Option<String> {
    let question = flow_text::STOP_QUESTION.to_string();
    let confirm = flow_text::CONFIRM_STOP_ALL.to_string();
    let tree = ctx.accessibility();
    assert!(
        !tree.nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(&question)),
        "Stop all must use inline button confirmation instead of a modal dialog"
    );
    let (_, button) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(&confirm))?;
    Some(button.description().unwrap_or_default().to_owned())
}

/// Confirms the armed inline Stop all button (after the 400 ms double-click guard elapses).
fn confirm_stop_all(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    step_frames(ctx, target, app, 2);
    assert!(stop_question(ctx).is_some(), "Stop all has to ask first");
    advance_time(ctx, Duration::from_millis(500));
    step_frames(ctx, target, app, 1);
    let name = flow_text::CONFIRM_STOP_ALL.to_string();
    let confirm = ctx.accessibility().nodes.iter().rev().find_map(|(_, n)| {
        (n.role() == Role::Button && n.label() == Some(&name)).then(|| n.bounds()).flatten()
    });
    let (x, y) = middle(confirm.expect("the inline button that confirms"));
    click_at(ctx, target, app, x, y);
}

fn stop_all(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    click_access_node(ctx, target, app, &flow_text::STOP_ALL.to_string());
    confirm_stop_all(ctx, target, app);
}

/// Draws frames until the graph hears that Stop all, which runs off the UI thread, has ended.
fn wait_for_stop(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    let end = Instant::now() + TIMEOUT;
    while !app.node_graph().has_stop_receipt() {
        assert!(Instant::now() < end, "Stop all never ended");
        step_frames(ctx, target, app, 1);
    }
}

/// The name of the open workflow's row in the sidebar, the way from the resources and the settings
/// back to the graph.
fn open_workflow_row(ctx: &Context) -> String {
    let selected = ng::sidebar::SELECTED.to_string();
    let tree = ctx.accessibility();
    let row = tree.nodes.iter().find_map(|(_, n)| n.label().filter(|l| n.role() == Role::Button && l.contains(" / ") && l.contains(&selected)));
    row.expect("the open workflow's row").to_owned()
}

fn port_screen_pos(app: &SettingsApp, project: &Project, node_id: &str, dir: PortDirection, port_id: &str) -> (f32, f32) {
    let node = project
        .graph
        .nodes
        .iter()
        .find(|n| n.id == node_id)
        .unwrap_or_else(|| panic!("node {node_id} not found"));
    let (gx, gy) = port_graph_position(node, dir, port_id).expect("port position");
    let vp = app.node_graph().canvas.viewport;
    let (lx, ly) = app.node_graph().canvas.camera.graph_to_local(gx, gy);
    (vp.x + lx, vp.y + ly)
}

#[test]
fn an_open_card_does_not_swallow_a_placement_click() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1600., 950., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    assert!(app.node_graph_mut().settings.toggle_open("in.chat"));
    step_frames(&mut ctx, &mut target, &mut app, 3);
    let vp = app.node_graph().canvas.viewport;
    let camera = Camera { zoom: 0.75, pan_x: 60., pan_y: 160. };
    app.node_graph_mut().canvas.camera = camera;
    let (x, y) = camera.graph_to_local(732., -79.);
    let at = (vp.x + x, vp.y + y);
    app.node_graph_mut().canvas.placing_kind = Some("core.talk_ai".into());
    ctx.input.pointer = Some(at);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    save_offscreen_png(&target, "placement.png");
    click_at(&mut ctx, &mut target, &mut app, at.0, at.1);
    assert!(app.node_graph().canvas.placing_kind.is_none());
    let id = app.node_graph().selected_node_id().unwrap();
    let project = app.node_graph().current_project(&sidebar_host(&run).projects);
    let node = project.graph.nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(node.kind, "core.talk_ai");
    assert_eq!(node.xy, [728, -80]);
    save_offscreen_png(&target, "placed.png");
    run.shutdown();
}

#[test]
fn placement_tracks_motion_and_a_drag_follows_each_frame_before_commit() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1600., 950., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    let vp = app.node_graph().canvas.viewport;
    app.node_graph_mut().canvas.camera = Camera { zoom: 1., pan_x: 40., pan_y: 60. };
    app.node_graph_mut().canvas.placing_kind = Some("core.talk_ai".into());
    ctx.input.pointer = Some((vp.x + 500., vp.y + 48.));
    step_frames(&mut ctx, &mut target, &mut app, 3);
    let mut requests = 0;
    for dx in 1..=12 {
        ctx.input.pointer = Some((vp.x + 500. + dx as f32, vp.y + 48.));
        if ctx.pointer_moved() {
            requests += 1;
            step_frames(&mut ctx, &mut target, &mut app, 1);
        }
    }
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert!(app.node_graph().canvas.placing_kind.is_none());
    let mic = |ctx: &Context| ctx.accessibility().nodes.iter()
        .find_map(|(_, n)| (n.role() == Role::Button && n.label()?.contains("01 マイク")).then(|| n.bounds()).flatten())
        .expect("mic node visible");
    let initial = mic(&ctx);
    let from = ((initial.x0 + initial.x1) as f32 * 0.5, (initial.y0 + initial.y1) as f32 * 0.5);
    ctx.input.pointer = Some(from);
    step_frames(&mut ctx, &mut target, &mut app, 1);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.pressed = false;
    ctx.input.shift = true;
    let mut aligned = 0;
    for dx in 5..=16 {
        ctx.input.pointer = Some((from.0 + dx as f32, from.1 + 9.));
        step_frames(&mut ctx, &mut target, &mut app, 1);
        let shown = mic(&ctx);
        if (shown.x0 - initial.x0 - f64::from(dx)).abs() < 0.1 && (shown.y0 - initial.y0 - 9.).abs() < 0.1 {
            aligned += 1;
        }
    }
    assert_eq!((requests, aligned), (12, 12));
    save_offscreen_png(&target, "moving.png");
    assert_eq!(app.node_graph().current_plan_id(), 0);
    (ctx.input.down, ctx.input.released) = (false, true);
    step_frames(&mut ctx, &mut target, &mut app, 1);
    let project = app.node_graph().current_project(&sidebar_host(&run).projects);
    assert_eq!(project.graph.coordinates()["in.mic"], [48, 41]);
    run.shutdown();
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
    assert!((0.22..=1.35).contains(&initial_zoom), "unexpected initial fit zoom: {initial_zoom}");

    // Every canonical node is exposed as its own AccessKit Button widget (Decision 366 Q5).
    let tree = ctx.accessibility();
    let graph_buttons: Vec<String> = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| (n.role() == Role::Button).then(|| n.label().map(str::to_owned)).flatten())
        .collect();
    assert!(graph_buttons.iter().any(|l| l.contains("01") && l.contains("マイク")), "buttons: {graph_buttons:?}");
    assert!(graph_buttons.iter().any(|l| l.contains("翻訳")), "buttons: {graph_buttons:?}");

    // The sidebar uses "ワークフロー" (not "経路プリセット" or "テンプレート", per template-decision-note).
    assert!(tree.nodes.iter().any(|(_, n)| {
        n.label().is_some_and(|l| l.contains("ワークフロー"))
            || n.value().is_some_and(|v| v.contains("ワークフロー"))
    }));

    // Stop stays visible.
    assert!(graph_buttons.iter().any(|l| l.contains(&flow_text::STOP_ALL.to_string())));
    assert!(!graph_buttons.iter().any(|l| l.contains(&voice_ui::TOPBAR_STOP.to_string())), "idle speech cannot be stopped");

    save_offscreen_png(&target, "01-default-fit-1280x720.png");

    if std::env::var_os("ASTAROT_ZOOM_SWEEP").is_some() {
        let camera = app.node_graph().canvas.camera;
        eprintln!("initial {initial_zoom} description {}", app.theme().typography.description);
        for percent in [45, 46, 54, 55, 75, 100] {
            app.node_graph_mut().canvas.camera.zoom = percent as f32 / 100.;
            step_frames(&mut ctx, &mut target, &mut app, 3);
            save_offscreen_png(&target, &format!("zoom-{percent}.png"));
        }
        app.node_graph_mut().canvas.camera = camera;
        step_frames(&mut ctx, &mut target, &mut app, 3);
    }

    // 2. Selecting a node opens the right overlay drawer at 1280x720 without pushing canvas.
    let canvas_w_before = app.node_graph().metrics.canvas_w;
    click_access_node(&mut ctx, &mut target, &mut app, "04 翻訳");
    assert_eq!(app.node_graph().selected_node_id(), Some("tx.send"));
    assert!(app.node_graph().metrics.drawer_open);
    assert!(app.node_graph().metrics.right_drawer);
    assert!((app.node_graph().metrics.canvas_w - canvas_w_before).abs() < 0.5, "overlay must not push canvas");
    assert!((app.node_graph().metrics.drawer_w - 398.0).abs() < 1.0);
    let tree = ctx.accessibility();
    let visible = |key: astarot_i18n::Key| tree.nodes.iter().any(|(_, n)| n.role() == Role::Label && n.value() == Some(&key.to_string()));
    assert!(visible(ng::settings::TRANSLATION_DEFAULTS));
    assert!(visible(ng::settings::INSTRUCTIONS_SAFETY));
    assert!(!visible(ng::DUPLICATE_ROW_TITLE) && !visible(ng::settings::COMMON_OF_DEFAULT));
    assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Button
        && n.description() == Some(&ng::EDIT_NEEDS_DUPLICATE.to_string())));
    assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Button
        && n.description().is_some_and(|d| d.contains(&ng::settings::COMMON_OF_DEFAULT.to_string())
            && d.contains(&ng::settings::TRANSLATION_INSTRUCTIONS_INHERIT_HINT.to_string()))));
    save_offscreen_png(&target, "03-panel-open-right-1280x720.png");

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
    drag_between(
        &mut ctx,
        &mut target,
        &mut app,
        (vp.x + 40.0, vp.y + 200.0),
        (vp.x + 100.0, vp.y + 240.0),
    );
    let pan_after = (app.node_graph().canvas.camera.pan_x, app.node_graph().canvas.camera.pan_y);
    assert!((pan_after.0 - pan_before.0).abs() > 20.0, "pan did not move: {pan_before:?} -> {pan_after:?}");

    // 4. Fit view so node 01 is cleanly in view, then drag its body to move its coordinates.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::FIT_VIEW.to_string());
    let before_drag = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Button && n.label()?.contains("01 マイク")).then(|| n.bounds()).flatten())
        .expect("mic node visible");
    let sx = ((before_drag.x0 + before_drag.x1) * 0.5) as f32;
    let sy = (before_drag.y0 + (before_drag.y1 - before_drag.y0) * 0.62) as f32;
    drag_between(&mut ctx, &mut target, &mut app, (sx, sy), (sx + 60.0, sy + 40.0));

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

    // 6. Responsive layouts: 860x640 bottom drawer, 640x740 (< 680px), and 420x740 vertical flow.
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
    save_offscreen_png(&target_mid, "04-narrow-bottom-860x640.png");

    // Under 680px (640x740) with search button still accessible.
    let mut target_under680 = offscreen_with_jp_fonts(640.0, 740.0, 1.0);
    revisited.node_graph_mut().drawer = DetailDrawer::Closed;
    step_frames(&mut ctx2, &mut target_under680, &mut revisited, 3);
    save_offscreen_png(&target_under680, "05-compact-under-680-640x740.png");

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
fn stage2_add_node_placement_wiring_link_release_keyboard_wire_consent_safety_and_undo_redo() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    // 1. Open "+ Add node" dialog (6 categories, 2-column grid) and capture dialog screenshot.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::ADD_NODE.to_string());
    assert!(app.node_graph().add_dialog.is_open());
    save_offscreen_png(&target, "08-add-node-dialog-1280x720.png");

    // Pick "用語辞書" (core.glossary) -> enters Placement Mode.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::KIND_GLOSSARY.to_string());
    assert_eq!(app.node_graph().canvas.placing_kind.as_deref(), Some("core.glossary"));

    // Click on canvas at the empty slot right below in.mic ([32, 188]) -> aligned with the mic and
    // selected. The detail panel stays closed: it would cover the node and those to wire it to.
    let vp = app.node_graph().canvas.viewport;
    let (slot_lx, slot_ly) = app.node_graph().canvas.camera.graph_to_local(32.0, 188.0);
    click_at(&mut ctx, &mut target, &mut app, vp.x + slot_lx, vp.y + slot_ly);
    assert!(app.node_graph().canvas.placing_kind.is_none());
    let glossary_id = app
        .node_graph()
        .selected_node_id()
        .expect("placed glossary node selected")
        .to_owned();
    assert!(glossary_id.starts_with("node.glossary."));
    assert_eq!(app.node_graph().drawer, DetailDrawer::Closed);

    // 2. Capture card closeup showing real states side by side (no fabricated Safe Mode state):
    //    - Configured canonical nodes (in.mic, asr.mic) in their real stopped state
    //    - Newly placed glossary node (glossary_id) in Input Disconnected state ("入力が未接続")
    app.node_graph_mut().drawer = DetailDrawer::Closed;
    app.node_graph_mut().canvas.camera.zoom = 1.15;
    app.node_graph_mut().canvas.camera.pan_x = 24.0;
    app.node_graph_mut().canvas.camera.pan_y = 20.0;
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "02-card-closeup-states-1280x720.png");

    // 3. Pointer wiring + magnetic snap: drag from asr.mic output to glossary input (slightly offset to prove snapping).
    let base_projects = Projects {
        default_deleted: false,
        default: run.realtime.backend().core().default_project(),
        active: None,
        local_stands_in: false,
        saved: vec![],
        recording: false,
        saving: None,
        file_updates: vec![],
        file_finished: None,
        share_failed: false,
        saving_notice: None,
        warning_ids: vec![],
        incomplete: false,
        epoch: 0,
        problems: vec![],
        file_problems: vec![],
        preview: None,
        prepared: None,
        busy: false,
        stopping: false,
        last_stop: None,
        notice: None,
    };
    let closeup = app.node_graph().current_project(&base_projects);
    let socket = port_screen_pos(&app, &closeup, &glossary_id, PortDirection::In, "text");
    ctx.input.pointer = Some(socket);
    step_frames(&mut ctx, &mut target, &mut app, 2);
    save_offscreen_png(&target, "port-hover.png");
    let glossary = closeup.graph.nodes.iter().find(|n| n.id == glossary_id).unwrap();
    let center = port_graph_position(glossary, PortDirection::In, "text").unwrap();
    app.node_graph_mut().canvas.preview_wire_override = Some(WireDragState {
        from_node: "asr.mic".into(),
        from_port: "text".into(),
        from_dir: PortDirection::Out,
        port_kind: PortKind::Text,
        current_graph: center,
    });
    step_frames(&mut ctx, &mut target, &mut app, 2);
    save_offscreen_png(&target, "port-snap.png");
    assert_eq!(app.node_graph().canvas.wire_preview.as_ref().unwrap().to_node, glossary_id);
    app.node_graph_mut().canvas.preview_wire_override = None;
    ctx.input.pointer = None;
    let nodes_to_fit = closeup.graph.nodes;
    app.node_graph_mut().canvas.camera.fit_nodes(&nodes_to_fit, vp.w, vp.h);
    step_frames(&mut ctx, &mut target, &mut app, 2);

    // Stage mid-wire visual preview screenshot (Audio output dragging -> only Audio inputs glow, rest 25%).
    let snap_before_wire = app.node_graph().current_project(&base_projects);
    let mic_node = snap_before_wire.graph.nodes.iter().find(|n| n.id == "in.mic").unwrap();
    app.node_graph_mut().canvas.preview_wire_override = Some(WireDragState {
        from_node: "in.mic".into(),
        from_port: "audio".into(),
        from_dir: PortDirection::Out,
        port_kind: PortKind::Audio,
        current_graph: (mic_node.xy[0] as f32 + 440.0, mic_node.xy[1] as f32 + 190.0),
    });
    step_frames(&mut ctx, &mut target, &mut app, 2);
    save_offscreen_png(&target, "06-wiring-in-progress-1280x720.png");
    app.node_graph_mut().canvas.preview_wire_override = None;
    step_frames(&mut ctx, &mut target, &mut app, 2);

    // Actually drag wire from asr.mic:text -> glossary_id:text (with 14 px snap offset).
    let proj_now = app.node_graph().current_project(&base_projects);
    let from_pt = port_screen_pos(&app, &proj_now, "asr.mic", PortDirection::Out, "text");
    let to_pt = port_screen_pos(&app, &proj_now, &glossary_id, PortDirection::In, "text");
    drag_between(&mut ctx, &mut target, &mut app, from_pt, (to_pt.0 - 12.0, to_pt.1 + 8.0));
    let after_wire = app.node_graph().current_project(&base_projects);
    assert!(
        after_wire
            .graph
            .edges
            .iter()
            .any(|e| e.from[0] == "asr.mic" && e.to[0] == glossary_id),
        "magnetic snap drag should connect asr.mic -> {glossary_id}"
    );

    // Multi-input addition: drag in.chat:text -> glossary_id:text -> keeps BOTH wires!
    let from_chat = port_screen_pos(&app, &after_wire, "in.chat", PortDirection::Out, "text");
    let to_gloss = port_screen_pos(&app, &after_wire, &glossary_id, PortDirection::In, "text");
    drag_between(&mut ctx, &mut target, &mut app, from_chat, to_gloss);
    let after_add = app.node_graph().current_project(&base_projects);
    assert!(after_add.graph.edges.iter().any(|e| e.from[0] == "in.chat" && e.to[0] == glossary_id));
    assert!(after_add.graph.edges.iter().any(|e| e.from[0] == "asr.mic" && e.to[0] == glossary_id));

    // Undo removes in.chat -> glossary_id while keeping asr.mic -> glossary_id; Redo restores both!
    click_access_node(&mut ctx, &mut target, &mut app, &ng::UNDO.to_string());
    assert!(app.node_graph().toast_message().is_none());
    let after_undo = app.node_graph().current_project(&base_projects);
    assert!(after_undo.graph.edges.iter().any(|e| e.from[0] == "asr.mic" && e.to[0] == glossary_id));
    assert!(!after_undo.graph.edges.iter().any(|e| e.from[0] == "in.chat" && e.to[0] == glossary_id));
    click_access_node(&mut ctx, &mut target, &mut app, &ng::REDO.to_string());
    let after_redo = app.node_graph().current_project(&base_projects);
    assert!(after_redo.graph.edges.iter().any(|e| e.from[0] == "in.chat" && e.to[0] == glossary_id));
    assert!(after_redo.graph.edges.iter().any(|e| e.from[0] == "asr.mic" && e.to[0] == glossary_id));

    // 4. Safety boundary via pointer wiring: dragging in.speaker:audio -> out.audio:audio MUST be rejected!
    let spk_pt = port_screen_pos(&app, &after_redo, "in.speaker", PortDirection::Out, "audio");
    let vmic_pt = port_screen_pos(&app, &after_redo, "out.audio", PortDirection::In, "audio");
    drag_between(&mut ctx, &mut target, &mut app, spk_pt, vmic_pt);
    let after_unsafe = app.node_graph().current_project(&base_projects);
    assert!(
        !after_unsafe
            .graph
            .edges
            .iter()
            .any(|e| e.from[0] == "in.speaker" && e.to[0] == "out.audio"),
        "private speaker -> virtual mic must be blocked"
    );
    assert_eq!(
        app.node_graph().toast_message(),
        Some(ng::stage2::TOAST_PRIVATE_TO_PUBLIC.to_string().as_str())
    );

    // 5. Link Release: drag from in.mic:audio into empty canvas space -> Link Release dialog opens!
    let mic_out = port_screen_pos(&app, &after_unsafe, "in.mic", PortDirection::Out, "audio");
    drag_between(&mut ctx, &mut target, &mut app, mic_out, (vp.x + vp.w - 40.0, vp.y + 40.0));
    assert!(matches!(app.node_graph().add_dialog.mode, Some(AddDialogMode::LinkRelease(_))));
    assert!(app.node_graph().add_dialog.filtered_kinds().contains(&"core.rvc"));
    assert!(!app.node_graph().add_dialog.filtered_kinds().contains(&"core.translate"));
    // Pick "スピーカー出力" (core.speaker_output) -> placed and connected automatically!
    click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::KIND_SPEAKER_OUTPUT.to_string());
    let after_lr = app.node_graph().current_project(&base_projects);
    assert!(
        after_lr
            .graph
            .nodes
            .iter()
            .any(|n| n.kind == "core.speaker_output"),
        "Link Release should place chosen compatible node"
    );
    assert!(
        after_lr
            .graph
            .edges
            .iter()
            .any(|e| e.from[0] == "in.mic" && e.to[0].starts_with("node.speaker_output.")),
        "Link Release should auto-connect the dragged port to the new node"
    );

    // 6. Keyboard 2-step wiring: start from glossary_id, cycle candidate, press Enter to connect!
    let proj_kb = app.node_graph().current_project(&base_projects);
    assert!(app.node_graph_mut().canvas.start_keyboard_wire(&glossary_id, &proj_kb));
    step_frames(&mut ctx, &mut target, &mut app, 2);
    let wire = app.node_graph().canvas.keyboard_wire.as_ref().unwrap();
    let chatbox = wire.candidates.iter().position(|c| c.to_node == "out.chatbox").unwrap();
    for _ in 0..chatbox {
        ctx.input.push_key(Key::Right);
        step_frames(&mut ctx, &mut target, &mut app, 2);
    }
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert!(app.node_graph().canvas.keyboard_wire.is_none());
    let after_kb = app.node_graph().current_project(&base_projects);
    assert!(
        after_kb.graph.edges.iter().any(|e| e.from[0] == glossary_id && e.to[0] == "out.chatbox"),
        "keyboard wiring must connect the glossary to Chatbox"
    );
    // Wiring preserves the duplicate's explicit OFF. Turn it on in the inspector.
    assert!(!after_kb.routes.get("chat_chatbox").on);
    assert!(app.node_graph().pending_consent.is_none());
    let chatbox = after_kb.graph.nodes.iter().find(|n| n.id == "out.chatbox").unwrap();
    let camera = app.node_graph().canvas.camera;
    app.node_graph_mut().canvas.camera.center_on(chatbox, vp.w, vp.h, true);
    app.node_graph_mut().selected_node = Some(chatbox.id.clone());
    app.node_graph_mut().drawer = DetailDrawer::Node(chatbox.id.clone());
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "chatbox-consent.png");
    let title = ng::stage2::KIND_VRCHAT_CHAT.to_string();
    let toggle = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
        (n.role() == Role::Switch && n.label() == Some(title.as_str())).then(|| n.bounds()).flatten()
    }).expect("Chatbox switch");
    click_at(
        &mut ctx,
        &mut target,
        &mut app,
        ((toggle.x0 + toggle.x1) * 0.5) as f32,
        ((toggle.y0 + toggle.y1) * 0.5) as f32,
    );
    assert_eq!(app.node_graph().pending_consent.as_ref().unwrap().node_id, "out.chatbox");
    assert!(!app.node_graph().current_project(&base_projects).routes.get("chat_chatbox").on);
    click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::CONSENT_CANCEL.to_string());
    assert!(app.node_graph().pending_consent.is_none());
    app.node_graph_mut().canvas.camera = camera;
    let cancelled = app.node_graph().current_project(&base_projects);
    assert!(!cancelled.routes.get("chat_chatbox").on);
    assert!(cancelled.graph.edges.iter().any(|e| e.from[0] == glossary_id && e.to[0] == "out.chatbox"));

    // 7. Consent-requiring kinds: add core.talk_ai and core.plugin -> both start OFF;
    //    toggling core.talk_ai opens 3-check consent dialog; core.plugin stays OFF honestly.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::ADD_NODE.to_string());
    // Input now has 5 nodes (3 rows) with core.screen_region, so filter to keep Talk AI inside the dialog viewport.
    app.node_graph_mut().add_dialog.query = ng::stage2::KIND_TALK_AI.to_string();
    step_frames(&mut ctx, &mut target, &mut app, 2);
    click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::KIND_TALK_AI.to_string());
    assert_eq!(app.node_graph().canvas.placing_kind.as_deref(), Some("core.talk_ai"));
    click_at(&mut ctx, &mut target, &mut app, vp.x + 300.0, vp.y + 420.0);
    let talk_id = app.node_graph().selected_node_id().unwrap().to_owned();
    assert!(talk_id.starts_with("node.talk_ai."), "expected placed Talk AI node, got {talk_id}");
    assert!(!app.node_graph().current_project(&base_projects).graph.node_is_enabled(&talk_id, &base_projects.default.routes));

    // Toggle Talk AI ON from inspector switch -> opens PendingConsent modal (NOT immediately ON!).
    let talk_toggle_bounds = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.role() == Role::Switch && n.label().is_some_and(|l| l.contains("おしゃべりAI")))
                .then(|| n.bounds())
                .flatten()
        })
        .expect("Talk AI switch in inspector");
    click_at(
        &mut ctx,
        &mut target,
        &mut app,
        ((talk_toggle_bounds.x0 + talk_toggle_bounds.x1) * 0.5) as f32,
        ((talk_toggle_bounds.y0 + talk_toggle_bounds.y1) * 0.5) as f32,
    );
    assert!(app.node_graph().pending_consent.is_some(), "enabling Talk AI must open consent dialog");
    // Cancel consent with Escape -> stays OFF.
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert!(app.node_graph().pending_consent.is_none());
    assert!(!app.node_graph().current_project(&base_projects).graph.node_is_enabled(&talk_id, &base_projects.default.routes));

    // 8. Template Dialog screenshot & creation (starts on, never bypasses consent).
    click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::NEW_WORKFLOW.to_string());
    assert!(app.node_graph().template_dialog.open);
    save_offscreen_png(&target, "09-template-dialog-1280x720.png");
    app.node_graph_mut().template_dialog.close();
    app.node_graph_mut().create_workflow_from_template(
        "おしゃべりテスト".into(),
        WorkflowTemplate::TalkAi,
        &base_projects,
    );
    step_frames(&mut ctx, &mut target, &mut app, 2);
    let tpl_proj = app.node_graph().current_project(&base_projects);
    assert!(tpl_proj.graph.nodes.iter().all(|n| n.explicit_enabled() == Some(true) && !n.consent_confirmed()));
    assert_eq!(tpl_proj.graph.template_origin, WorkflowTemplate::TalkAi.origin());
    click_access_node(&mut ctx, &mut target, &mut app, &flow_text::SAVE_PLAN.to_string());
    let saved_tpl = run
        .realtime
        .backend()
        .core()
        .saved_projects()
        .into_iter()
        .find(|p| p.name == "おしゃべりテスト")
        .expect("template workflow saved");
    assert_eq!(saved_tpl.graph.template_origin, WorkflowTemplate::TalkAi.origin());

    run.shutdown();
}

#[test]
fn idle_emergency_stop_hides_restore_preserves_snapshot_and_avoids_fabricated_safe_mode_state() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    // Stop everything with the button that is always on the bar.
    stop_all(&mut ctx, &mut target, &mut app);
    wait_for_stop(&mut ctx, &mut target, &mut app);
    assert!(app.node_graph().has_pre_stop_snapshot());
    let captured_ids = app
        .node_graph()
        .pre_stop_snapshot()
        .expect("pre-stop snapshot recorded on StopAll")
        .active_node_ids
        .clone();
    assert!(
        captured_ids.is_empty(),
        "when no runtime feature is live before StopAll, snapshot must stay empty instead of falling back to idle enabled nodes"
    );

    // An idle stop has no switches to restore.
    let tree = ctx.accessibility();
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::EMERGENCY_STOPPED_BANNER.to_string()))),
        "emergency stop banner must remain visible"
    );
    assert!(
        !tree.nodes.iter().any(|(_, n)| {
            n.label()
                .is_some_and(|l| l.contains("止める前に戻す") || l.contains("Restore before stop"))
        }),
        "an idle snapshot must not offer a restart"
    );
    assert!(
        !tree.nodes.iter().any(|(_, n)| {
            n.label()
                .is_some_and(|l| l.contains(&ng::stage2::STATUS_PREFIX_SAFE_MODE.to_string()))
        }),
        "Safe Mode status must not be fabricated without real host readiness"
    );
    assert!(app.node_graph().toast_message().is_none());
    save_offscreen_png(&target, "07-emergency-stop-1280x720.png");

    // Manually toggling a node ON during Emergency Stop must NOT discard `pre_stop_snapshot`!
    click_access_node(&mut ctx, &mut target, &mut app, "01 マイク");
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::EMERGENCY_STOPPED_INSPECTOR);
    let mic_switch = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.role() == Role::Switch && n.label().is_some_and(|l| l.contains("マイク")))
                .then(|| n.bounds())
                .flatten()
        })
        .expect("mic switch in inspector");
    click_at(
        &mut ctx,
        &mut target,
        &mut app,
        ((mic_switch.x0 + mic_switch.x1) * 0.5) as f32,
        ((mic_switch.y0 + mic_switch.y1) * 0.5) as f32,
    );
    assert!(
        app.node_graph().has_pre_stop_snapshot(),
        "manual toggle during emergency stop must preserve pre_stop_snapshot"
    );
    assert_eq!(
        app.node_graph().pre_stop_snapshot().map(|s| s.active_node_ids.as_slice()),
        Some(captured_ids.as_slice()),
        "manual toggle must not overwrite captured pre-stop active nodes"
    );
    assert!(
        !ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.label()
                .is_some_and(|l| l.contains("止める前に戻す") || l.contains("Restore before stop"))
        }),
        "restore button must stay hidden after manual toggle as well"
    );
    assert!(
        app.node_graph().toast_message().is_none(),
        "no fabricated Safe Mode notice may appear without host restore execution"
    );

    run.shutdown();
}

fn wait_for_graph(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, key: astarot_i18n::Key) {
    let end = Instant::now() + TIMEOUT;
    loop {
        step_frames(ctx, target, app, 1);
        let labels: Vec<_> = ctx.accessibility().nodes.iter()
            .filter_map(|(_, n)| n.label().map(str::to_owned)).collect();
        if labels.iter().any(|l| l.contains(&key.to_string())) { break; }
        assert!(Instant::now() < end, "missing {key}: {labels:?}");
    }
}

#[test]
fn emergency_stop_restore_checks_real_switch_replies_budget_retry_and_panel_stop() {
    use astarot_core::config::keys;
    use astarot_core::controller::translation::{LocalError, LocalSetup, LocalTranslation};

    struct Translator {
        available: AtomicBool,
        resume: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }
    impl LocalTranslation for Translator {
        fn load(&self, _: &LocalSetup) -> Result<(), LocalError> {
            if !self.available.load(Ordering::SeqCst) { return Err(LocalError::Missing); }
            self.resume.lock().unwrap().recv_timeout(TIMEOUT).expect("release translation after minimizing");
            Ok(())
        }
        fn loaded(&self) -> Option<LocalSetup> { None }
        fn translate(&self, _: &str, _: &str, _: &str) -> Result<String, LocalError> {
            panic!("no text may leave the test")
        }
    }
    let _lang = astarot_i18n::testing::use_language("ja");
    let (release, wait) = std::sync::mpsc::channel();
    let translator = Arc::new(Translator {
        available: AtomicBool::new(false),
        resume: std::sync::Mutex::new(wait),
    });
    let run = TestRealtime::with_options(|options| {
        options.services.machine_memory = Arc::new(|| astarot_core::controller::resource_budget::Machine {
            gpu: None, ram: Some(256 * 1024 * 1024),
        });
        let local = translator.clone();
        options.services.translation.local = Arc::new(move |_| local.clone());
        options.services.translation.weight_available = Arc::new(|_| true);
    });
    let config = run.realtime.config();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    // Set runtime flags only. No microphone or network service starts.
    config.write(keys::SAFE_MODE, false).unwrap();
    config.write(keys::ENABLE_TRANSLATION, true).unwrap();
    step_frames(&mut ctx, &mut target, &mut app, 6);
    stop_all(&mut ctx, &mut target, &mut app);
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_PREVIOUS);
    assert!(!config.read(keys::ENABLE_TRANSLATION));
    click_access_node(&mut ctx, &mut target, &mut app, &ng::RESTORE_PREVIOUS.to_string());
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_FAILED);
    assert!(app.node_graph().has_pre_stop_snapshot() && app.node_graph().has_stop_receipt());
    save_offscreen_png(&target, "failed.png");
    if ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some("OK")) {
        click_access_node(&mut ctx, &mut target, &mut app, "OK");
    }
    translator.available.store(true, Ordering::SeqCst);
    config.write(keys::SAFE_MODE, true).unwrap();
    click_access_node(&mut ctx, &mut target, &mut app, &ng::RESTORE_PREVIOUS.to_string());
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_BUDGET);
    assert!(!config.read(keys::ENABLE_TRANSLATION));
    assert!(app.node_graph().has_pre_stop_snapshot());
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::stage2::STATUS_PREFIX_SAFE_MODE.to_string()))));
    save_offscreen_png(&target, "budget.png");
    app.node_graph_mut().drawer = DetailDrawer::Node("tx.send".into());
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::stage2::INSPECTOR_STATUS_SAFE_MODE);
    save_offscreen_png(&target, "budget-inspector.png");
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    config.write(keys::SAFE_MODE, false).unwrap();
    click_access_node(&mut ctx, &mut target, &mut app, &ng::RESTORE_PREVIOUS.to_string());
    assert!(!config.read(keys::ENABLE_TRANSLATION));
    let next = app.poll_project_switch();
    release.send(()).unwrap();
    assert!(next.is_some(), "a pending recovery must schedule a background wake");
    // All windows minimized after release. Only the background timer can advance the queue.
    let end = Instant::now() + TIMEOUT;
    while let Some(wait) = app.poll_project_switch() {
        assert!(Instant::now() < end, "background recovery stalled");
        std::thread::sleep(wait);
    }
    assert!(config.read(keys::ENABLE_TRANSLATION), "translation must resume before another frame");
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_DONE);
    assert!(config.read(keys::ENABLE_TRANSLATION));
    assert!(!app.node_graph().has_stop_receipt());
    save_offscreen_png(&target, "resumed.png");

    // The panel must see the restored switch and stop it with the same snapshot semantics.
    let panel = astarot_ui::settings::control_panel_window();
    let windows = [cpui::Window::MAIN, panel];
    ctx.set_windows(panel, &windows);
    step_frames(&mut ctx, &mut target, &mut app, 6);
    stop_all(&mut ctx, &mut target, &mut app);
    ctx.set_windows(cpui::Window::MAIN, &windows);
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_PREVIOUS);
    assert!(!config.read(keys::ENABLE_TRANSLATION));
    config.write(keys::SEND_MESSAGE_TO_VRC, true).unwrap();
    click_access_node(&mut ctx, &mut target, &mut app, &ng::RESTORE_PREVIOUS.to_string());
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_CHANGED);
    assert!(!config.read(keys::ENABLE_TRANSLATION));
    run.shutdown();
}

#[test]
fn emergency_stop_restore_keeps_the_external_mic_route_off_and_explains_why() {
    use astarot_core::config::keys;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let config = run.realtime.config();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    config.write(keys::SEND_MESSAGE_TO_VRC, true).unwrap();
    config.write(keys::ENABLE_TRANSCRIPTION_SEND, true).unwrap();
    step_frames(&mut ctx, &mut target, &mut app, 3);
    stop_all(&mut ctx, &mut target, &mut app);
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_PREVIOUS);
    click_access_node(&mut ctx, &mut target, &mut app, &ng::RESTORE_PREVIOUS.to_string());
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_CONSENT);
    assert!(ng::RESTORE_CONSENT.to_string().contains("同意待ちの経路"));
    assert!(!config.read(keys::ENABLE_TRANSCRIPTION_SEND));
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::RESTORE_CARD.to_string()))));
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "held.png");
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

    app.node_graph_mut().canvas.request_focus_node("in.mic".into());
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(app.node_graph().canvas.roving_focus_id.as_deref(), Some("in.mic"));

    ctx.input.push_key(Key::Right);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.node_graph().canvas.roving_focus_id.as_deref(), Some("asr.mic"));

    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.node_graph().selected_node_id(), Some("asr.mic"));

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
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
    let _ = &target;

    run.shutdown();
}

struct LargeGraphHost {
    mute_requests: usize,
    stops: usize,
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
            io: None,
            width: self.width,
            height: self.height,
        };
        for action in self.view.show(ui, &cx) {
            match action {
                NodeGraphAction::ToggleMute => self.mute_requests += 1,
                NodeGraphAction::StopAll => {
                    self.stops += 1;
                    self.projects.stopping = true;
                }
                _ => {}
            }
        }
    }
}

fn synthetic_50_node_80_edge_project(base: &Project) -> Project {
    let mut p = base.duplicate("50ノード負荷試験".into());
    p.id = 99;
    p.revision = 1;
    // Use variable-height mix including 2-port-row cards (core.caption, core.talk_ai).
    let kinds = [
        "core.mic",
        "core.asr",
        "core.translate",
        "core.glossary",
        "core.tts.voicevox_app",
        "core.rvc",
        "core.talk_ai",
        "core.caption",
        "core.output",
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
            xy: [40 + col * 340, 40 + row * 175],
            settings: BTreeMap::new(),
        });
    }
    let mut edges = Vec::with_capacity(80);
    // 9 valid typed edges per row × 5 rows = 45 intra-row edges.
    // Every edge connects an existing output port to an existing input port of the same PortKind
    // (0:mic -> 1:asr -> 2:translate -> 3:glossary -> 4:tts -> 5:rvc -> 6:talk_ai -> 7:caption & 8:output,
    // plus 3:glossary -> 9:file.srt).
    let row_edges: [(usize, &str, usize, &str); 9] = [
        (0, "audio", 1, "audio"),
        (1, "text", 2, "text"),
        (2, "text", 3, "text"),
        (3, "text", 4, "text"),
        (4, "audio", 5, "audio"),
        (5, "audio", 6, "audio"),
        (6, "text", 7, "text"),
        (6, "audio", 8, "audio"),
        (3, "text", 9, "text"),
    ];
    for row in 0..5 {
        for &(from_col, from_port, to_col, to_port) in &row_edges {
            let a = row * 10 + from_col;
            let b = row * 10 + to_col;
            edges.push(GraphEdge {
                from: [format!("n.{a:02}"), from_port.into()],
                to: [format!("n.{b:02}"), to_port.into()],
                enabled: None,
            });
        }
    }
    // 25 cross-row edges: core.translate (col 2, text out) -> core.caption (col 7, translated in).
    for src_row in 0..5 {
        for dst_row in 0..5 {
            let a = src_row * 10 + 2;
            let b = dst_row * 10 + 7;
            let idx = src_row * 5 + dst_row;
            edges.push(GraphEdge {
                from: [format!("n.{a:02}"), "text".into()],
                to: [format!("n.{b:02}"), "translated".into()],
                enabled: (idx % 5 == 0).then_some(false),
            });
        }
    }
    // 10 cross-row edges: core.asr (col 1, text out) -> core.file.srt (col 9, text in).
    for src_row in 0..5 {
        for offset in 0..2 {
            let dst_row = (src_row + offset) % 5;
            let a = src_row * 10 + 1;
            let b = dst_row * 10 + 9;
            edges.push(GraphEdge {
                from: [format!("n.{a:02}"), "text".into()],
                to: [format!("n.{b:02}"), "text".into()],
                enabled: (offset == 1 && src_row % 2 == 0).then_some(false),
            });
        }
    }
    assert_eq!(nodes.len(), 50);
    assert_eq!(edges.len(), 80);
    p.graph.nodes = nodes;
    p.graph.edges = edges;
    p.graph
        .validate()
        .expect("synthetic 50-node 80-edge graph must have valid typed ports and no cycles");
    let unique_edges: std::collections::BTreeSet<(&str, &str, &str, &str)> = p
        .graph
        .edges
        .iter()
        .map(|e| (e.from[0].as_str(), e.from[1].as_str(), e.to[0].as_str(), e.to[1].as_str()))
        .collect();
    assert_eq!(unique_edges.len(), 80, "all 80 synthetic edges must be unique");
    p
}

#[test]
fn measure_50_node_80_edge_pan_zoom_wiring_animation_and_audio_jitter() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let default = run.realtime.backend().core().default_project();
    let big = synthetic_50_node_80_edge_project(&default);
    let projects = Projects {
        default_deleted: false,
        default: big.clone(),
        active: Some(big.clone()),
        local_stands_in: false,
        saved: vec![big],
        recording: false,
        saving: None,
        file_updates: Vec::new(),
        file_finished: None,
        share_failed: false,
        saving_notice: None,
        warning_ids: Vec::new(),
        incomplete: false,
        epoch: 1,
        problems: Vec::new(),
        file_problems: Vec::new(),
        preview: None,
        prepared: None,
        busy: false,
        stopping: false,
        last_stop: None,
        notice: None,
    };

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

    for (label, w, h, scale, zoom_val, animate, wire_drag) in [
        ("1280x720@1x zoom=1.00 static", 1280.0, 720.0, 1.0, 1.00, false, false),
        ("1280x720@1x zoom=1.00 flowing-anim", 1280.0, 720.0, 1.0, 1.00, true, false),
        ("1280x720@1x zoom=1.00 wire-drag", 1280.0, 720.0, 1.0, 1.00, false, true),
        ("1280x720@1x zoom=0.45 LOD", 1280.0, 720.0, 1.0, 0.45, false, false),
        ("3840x2160@2x zoom=1.00 static", 1920.0, 1080.0, 2.0, 1.00, false, false),
        ("3840x2160@2x zoom=1.00 flowing-anim", 1920.0, 1080.0, 2.0, 1.00, true, false),
        ("3840x2160@2x zoom=0.45 LOD", 1920.0, 1080.0, 2.0, 0.45, false, false),
    ] {
        let theme = SegalTheme::lilac();
        let mut view = NodeGraphView::new();
        let mut vs = GraphViewState::default();
        vs.last_plan_id = 99;
        vs.animate_edges = animate;
        vs.set_viewport(99, SavedViewport { zoom: zoom_val, pan: [20.0, 20.0] });
        view.restore_view_state(vs, &projects);
        let mut host = LargeGraphHost {
            mute_requests: 0,
            stops: 0,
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
        let _ = ctx.frame(&mut target, &mut host);
        let _ = ctx.frame(&mut target, &mut host);

        let base_t = Instant::now();
        let mut samples_ms = Vec::with_capacity(20);
        for i in 0u32..20 {
            ctx.input.time = Some(base_t + Duration::from_millis(u64::from(i) * 80));
            if wire_drag {
                host.view.canvas.preview_wire_override = Some(WireDragState {
                    from_node: "n.00".into(),
                    from_port: "audio".into(),
                    from_dir: PortDirection::Out,
                    port_kind: PortKind::Audio,
                    current_graph: (360.0 + (i as f32) * 24.0, 120.0 + (i as f32) * 14.0),
                });
            } else {
                host.view.canvas.camera.pan_x = 20.0 - (i as f32) * 18.0;
                host.view.canvas.camera.pan_y = 20.0 - (i as f32) * 6.0;
                if i % 5 == 0 {
                    host.view.canvas.camera.zoom = (zoom_val + ((i / 5) as f32 - 1.5) * 0.04).clamp(0.22, 1.80);
                }
            }
            let t0 = Instant::now();
            let _ = ctx.frame(&mut target, &mut host);
            samples_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        samples_ms.sort_by(|a, b| a.total_cmp(b));
        let median = samples_ms[samples_ms.len() / 2];
        let p95 = samples_ms[(samples_ms.len() * 95) / 100];
        eprintln!("BENCH {label}: median={median:.2} ms, p95={p95:.2} ms (LOD_THRESHOLD={LOD_DETAIL_THRESHOLD})");

        if label == "1280x720@1x zoom=0.45 LOD" {
            host.view.canvas.camera.fit_nodes(&host.projects.default.graph.nodes, w, h);
            let _ = ctx.frame(&mut target, &mut host);
            save_offscreen_png(&target, "10-50nodes-80edges-1280x720.png");
        }
    }

    stop_audio.store(true, Ordering::Relaxed);
    let (audio_ticks, max_jitter_us) = audio_handle.join().unwrap();
    eprintln!("BENCH audio_ticker_10ms: ticks={audio_ticks}, max_jitter={:.2} ms", max_jitter_us as f64 / 1000.0);
    assert!(audio_ticks > 0);
    run.shutdown();
}

#[test]
fn preset_only_user_can_use_common_settings_and_stop_on_the_graph() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    let tree = ctx.accessibility();
    let has_stop_all = tree.nodes.iter().any(|(_, n)| {
        n.role() == Role::Button && n.label().is_some_and(|l| l.contains(&flow_text::STOP_ALL.to_string()))
    });
    let has_mute = tree.nodes.iter().any(|(_, n)| {
        n.role() == Role::Button
            && n.label()
                .is_some_and(|l| l.contains(&voice_ui::MUTE_SHORT.to_string()) || l.contains(&voice_ui::TOPBAR_MUTED.to_string()))
    });
    assert!(has_stop_all, "Emergency Stop button must stay visible on graph workspace");
    assert!(has_mute, "Mute button must stay visible on graph workspace");

    click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::RESOURCES.to_string());
    save_offscreen_png(&target, "resources.png");
    let resources = ctx.accessibility();
    assert!(!resources.nodes.iter().any(|(_, n)| n.label() == Some(&voice_ui::MUTE_ROW.to_string())));
    assert!(!resources.nodes.iter().any(|(_, n)| n.label() == Some(&VoiceState::default().stop_name())));
    dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
    click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::SETTINGS.to_string());
    assert!(!app.is_graph_workspace(), "Common settings button switches away from graph");
    assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&flow_text::STOP_ALL.to_string())));
    save_offscreen_png(&target, "settings.png");

    dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
    assert!(app.is_graph_workspace(), "the open workflow's row leads back to the graph");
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

    // Clicking node occluded under right overlay (08 仮想マイク on the far right) pans minimally to reveal it.
    let pan_before_occluded = app.node_graph().canvas.camera.pan_x;
    click_access_node(&mut ctx, &mut target, &mut app, "08 仮想マイク");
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
        .find_map(|(_, n)| (n.role() == Role::Button && n.label()?.contains("08 仮想マイク")).then(|| n.bounds()).flatten())
        .expect("08 output visible");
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

    // 5. Stop confirmation stays in the status bar. Open details on the moved card.
    stop_all(&mut ctx, &mut target, &mut app);
    wait_for_stop(&mut ctx, &mut target, &mut app);
    click_access_node(&mut ctx, &mut target, &mut app, "01 マイク");
    assert!(astarot_ui::node_graph::is_unsaved_plan_id(app.node_graph().current_plan_id()));
    assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&ng::EMERGENCY_STOPPED_INSPECTOR.to_string())),
        "the moved copy is not the stopped workflow");
    click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::DEFAULT_NAME.to_string());
    assert!(astarot_ui::node_graph::is_unsaved_plan_id(app.node_graph().current_plan_id()), "the move is unsaved, so the app asks first");
    click_access_node(&mut ctx, &mut target, &mut app, &ng::leave::discard::SWITCH.to_string());
    assert_eq!(app.node_graph().current_plan_id(), 0);
    click_access_node(&mut ctx, &mut target, &mut app, "01 マイク");
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::EMERGENCY_STOPPED_INSPECTOR);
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
    let theme = SegalTheme::lilac();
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
    for (compact, width, control) in [(false, 398.0, 172.0), (true, 360.0, 152.0)] {
        let layout = astarot_ui::node_graph::inspector::InspectorRowLayout::new(&theme, compact);
        assert_eq!(layout.control_col_width, control);
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut target = offscreen_with_jp_fonts(width, 400.0, 1.0);
        let mut app = MeasureApp { body_size, labels: labels.to_vec(), results: Vec::new() };
        let _ = ctx.frame(&mut target, &mut app);
        let measured: Vec<_> = app.results.iter().map(|(key, _)| *key).collect();
        assert_eq!(measured, labels.each_ref().map(|(key, _)| *key));
        // Drawer and card padding on both sides, a 44px switch and a 12px gap.
        let budget = width - 4.0 * 12.0 - 44.0 - 12.0;
        for (name, px) in &app.results {
            assert!(*px > 0.0 && *px <= budget, "{name} ({px}px) outside toggle budget {budget}px at {width}px");
        }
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

    // No card says that VRChat gets the text while send_to_chatbox is false.
    let tree = ctx.accessibility();
    assert!(
        !tree.nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&ng::sidebar::CHAT.to_string()))),
        "chatbox off must not advertise public chatbox audience"
    );

    run.shutdown();
}

fn click_graph_control(
    ctx: &mut Context,
    target: &mut Offscreen,
    host: &mut LargeGraphHost,
    bounds: cpui::accesskit::Rect,
) {
    let x = ((bounds.x0 + bounds.x1) * 0.5) as f32;
    let y = ((bounds.y0 + bounds.y1) * 0.5) as f32;
    ctx.input.pointer = Some((x, y));
    let _ = ctx.frame(target, host);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(target, host);
    (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
    let _ = ctx.frame(target, host);
    ctx.input.released = false;
    ctx.input.pointer = None;
}

/// Opens a sidebar that larger text folds, with its button, which makes it wide enough for the names.
fn open_sidebar(ctx: &mut Context, target: &mut Offscreen, host: &mut LargeGraphHost) {
    let _ = ctx.frame(target, host);
    let expand = ng::sidebar::EXPAND.to_string();
    let button = ctx.accessibility().nodes.iter().find_map(|(_, n)| (n.label() == Some(&expand)).then(|| n.bounds()).flatten());
    if let Some(button) = button {
        click_graph_control(ctx, target, host, button);
    }
}

fn sidebar_host(run: &TestRealtime) -> LargeGraphHost {
    let default = run.realtime.backend().core().default_project();
    let saved = (1..=100)
        .map(|id| {
            let mut item = default.duplicate(format!("配信中の字幕を日本語と英語で表示するワークフロー {id}"));
            item.id = id;
            item
        })
        .collect();
    let projects = Projects {
        default_deleted: false,
        default,
        active: None,
        local_stands_in: false,
        saved,
        recording: false,
        saving: None,
        file_updates: Vec::new(),
        file_finished: None,
        share_failed: false,
        saving_notice: None,
        warning_ids: Vec::new(),
        incomplete: false,
        epoch: 1,
        problems: Vec::new(),
        file_problems: Vec::new(),
        preview: None,
        prepared: None,
        busy: false,
        stopping: false,
        last_stop: None,
        notice: None,
    };

    LargeGraphHost {
        mute_requests: 0,
        stops: 0,
        theme: SegalTheme::lilac(),
        view: NodeGraphView::new(),
        projects,
        voice: VoiceState::default(),
        width: 1280.,
        height: 720.,
        audience: LiveAudienceSummary {
            active_routes: vec![ng::sidebar::CHAT.to_string(), ng::sidebar::VOICE.to_string()],
            mic_chatbox_live: true,
            virtual_mic_live: true,
            tts_live: true,
            ..Default::default()
        },
    }
}

#[test]
fn the_bottom_bar_io_icons_fit_every_size_and_emit_actions_without_moving_stop() {
    use astarot_ui::feature_switches::{Block, Feature, SwitchView};
    use astarot_ui::io_switch::ChatBlock;
    use astarot_ui::panel::ChatView;
    use cpui::accesskit::Toggled;

    struct BarHost {
        view: NodeGraphView,
        theme: SegalTheme,
        projects: Projects,
        voice: VoiceState,
        audience: LiveAudienceSummary,
        switches: Vec<SwitchView>,
        chat: Option<ChatView<'static>>,
        captions: Option<bool>,
        explained: Option<Feature>,
        width: f32,
        height: f32,
        asked: Vec<NodeGraphAction>,
    }

    impl App for BarHost {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let cx = NodeGraphContext {
                theme: &self.theme,
                projects: &self.projects,
                voice: &self.voice,
                voice_ready: true,
                audience: &self.audience,
                io: Some(BarIo {
                    ready: true,
                    switches: &self.switches,
                    explained: self.explained,
                    switch_refusal: None,
                    chat: self.chat,
                    caption_overlay: self.captions,
                    waiting_for_logs: false,
                    current_page: None,
                }),
                width: self.width,
                height: self.height,
            };
            let actions = self.view.show(ui, &cx);
            self.asked.extend(actions);
        }
    }

    let run = TestRealtime::start();
    for language in ["ja", "en"] {
        let _lang = astarot_i18n::testing::use_language(language);
        let switches: Vec<SwitchView> = Feature::ALL.iter().map(|&feature| SwitchView {
            feature,
            on: feature == Feature::MicInput,
            pending: false,
            starting: false,
            waiting: false,
            block: (feature == Feature::ChatReading).then(|| Block {
                reason: "ocr_models".into(),
                action: Some("ocr_models".into()),
                missing: Vec::new(),
                budget: None,
            }),
            status: None,
            level: None,
        }).collect();
        for (width, scale) in [(1280., 100), (860., 100), (640., 200), (420., 200)] {
            let mut projects = sidebar_host(&run).projects;
            projects.saving = Some(1);
            let theme = SegalTheme::lilac().with_ui_scaling(scale).with_reduced_motion(true);
            let mut host = BarHost {
                view: NodeGraphView::new(),
                theme,
                projects,
                voice: VoiceState::default(),
                audience: LiveAudienceSummary { mic_live: true, ..Default::default() },
                switches: switches.clone(),
                chat: Some(ChatView { on: Ok(true), asked: None, refusal: None }),
                captions: Some(false),
                explained: None,
                width,
                height: 600.,
                asked: Vec::new(),
            };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = offscreen_with_jp_fonts(width, host.height, 1.);
            for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
            let tree = ctx.accessibility();
            let bounds_of = |label: &str| tree.nodes.iter()
                .find_map(|(_, n)| (n.role() == Role::Button && n.label() == Some(label)).then(|| n.bounds()).flatten());
            let bell = bounds_of(&ng::NOTIFICATIONS.to_string()).expect("bell");
            let mute = bounds_of(&voice_ui::MUTE_ROW.to_string()).expect("mute");
            let stop = bounds_of(&flow_text::STOP_ALL.to_string()).expect("stop");
            assert_eq!(stop.x1, f64::from(width), "{language} {width} {scale}");
            assert!(bell.x1 <= mute.x0 && mute.x1 <= stop.x0, "{language} {width} {scale}");
            // Every button in the bottom bar stays to the left of the bell and does not overlap.
            let bar_buttons: Vec<_> = tree.nodes.iter()
                .filter_map(|(_, n)| {
                    if n.role() != Role::Button { return None; }
                    let r = n.bounds()?;
                    (r.y0 >= stop.y0 - 2. && r.x1 <= bell.x0 + 0.5).then_some(r)
                })
                .collect();
            assert!(!bar_buttons.is_empty(), "{language} {width} {scale}: no IO buttons in bar");
            for pair in bar_buttons.windows(2) {
                assert!(pair[0].x1 <= pair[1].x0 + 0.5, "{language} {width} {scale}: overlap {pair:?}");
            }
            let click = |ctx: &mut Context, target: &mut Offscreen, host: &mut BarHost, r: cpui::accesskit::Rect| {
                let (x, y) = (((r.x0 + r.x1) * 0.5) as f32, ((r.y0 + r.y1) * 0.5) as f32);
                ctx.input.pointer = Some((x, y));
                let _ = ctx.frame(target, host);
                (ctx.input.pressed, ctx.input.down) = (true, true);
                let _ = ctx.frame(target, host);
                (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
                let _ = ctx.frame(target, host);
                ctx.input.released = false;
                ctx.input.pointer = None;
                for _ in 0..3 { let _ = ctx.frame(target, host); }
            };
            if width >= 860. {
                let mic = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(&Feature::MicInput.label().to_string())).unwrap().1.clone();
                assert_eq!(mic.toggled(), Some(Toggled::True));
                let files_rect = bounds_of(&flow_text::STOP_FILES.to_string()).expect("files icon");
                let captions_rect = bounds_of(&ng::stage2::KIND_CAPTION_OVERLAY.to_string()).expect("captions icon");
                for (r, expected) in [
                    (captions_rect, NodeGraphAction::ToggleCaptionOverlay),
                    (files_rect, NodeGraphAction::OpenFiles),
                ] {
                    click(&mut ctx, &mut target, &mut host, r);
                    assert!(host.asked.contains(&expected), "{language}: expected {expected:?}, got {:?}", host.asked);
                    host.asked.clear();
                }
                // Chatbox blocked on node consent shows reason and "Open in graph" link.
                host.chat = Some(ChatView { on: Err(ChatBlock::Node), asked: None, refusal: None });
                for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
                let chat_rect = bounds_of(&ng::stage2::KIND_VRCHAT_CHAT.to_string()).expect("chat icon");
                click(&mut ctx, &mut target, &mut host, chat_rect);
                assert!(!host.asked.contains(&NodeGraphAction::ToggleChat));
                let tree = ctx.accessibility();
                assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some(&flow_text::OPEN_IN_GRAPH.to_string())), "{language}: missing open-in-graph link");
            } else if width <= 420. {
                // Narrow bar keeps active Mic visible and puts overflow behind "+N".
                assert!(bounds_of(&Feature::MicInput.label().to_string()).is_some(), "{language} {width} {scale}: active mic stays visible");
                assert!(bounds_of(&ng::lights::MORE.to_string()).is_some(), "{language} {width} {scale}: overflow button missing");
            } else {
                // At 640px 200%, all 9 icons fit without needing overflow.
                assert!(bounds_of(&Feature::MicInput.label().to_string()).is_some(), "{language} {width} {scale}: active mic visible");
                assert!(bounds_of(&flow_text::STOP_FILES.to_string()).is_some(), "{language} {width} {scale}: files icon visible");
            }
        }
    }
    run.shutdown();
}

#[test]
fn the_status_bar_lights_what_is_live_and_keeps_its_controls_in_place() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    for (width, scale) in [(1280., 100), (1280., 200), (860., 100), (860., 200), (640., 100), (640., 200)] {
        let mut host = sidebar_host(&run);
        host.width = width;
        host.theme = SegalTheme::lilac().with_ui_scaling(scale);
        let mut ctx = Context::new(host.theme.to_cpui_theme());
        let mut target = offscreen_with_jp_fonts(width, host.height, 1.);
        let mut baseline = None;
        for state in ["idle", "live", "capturing", "recording", "failed", "mixed", "muted", "confirming", "faulted", "idle"] {
            let requested = matches!(state, "muted" | "confirming" | "faulted");
            let phase = if requested { state } else { "open" };
            host.voice.apply_route(&json!({"phase": phase, "requested_muted": requested, "managed": true}));
            host.voice.apply_status(&json!({"active": state == "live", "queued": 0}));
            host.audience = LiveAudienceSummary::default();
            if matches!(state, "live" | "mixed") {
                host.audience.manual_chat_live = true;
                host.audience.virtual_mic_live = true;
                host.audience.local_speaker_live = true;
                host.audience.captions_live = true;
                host.audience.recording_files = Some(7);
            }
            host.audience.mic_live = matches!(state, "capturing" | "recording" | "mixed");
            host.audience.recording_phrase = state == "recording";
            host.projects.last_stop = matches!(state, "failed" | "mixed").then_some((1, false));
            for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
            let tree = ctx.accessibility();
            let has = |text: &str| tree.nodes.iter().any(|(_, n)| [n.label(), n.value()].contains(&Some(text)));
            let bounds = |key: astarot_i18n::Key| tree.nodes.iter()
                .find_map(|(_, n)| (n.label()? == key.to_string()).then(|| n.bounds()).flatten())
                .unwrap_or_else(|| panic!("missing {key} at {width} {scale} {state}"));
            let bell = if has(&ng::UNREAD_NOTIFICATIONS.to_string()) { ng::UNREAD_NOTIFICATIONS } else { ng::NOTIFICATIONS };
            let controls = [bounds(bell), bounds(voice_ui::MUTE_ROW), bounds(flow_text::STOP_ALL)];
            // What only changes the view of the graph stands on the canvas, above the bar.
            assert!(!tree.nodes.iter().any(|(_, n)| n.role() == Role::Slider));
            assert!(view_tool_bounds(&ctx).iter().all(|tool| tool.y1 <= controls[2].y0));
            let mut buttons = tree.nodes.iter().filter(|(_, n)| n.label() == Some(&voice_ui::MUTE_ROW.to_string()));
            let mute = &buttons.next().unwrap().1;
            assert!(buttons.next().is_none());
            assert_eq!(mute.toggled(), Some(cpui::accesskit::Toggled::from(requested)));
            assert_eq!(mute.is_disabled(), host.voice.resume_blocked());
            assert!(mute.description().unwrap().contains(&host.voice.mute_scope().to_string()));
            assert!(!has(&host.voice.stop_name()));
            assert_eq!(controls[1].y0, controls[2].y0);
            assert!(controls.windows(2).all(|pair| pair[0].x1 <= pair[1].x0));
            eprintln!("bar {width} {scale} {state} {controls:?}");
            assert_eq!(controls.last().unwrap().x1, f64::from(width));
            assert_eq!(baseline.get_or_insert(controls), &controls);
            // Left of them stands one state of the app, or nothing.
            let expected: Vec<_> = match state {
                "recording" => vec![flow_text::RECORDING_NOW.to_string()],
                "failed" | "mixed" => vec![ng::sidebar::UNCONFIRMED.to_string()],
                _ => Vec::new(),
            };
            let (mut said, mut edge) = (Vec::new(), 0.);
            for (_, node) in &tree.nodes {
                let Some(rect) = node.bounds().filter(|rect| rect.y0 >= controls[2].y0) else { continue };
                if matches!(node.role(), Role::Status | Role::Alert) {
                    // One beside the other, and none under the bell.
                    assert!(rect.x0 >= edge && rect.x1 <= controls[0].x0, "{width} {scale} {state}: {node:?}");
                    edge = rect.x1;
                    said.extend(node.label().map(str::to_owned));
                }
            }
            assert_eq!(said, expected, "{width} {scale} {state}");
        }
    }
    run.shutdown();
}

#[test]
fn graph_feedback_settles_after_interruptions_and_skips_motion_when_reduced() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut settled = Vec::new();
    for reduced in [false, true] {
        let mut host = sidebar_host(&run);
        host.projects.saved.truncate(3);
        host.audience = LiveAudienceSummary::default();
        host.theme = host.theme.with_reduced_motion(reduced);
        let mut ctx = Context::new(host.theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
        let start = Instant::now();
        let mut frame = |host: &mut LargeGraphHost, ms, pointer| {
            ctx.input.pointer = pointer;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let output = ctx.frame(&mut target, host);
            // Compare the window on the first reduced frame and at rest.
            let snap = target.snapshot();
            let pixels = snap.pixels.clone();
            if !reduced && matches!(ms, 380 | 580 | 790) {
                settled.push(pixels.clone());
            }
            if reduced && let Some(index) = [220, 420, 590].iter().position(|&time| ms == time) {
                let differs = pixels.iter().zip(&settled[index]).position(|(now, then)| now != then)
                    .map(|at| (at % snap.width as usize, at / snap.width as usize));
                assert_eq!(differs, None, "did not snap at {ms} ms");
            }
            output
        };
        let mic = "in.mic";
        assert!(!frame(&mut host, 0, None).repaint);
        let node = host.projects.default.graph.nodes.iter().find(|n| n.id == mic).unwrap();
        let (x, y) = host.view.canvas.camera.graph_to_local(node.xy[0] as f32 + 80., node.xy[1] as f32 + 30.);
        let viewport = host.view.canvas.viewport;
        let over = Some((viewport.x + x, viewport.y + y));
        assert_eq!(frame(&mut host, 10, over).repaint, !reduced);
        frame(&mut host, 40, over);
        frame(&mut host, 50, None);
        for ms in [90, 130, 170] {
            frame(&mut host, ms, None);
        }
        assert!(!frame(&mut host, 210, None).repaint);

        host.view.selected_node = Some(mic.into());
        assert_eq!(frame(&mut host, 220, None).repaint, !reduced);
        for ms in [260, 300, 340] {
            frame(&mut host, ms, None);
        }
        assert!(!frame(&mut host, 380, None).repaint);

        let graph = &host.projects.default.graph;
        let enabled = graph.node_is_enabled_in_graph(mic);
        for (ms, on) in [(390, !enabled), (400, enabled), (420, !enabled)] {
            host.projects.default.graph.set_node_enabled(mic, on).unwrap();
            assert_eq!(frame(&mut host, ms, None).repaint, !reduced, "toggle at {ms} ms");
        }
        for ms in [460, 500, 540] {
            frame(&mut host, ms, None);
        }
        assert!(!frame(&mut host, 580, None).repaint);

        // Keep the card selection unchanged so only the keyed list rows transition.
        host.projects.saved[0].graph = host.projects.default.graph.clone();
        // Keep the ItemList that measured the previous selection.
        host.view.restore_view_state(GraphViewState { last_plan_id: 1, ..Default::default() }, &host.projects);
        host.view.selected_node = Some(mic.into());
        assert_eq!(frame(&mut host, 590, None).repaint, !reduced);
        for ms in [630, 670, 710, 750] {
            frame(&mut host, ms, None);
        }
        let idle = frame(&mut host, 790, None);
        assert!(!idle.repaint && idle.wake.is_none());
    }
    run.shutdown();
}

#[test]
fn an_ended_core_does_not_keep_the_graph_redrawing() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);

    run.realtime.shutdown();
    let deadline = Instant::now() + TIMEOUT;
    while run.realtime.link().exit_code().is_none() {
        assert!(Instant::now() < deadline, "the link did not hear the core's end");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Half a second of frames first: the notice of the end slides in.
    let mut now = Instant::now();
    let mut idle = ctx.frame(&mut target, &mut app);
    for _ in 0..30 {
        now += Duration::from_millis(16);
        ctx.input.time = Some(now);
        idle = ctx.frame(&mut target, &mut app);
    }
    let wait = idle.wake.map(|at| at.saturating_duration_since(now));
    assert!(
        !idle.repaint && wait.is_none_or(|wait| wait >= Duration::from_millis(500)),
        "nothing changes after the core ended, but the next frame is due in {wait:?} (at once: {})",
        idle.repaint,
    );
}

#[test]
fn sidebar_keeps_live_status_and_stop_outside_a_hundred_workflows() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    let two_routes = host.audience.clone();
    for (w, h, scale, failed, shot) in [
        (1280., 720., 100, false, "sidebar-live"),
        (860., 640., 100, true, "sidebar-failed"),
        (640., 560., 100, false, "sidebar-rail"),
        (640., 740., 200, false, "rail-scale200"),
        (1280., 720., 200, false, "sidebar-scale200"),
        (1280., 720., 200, false, "search-scale200"),
        (860., 320., 100, false, "low-panel"),
        (640., 320., 100, false, "low-rail"),
        (1280., 720., 200, false, "four-scale200"),
        (860., 250., 100, true, "short-search"),
        (860., 300., 200, true, "low-recording"),
    ] {
        // Start each viewport with its own selection and scroll state. Keep the
        // editable workflow's footer in the short-window and saved search cases.
        host.audience = two_routes.clone();
        host.stops = 0;
        host.mute_requests = 0;
        host.projects.stopping = false;
        host.view = NodeGraphView::new();
        if h <= 320. || shot == "search-scale200" {
            host.view.restore_view_state(
                GraphViewState { last_plan_id: 100, ..Default::default() },
                &host.projects,
            );
        }
        if h <= 320. || shot == "four-scale200" {
            host.audience.active_routes = [
                ng::sidebar::CHAT,
                ng::sidebar::VOICE,
                ng::sidebar::CAPTIONS,
                ng::sidebar::SPEAKER,
            ]
            .map(|key| key.to_string())
            .to_vec();
            host.audience.recording_files = failed.then_some(7);
            host.audience.local_speaker_live = true;
            host.audience.listening_live = true;
        }
        let search = h <= 320. || matches!(shot, "four-scale200" | "search-scale200");
        if search {
            host.view.drawer = DetailDrawer::Search;
        }
        host.width = w;
        host.height = h;
        host.theme = SegalTheme::lilac().with_ui_scaling(scale);
        host.projects.last_stop = failed.then_some((1, false));
        let short_search = matches!(shot, "short-search" | "low-recording");
        host.projects.notice = short_search.then_some(flow_text::STOP_FAILED);
        host.voice.apply_status(&json!({"active": short_search}));
        let mut ctx = Context::new(host.theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(w, h, 1.);
        if matches!(shot, "sidebar-scale200" | "four-scale200" | "search-scale200") {
            open_sidebar(&mut ctx, &mut target, &mut host);
        }
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        save_offscreen_png(&target, &format!("{shot}.png"));
        let tree = ctx.accessibility();
        let stop = tree.nodes.iter().find(|(_, n)| n.label() == Some(&flow_text::STOP_ALL.to_string())).unwrap().1.clone();
        assert_eq!(stop.description(), Some(ng::STOP_SCOPE.to_string().as_str()));
        let b = stop.bounds().unwrap();
        if shot == "sidebar-live" {
            let mut now = std::time::Instant::now();
            ctx.input.pointer = Some((b.x0 as f32 + 22., b.y0 as f32 + 22.));
            for _ in 0..8 {
                now += std::time::Duration::from_millis(50);
                ctx.input.time = Some(now);
                let _ = ctx.frame(&mut target, &mut host);
            }
            let tip = format!("{}\n{}", flow_text::STOP_ALL, ng::STOP_SCOPE);
            assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(&tip)));
            assert_eq!(host.stops, 0);
            save_offscreen_png(&target, "stop-hint-100.png");
            ctx.input.pointer = None;
            ctx.input.time = None;
        }
        let side = if scale > 100 { 38. } else { 32. };
        assert_eq!((b.width(), b.height()), (side, side), "{shot}");
        assert!(b.x1 >= w as f64 - 1. && b.y1 >= h as f64 - 5., "{shot} {b:?}");
        for label in [flow_text::STOP_ALL, ng::SEARCH_LIST] {
            let bounds = tree
                .nodes
                .iter()
                .find_map(|(_, n)| (n.label()? == label.to_string()).then(|| n.bounds()).flatten())
                .unwrap_or_else(|| panic!("{shot} missing {label}"));
            assert!(
                bounds.x0 >= 0. && bounds.x1 <= w as f64 && bounds.y0 >= 0. && bounds.y1 <= h as f64,
                "{shot} {label} {bounds:?}"
            );
        }
        let button = |name: &str| {
            tree.nodes
                .iter()
                .find_map(|(_, n)| {
                    (n.role() == Role::Button && n.label()?.starts_with(name))
                        .then(|| n.bounds())
                        .flatten()
                })
                .unwrap()
        };
        if short_search {
            let panel = host.view.metrics.panel_rect.expect("search must fit above the footer");
            let field = tree.nodes.iter().find_map(|(_, node)| {
                (node.role() == Role::TextInput && node.label()? == ng::SEARCH_LIST.to_string())
                    .then(|| node.bounds()).flatten()
            }).expect("short-window search field");
            let mute = tree.nodes.iter().find_map(|(_, node)| {
                (node.label()? == voice_ui::MUTE_ROW.to_string()).then(|| node.bounds()).flatten()
            }).expect("output mute in the footer during search");
            assert!(mute.x0 >= 0. && mute.x1 <= w as f64 && mute.y0 >= f64::from(panel.y + panel.h)
                && mute.y1 <= h as f64, "{mute:?} {panel:?}");
            assert!(!tree.nodes.iter().any(|(_, n)| n.label() == Some(&host.voice.stop_name())));
            let first = button("01  ");
            eprintln!("short search {panel:?} {field:?} {first:?}");
            assert!(field.y0 >= panel.y as f64 && field.y1 <= first.y0);
            assert_eq!(first.height(), if scale == 200 { 100. } else { 54. });
            assert!(first.y1 <= (panel.y + panel.h) as f64);
            let stop = button(&flow_text::STOP_ALL.to_string());
            assert_eq!(stop.height(), if scale == 200 { 38. } else { 32. });
            assert!(mute.x1 <= stop.x0);
            click_graph_control(&mut ctx, &mut target, &mut host, mute);
            assert_eq!(host.mute_requests, 1);
            assert_eq!(host.stops, 0);
            assert!(matches!(host.view.drawer, DetailDrawer::Search));
            let mut warnings = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Alert
                && n.label() == Some(&ng::sidebar::UNCONFIRMED.to_string()));
            let warning = &warnings.next().expect("stop failure in the footer").1;
            assert!(warnings.next().is_none());
            assert_eq!(warning.description(), Some(flow_text::STOP_FAILED.to_string().as_str()));
            let bounds = warning.bounds().unwrap();
            assert!(bounds.x0 >= 0. && bounds.x1 <= stop.x0 && bounds.y0 >= f64::from(panel.y + panel.h)
                && bounds.y1 <= h as f64, "{bounds:?} {panel:?}");
            click_graph_control(&mut ctx, &mut target, &mut host, stop);
            assert_eq!(host.stops, 1);
            click_graph_control(&mut ctx, &mut target, &mut host, stop);
            assert_eq!(host.stops, 1, "a second click while stopping must not send another request");
            host.projects.last_stop = Some((2, false));
            host.projects.stopping = false;
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            if focused_label(&ctx) != flow_text::STOP_ALL.to_string() {
                for _ in 0..120 {
                    ctx.input.push_key(Key::Tab);
                    let _ = ctx.frame(&mut target, &mut host);
                    if focused_label(&ctx) == flow_text::STOP_ALL.to_string() {
                        break;
                    }
                }
            }
            assert_eq!(focused_label(&ctx), flow_text::STOP_ALL.to_string());
            ctx.input.push_key(Key::Enter);
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.stops, 2);
            continue;
        }
        // One above the other in one column, with the list open as in the rail, and above the
        // bottom bar.
        let pages = [ng::sidebar::LOG, ng::sidebar::MODELS, PageId::Hotkeys.label(), ng::sidebar::RESOURCES, ng::sidebar::SETTINGS].map(|key| button(&key.to_string()));
        assert!(pages[0].y1 < pages[1].y0);
        for pair in pages[1..].windows(2) {
            assert_eq!((pair[0].x0, pair[0].x1), (pair[1].x0, pair[1].x1), "{shot}");
            assert_eq!(pair[1].y0 - pair[0].y1, 4., "{shot}");
        }
        assert!(pages.iter().all(|page| page.width() >= 32. && page.height() >= 32.), "{shot}: {pages:?}");
        assert!(pages[4].y1 <= f64::from(h) - 40., "{shot} {pages:?}");
        let pages_top = pages[0].y0;
        if matches!(shot, "sidebar-scale200" | "four-scale200") {
            assert_eq!(host.view.current_plan_id(), 0);
            let visible = tree
                .nodes
                .iter()
                .filter(|(_, n)| {
                    n.label()
                        .is_some_and(|l| l.contains("ワークフロー") && l.contains(" / 101  ") && l.contains("ノード"))
                        && n.bounds()
                            .is_some_and(|b| b.y0 >= 0. && b.y1 <= pages_top && b.height() == 88.)
                })
                .count();
            // Five pinned buttons leave three complete 88 px rows, including the default.
            assert_eq!(visible, 3, "{shot}");
            let first = button("1 / 101  ");
            let second = button("2 / 101  ");
            assert_eq!(second.y0 - first.y0, 88.);
            let switch = tree.nodes.iter().find_map(|(_, n)| {
                (n.role() != Role::Button && n.label()?.ends_with("ワークフロー 1")).then(|| n.bounds()).flatten()
            }).expect("second workflow switch");
            assert!(switch.x0 >= second.x1 && switch.y0 >= second.y0 && switch.y1 <= second.y1);
            let graph = &host.view.metrics;
            assert!(graph.canvas_w >= w * 0.5 && graph.canvas_h > 0. && switch.x1 <= (w - graph.canvas_w) as f64);
            // Use the row painter and the same Japanese fonts, not the unabridged AccessKit label.
            struct TitleProbe(f32, String, String);
            impl App for TitleProbe {
                fn ui(&mut self, ui: &mut Ui<'_>) {
                    ui.canvas(self.0, 88.).paint(|p| {
                        self.2 = segal_cpui::item_list::item_title(p, 2., &self.1, "");
                    });
                }
            }
            // The mark and its gap take 22 px more than the inset of a row without a mark.
            let mut probe = TitleProbe(second.width() as f32 - 22., host.projects.saved[0].name.clone(), String::new());
            let mut probe_ctx = Context::new(host.theme.to_cpui_theme());
            let mut surface = offscreen_with_jp_fonts(400., 88., 1.);
            for _ in 0..3 { let _ = probe_ctx.frame(&mut surface, &mut probe); }
            assert_eq!(probe.2.replace('…', "").chars().count(), 14, "{shot}: {:?} {second:?}", probe.2);
        }
        if shot == "search-scale200" {
            let last = button("101 / 101  ");
            let toggle = tree.nodes.iter().find_map(|(_,n)| (n.label()?.ends_with("ワークフロー 100") && n.role()!=Role::Button).then(||n.bounds()).flatten()).unwrap();
            assert!(last.y0 >= 0. && toggle.y0 >= last.y0 && toggle.y1 <= last.y1 && last.y1 <= pages_top, "{last:?} {toggle:?}");
        }
        if search {
            assert!(host.view.metrics.drawer_open);
            let panel = host.view.metrics.panel_rect.unwrap();
            let stop = button(&flow_text::STOP_ALL.to_string());
            assert!(stop.y0 >= f64::from(panel.y + panel.h), "{shot}: {stop:?}, {panel:?}");
            let field = tree.nodes.iter().find_map(|(_, n)| {
                (n.role() == Role::TextInput && n.label()? == ng::SEARCH_LIST.to_string())
                    .then(|| n.bounds()).flatten()
            }).expect("search field");
            assert!(field.x0 >= panel.x as f64 && field.x1 <= (panel.x + panel.w) as f64);
            assert!(field.width() >= 24. && field.height() >= 24.);
            let first = button("01  ");
            assert!(field.y0 >= panel.y as f64 && field.y1 <= first.y0, "{shot} {field:?}");
            assert!(first.y1 <= (panel.y + panel.h) as f64, "{shot} {first:?}");
            assert_eq!(first.height(), if scale == 200 { 100. } else { 46. }, "{shot}");
            click_graph_control(&mut ctx, &mut target, &mut host, field);
            assert_eq!(focused_label(&ctx), ng::SEARCH_LIST.to_string());
            ctx.input.push_key(Key::Down);
            let _ = ctx.frame(&mut target, &mut host);
            let _ = ctx.frame(&mut target, &mut host);
            let second = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
                (n.role() == Role::Button && n.label()?.starts_with("02  ")).then(|| n.bounds()).flatten()
            }).unwrap();
            assert!(second.y0 >= field.y1 && second.y1 <= (panel.y + panel.h) as f64, "{shot} {second:?}");
            ctx.input.text = "翻訳".into();
            let _ = ctx.frame(&mut target, &mut host);
            ctx.input.text.clear();
            let _ = ctx.frame(&mut target, &mut host);
            assert!(ctx.accessibility().nodes.iter().any(|(_, n)| {
                n.role() == Role::TextInput && n.value() == Some("翻訳")
            }));
            save_offscreen_png(&target, &format!("{shot}-typed.png"));
            ctx.input.push_key(Key::Escape);
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.view.drawer, DetailDrawer::Closed);
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(focused_label(&ctx), ng::SEARCH_LIST.to_string());
        }
        if shot == "sidebar-scale200" {
            host.view.create_workflow_from_template("配信用の字幕".into(), WorkflowTemplate::CaptionOnly, &host.projects);
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            let tree = ctx.accessibility();
            let selected = tree.nodes.iter().find_map(|(_, n)| {
                let label = n.label()?;
                (label.starts_with("102 / 102  配信用の字幕") && label.contains(&ng::sidebar::SELECTED.to_string()))
                    .then(|| n.bounds()).flatten()
            }).expect("new workflow in the viewport");
            assert!(selected.y0 >= 0. && selected.y1 <= pages_top, "{selected:?}");
            save_offscreen_png(&target, "draft-102.png");
            host.view.create_workflow_from_template("二つ目の字幕".into(), WorkflowTemplate::CaptionOnly, &host.projects);
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            assert!(ctx.accessibility().nodes.iter().any(|(_, n)| {
                n.label().is_some_and(|s| s.starts_with("102 / 102  二つ目の字幕"))
                    && n.bounds().is_some_and(|b| b.y0 >= 0. && b.y1 <= pages_top)
            }));
        }
        if shot == "sidebar-live" {
            // Tab past the two full-screen buttons above the workflows.
            for _ in 0..8 {
                ctx.input.push_key(Key::Tab);
                let _ = ctx.frame(&mut target, &mut host);
                if focused_label(&ctx).contains(&ng::sidebar::DEFAULT_NAME.to_string()) {
                    break;
                }
            }
            for id in 1..=100 {
                ctx.input.push_key(Key::Down);
                for _ in 0..3 {
                    let _ = ctx.frame(&mut target, &mut host);
                }
                assert_eq!(host.view.current_plan_id(), id - 1);
                assert!(
                    focused_label(&ctx).starts_with(&format!("{} / 101  配信中の字幕を日本語と英語で表示するワークフロー {id}  {} ノード ・ オフ", id + 1, host.projects.saved[id as usize - 1].graph.nodes.len())),
                    "{id} {}",
                    focused_label(&ctx)
                );
                ctx.input.push_key(Key::Enter);
                for _ in 0..2 {
                    let _ = ctx.frame(&mut target, &mut host);
                }
                assert_eq!(host.view.current_plan_id(), id);
                let tree = ctx.accessibility();
                let selected = tree
                    .nodes
                    .iter()
                    .filter(|(_, n)| {
                        n.label()
                            .is_some_and(|l| l.ends_with(&ng::sidebar::SELECTED.to_string()))
                    })
                    .collect::<Vec<_>>();
                assert_eq!(selected.len(), 1);
                let bounds = selected[0].1.bounds().unwrap();
                assert!(bounds.y0 >= 0. && bounds.y1 <= pages_top, "{id} {bounds:?}");
            }
            save_offscreen_png(&target, "last.png");
            ctx.input.shift = true;
            ctx.input.push_key(Key::F10);
            for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
            ctx.input.shift = false;
            let items: Vec<_> = ctx.accessibility().nodes.into_iter().filter(|(_,n)| n.role() == Role::MenuItem).collect();
            assert_eq!(items.len(),5);
            assert!(items.iter().all(|(_,n)| n.bounds().is_some_and(|r|r.y0>=0. && r.y1<=h as f64 && r.x1<=w as f64)));
            save_offscreen_png(&target,"menu-bottom100.png");
            ctx.input.push_key(Key::Escape);
            for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
            assert!(focused_label(&ctx).starts_with("101 / 101"));
        }
        if failed {
            assert!(
                tree.nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some(&ng::sidebar::UNCONFIRMED.to_string()))
            );
        }
    }
    run.shutdown();
}

#[test]
fn sidebar_asks_before_replacing_an_unsaved_workflow_and_recovers_a_broken_one_without_applying() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let saved = core
        .save_project(core.default_project().duplicate("会話用".into()))
        .unwrap();
    let bad = run._dir.path().join("991.astarot-graph.json");
    std::fs::write(&bad, b"{").unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    save_offscreen_png(&target, "sidebar-broken.png");
    assert!(
        ctx.accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label().is_some_and(|s| s.contains("991")))
    );
    click_access_node(&mut ctx, &mut target, &mut app, "会話用");
    assert_eq!(app.node_graph().current_plan_id(), saved.id);
    assert_eq!(std::fs::read(&bad).unwrap(), b"{");
    std::fs::remove_file(&bad).unwrap();
    click_access_node(
        &mut ctx,
        &mut target,
        &mut app,
        &ng::sidebar::RETRY.to_string(),
    );
    assert!(
        !ctx.accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label().is_some_and(|s| s.contains("991")))
    );

    click_access_node(
        &mut ctx,
        &mut target,
        &mut app,
        &ng::stage2::NEW_WORKFLOW.to_string(),
    );
    for (input, message) in [
        ("  ", ng::sidebar::MISSING),
        ("会話用", ng::sidebar::DUPLICATE),
    ] {
        app.node_graph_mut().template_dialog.name = input.into();
        step_frames(&mut ctx, &mut target, &mut app, 3);
        assert!(
            ctx.accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some(&message.to_string()))
        );
        assert_eq!(app.node_graph().current_plan_id(), saved.id);
    }
    app.node_graph_mut().template_dialog.name = "字幕用".into();
    step_frames(&mut ctx, &mut target, &mut app, 3);
    click_template_create(&mut ctx, &mut target, &mut app);
    let new = app.node_graph().current_plan_id();
    assert!(astarot_ui::node_graph::is_unsaved_plan_id(new));
    let question = astarot_i18n::tr!(ng::leave::TITLE_NEW, name = "字幕用").to_string();
    let asked = |ctx: &Context| ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(&question));
    click_access_node(&mut ctx, &mut target, &mut app, "会話用");
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert!(asked(&ctx));
    assert_eq!(app.node_graph().current_plan_id(), new);
    click_access_node(&mut ctx, &mut target, &mut app, &ng::leave::STAY.to_string());
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(!asked(&ctx));
    assert_eq!(app.node_graph().current_plan_id(), new);
    let mut narrow = offscreen_with_jp_fonts(640., 560., 1.);
    step_frames(&mut ctx, &mut narrow, &mut app, 4);
    click_access_node(
        &mut ctx,
        &mut narrow,
        &mut app,
        &ng::sidebar::WORKFLOWS.to_string(),
    );
    save_offscreen_png(&narrow, "sidebar-list-640.png");
    ctx.input.push_key(Key::Up);
    step_frames(&mut ctx, &mut narrow, &mut app, 3);
    assert_eq!(app.node_graph().current_plan_id(), new);
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut narrow, &mut app, 4);
    assert!(asked(&ctx), "the list of a narrow window asks as well");
    assert_eq!(app.node_graph().current_plan_id(), new);
    save_offscreen_png(&narrow, "sidebar-leave-640.png");
    click_access_node(&mut ctx, &mut narrow, &mut app, &ng::leave::discard::SWITCH.to_string());
    step_frames(&mut ctx, &mut narrow, &mut app, 3);
    assert_eq!(app.node_graph().current_plan_id(), saved.id);
    assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.label().is_some_and(|s| s.contains("字幕用"))), "nothing keeps the discarded workflow");
    assert!(core.active_project().is_none());
    assert_eq!(core.saved_projects().len(), 1);
    assert!(!core.active_features().contains(&true));
    run.shutdown();
}

#[cfg(unix)]
#[test]
fn sidebar_distinguishes_directory_errors_from_empty_and_keeps_unsaved_edits() {
    use astarot_ui::io_flow::IoFlow;
    use std::os::unix::fs::PermissionsExt;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let dir = run._dir.path();
    let mode = |bits| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(bits)).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    let has = |ctx: &Context, label: &str| {
        ctx.accessibility()
            .nodes
            .iter()
            .any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(label)))
    };
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(has(&ctx, &ng::sidebar::EMPTY.to_string()));
    save_offscreen_png(&target, "normal.png");
    let saved = core
        .save_project(core.default_project().duplicate("配信用".into()))
        .unwrap();
    let mut flow = IoFlow::new();
    let mut app = run.build_app();
    mode(0o100);
    if std::fs::read_dir(dir).is_ok() {
        mode(0o700);
        eprintln!("permission checks require an unprivileged user");
        run.shutdown();
        return;
    }
    let inaccessible = flow.projects(&run.realtime, true);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    mode(0o700);
    save_offscreen_png(&target, "unreadable.png");
    assert!(inaccessible.saved.is_empty() && !inaccessible.problems.is_empty());
    assert!(has(&ctx, &ng::sidebar::UNREADABLE.to_string()));
    assert!(!has(&ctx, &ng::sidebar::EMPTY.to_string()));
    let recovered = flow.projects(&run.realtime, true);
    assert!(recovered.problems.is_empty());
    assert_eq!(recovered.saved, [saved]);
    click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::RETRY.to_string());
    assert!(has(&ctx, "配信用"));
    click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::NEW_WORKFLOW.to_string());
    app.node_graph_mut().template_dialog.name = "保存前".into();
    step_frames(&mut ctx, &mut target, &mut app, 3);
    click_template_create(&mut ctx, &mut target, &mut app);
    let draft = app.node_graph().current_plan_id();
    assert!(astarot_ui::node_graph::is_unsaved_plan_id(draft));
    mode(0o500);
    click_access_node(&mut ctx, &mut target, &mut app, &flow_text::SAVE_PLAN.to_string());
    mode(0o700);
    save_offscreen_png(&target, "save-failed.png");
    assert_eq!(core.saved_projects().len(), 1);
    assert_eq!(app.node_graph().current_plan_id(), draft);
    assert!(has(&ctx, &format!("保存前  {} · ", ng::STATE_DRAFT)));
    assert!(has(&ctx, &ng::sidebar::SAVE_FAILED.to_string()));
    run.shutdown();
}

fn focused_label(ctx: &Context) -> String {
    let tree = ctx.accessibility();
    tree.nodes
        .iter()
        .find_map(|(id, n)| (*id == tree.focus).then(|| n.label()).flatten())
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn rail_icons_have_names_and_return_focus_after_navigation() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(640., 740., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let tree = ctx.accessibility();
    for key in [
        ng::stage2::ADD_NODE,
        ng::SEARCH_LIST,
        ng::UNDO,
        ng::REDO,
        ng::ZOOM_IN,
        ng::ZOOM_OUT,
        ng::NOTIFICATIONS,
        ng::FIT_VIEW,
        ng::sidebar::SETTINGS,
        flow_text::STOP_ALL,
    ] {
        assert!(
            tree.nodes.iter().any(|(_, n)| n.role() == Role::Button
                && n.label() == Some(&key.to_string())
                && n.bounds()
                    .is_some_and(|r| r.width() >= 32. && r.height() >= 32. && r.x1 <= 640.)),
            "{key}"
        );
    }
    let add = tree
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.label()? == ng::stage2::ADD_NODE.to_string())
                .then(|| n.bounds())
                .flatten()
        })
        .unwrap();
    ctx.input.pointer = Some((add.x0 as f32 + 10., add.y0 as f32 + 10.));
    let start = ctx.input.time.unwrap_or_else(Instant::now);
    for ms in [0, 50, 120, 250, 400, 600, 800] {
        if ms == 600 {
            ctx.input.pointer = None;
        }
        ctx.input.time = Some(start + Duration::from_millis(ms));
        let _ = ctx.frame(&mut target, &mut app);
        if matches!(ms, 50 | 400 | 800) {
            save_offscreen_png(&target, &format!("hover-640-{ms}ms.png"));
        }
    }
    let fit = tree
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.label()? == ng::FIT_VIEW.to_string())
                .then(|| n.bounds())
                .flatten()
        })
        .unwrap();
    ctx.input.pointer = Some((fit.x0 as f32 + 10., fit.y0 as f32 + 10.));
    for ms in [900, 1050, 1250] {
        ctx.input.time = Some(start + Duration::from_millis(ms));
        let _ = ctx.frame(&mut target, &mut app);
    }
    save_offscreen_png(&target, "hover-fit-640.png");
    ctx.input.pointer = None;
    for key in [ng::sidebar::RESOURCES, ng::sidebar::SETTINGS] {
        let name = key.to_string();
        for _ in 0..30 {
            ctx.input.push_key(Key::Tab);
            step_frames(&mut ctx, &mut target, &mut app, 2);
            if focused_label(&ctx).starts_with(&name) {
                break;
            }
        }
        let label = focused_label(&ctx);
        assert!(label.starts_with(&name), "{label}");
        step_frames(&mut ctx, &mut target, &mut app, 12);
        save_offscreen_png(
            &target,
            if key == ng::sidebar::SETTINGS {
                "focus-settings-640.png"
            } else {
                "focus-resources-640.png"
            },
        );
        ctx.input.push_key(Key::Enter);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        assert!(sidebar_dialog_open(&ctx, key));
        dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
        assert_eq!(focused_label(&ctx), label);
        assert!(app.is_graph_workspace());
    }
    // Save belongs to a draft, so check its label and target there.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::DUPLICATE_PLAN.to_string());
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Button
        && n.label() == Some(&flow_text::SAVE_PLAN.to_string())
        && n.bounds().is_some_and(|r| r.width() >= 28. && r.height() >= 28. && r.x1 <= 640.)));
    run.shutdown();
}

#[test]
fn sidebar_tab_resize_dialog_and_composition_preserve_focus() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    core.save_project(core.default_project().duplicate("配信用".into()))
        .unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut wide = offscreen_with_jp_fonts(1280., 720., 1.);
    let mut rail = offscreen_with_jp_fonts(640., 560., 1.);
    step_frames(&mut ctx, &mut wide, &mut app, 4);
    let tab_to = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, name: &str| {
        let mut path = Vec::new();
        for _ in 0..40 {
            ctx.input.push_key(Key::Tab);
            step_frames(ctx, target, app, 2);
            let label = focused_label(ctx);
            // The New workflow button also contains the list name in Japanese.
            if label == name || (name != ng::sidebar::WORKFLOWS.to_string() && label.contains(name)) {
                return;
            }
            path.push(label);
        }
        panic!("missing {name}: {path:?}");
    };
    tab_to(&mut ctx, &mut wide, &mut app, "配信用");
    step_frames(&mut ctx, &mut rail, &mut app, 4);
    assert_eq!(focused_label(&ctx), ng::sidebar::WORKFLOWS.to_string());
    step_frames(&mut ctx, &mut wide, &mut app, 4);
    assert!(focused_label(&ctx).contains("配信用"), "{}", focused_label(&ctx));
    for (compact, target) in [(false, &mut wide), (true, &mut rail)] {
        step_frames(&mut ctx, target, &mut app, 4);
        if compact {
            tab_to(&mut ctx, target, &mut app, &ng::sidebar::WORKFLOWS.to_string());
            ctx.input.push_key(Key::Enter);
            step_frames(&mut ctx, target, &mut app, 4);
            assert!(focused_label(&ctx).contains(&ng::sidebar::DEFAULT_NAME.to_string()));
        }
        for label in [
            ng::stage2::NEW_WORKFLOW,
            ng::sidebar::RESOURCES,
            ng::sidebar::SETTINGS,
            flow_text::STOP_ALL,
        ] {
            tab_to(&mut ctx, target, &mut app, &label.to_string());
            if label == ng::stage2::NEW_WORKFLOW {
                ctx.input.push_key(Key::Enter);
                step_frames(&mut ctx, target, &mut app, 3);
                assert!(app.node_graph().template_dialog.open);
                ctx.input.push_key(Key::Escape);
                step_frames(&mut ctx, target, &mut app, 4);
                assert!(!app.node_graph().template_dialog.open);
                assert_eq!(focused_label(&ctx), label.to_string());
            }
        }
    }
    step_frames(&mut ctx, &mut wide, &mut app, 4);
    app.node_graph_mut().drawer = DetailDrawer::Node("in.mic".into());
    app.node_graph_mut().canvas.placing_kind = Some("core.asr".into());
    app.node_graph_mut().template_dialog.open_dialog();
    step_frames(&mut ctx, &mut wide, &mut app, 3);
    for key in [Key::Enter, Key::Escape] {
        ctx.input.preedit = "変換中".into();
        ctx.input.push_key(key);
        step_frames(&mut ctx, &mut wide, &mut app, 1);
        assert!(app.node_graph().template_dialog.open);
    }
    ctx.input.preedit.clear();
    for i in 0..3 {
        if i == 2 {
            ctx.input.preedit = "変換中".into();
            ctx.input.push_key(Key::Escape);
            step_frames(&mut ctx, &mut wide, &mut app, 1);
            assert_ne!(app.node_graph().drawer, DetailDrawer::Closed);
            ctx.input.preedit.clear();
        }
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut wide, &mut app, 3);
        assert!(!app.node_graph().template_dialog.open);
        assert_eq!(app.node_graph().canvas.placing_kind.is_some(), i == 0);
        assert_eq!(app.node_graph().drawer == DetailDrawer::Closed, i == 2);
    }
    run.shutdown();
}

#[test]
fn sidebar_does_not_claim_idle_after_backend_exit() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    run.realtime.shutdown();
    assert!(run.realtime.snapshot().backend_exit_code.is_some());
    step_frames(&mut ctx, &mut target, &mut app, 3);
    let tree = ctx.accessibility();
    let named = |key: astarot_i18n::Key| tree.nodes.iter().find(|(_, n)| n.label() == Some(&key.to_string()));
    assert!(named(ng::sidebar::UNKNOWN).is_some());
    assert!(named(flow_text::STOP_ALL).unwrap().1.is_disabled());
}

#[test]
fn a_pan_retries_the_same_position_after_a_failed_save() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let state_dir = run.realtime.config().environment().state_dir.clone();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1600., 950., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    let vp = app.node_graph().canvas.viewport;
    app.node_graph_mut().canvas.camera = Camera { zoom: 1., pan_x: 40., pan_y: 60. };
    ctx.input.pointer = Some((vp.x + 420., vp.y + 18.));
    step_frames(&mut ctx, &mut target, &mut app, 4);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    next_frame(&mut ctx, &mut target, &mut app);
    ctx.input.pressed = false;

    // Block replacement of the view file only while the pointer moves.
    let path = GraphViewState::path_in(&state_dir);
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    ctx.input.pointer = Some((vp.x + 448., vp.y + 30.));
    next_frame(&mut ctx, &mut target, &mut app);
    let camera = app.node_graph().canvas.camera;
    assert_eq!([camera.pan_x, camera.pan_y], [68., 72.]);
    std::fs::remove_dir(&path).unwrap();

    // The same pan position must still reach disk once the path is writable.
    next_frame(&mut ctx, &mut target, &mut app);
    let saved = GraphViewState::load(&state_dir).viewport_for(0).expect("pan saved on retry");
    assert_eq!(saved.pan, [camera.pan_x, camera.pan_y]);
    run.shutdown();
}

#[test]
fn a_resize_pauses_with_the_pointer_and_resumes_on_the_next_move() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    host.theme = host.theme.with_reduced_motion(true);
    host.audience = LiveAudienceSummary::default();
    let mut ctx = Context::new(host.theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
    for _ in 0..4 {
        let _ = ctx.frame(&mut target, &mut host);
    }
    host.view.canvas.camera = Camera { zoom: 1., pan_x: 40., pan_y: 60. };
    let _ = ctx.frame(&mut target, &mut host);
    let mic = |ctx: &Context| ctx.accessibility().nodes.iter().find_map(|(_, n)| {
        (n.role() == Role::Button && n.label()?.contains("01 マイク")).then(|| n.bounds()).flatten()
    }).expect("visible microphone");
    let initial = mic(&ctx);
    let x = initial.x1 as f32 - segal_cpui::node_card::PORT_OVERHANG - 2.;
    let y = initial.y0 as f32 + 20.;
    ctx.input.pointer = Some((x, y));
    let _ = ctx.frame(&mut target, &mut host);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    let _ = ctx.frame(&mut target, &mut host);
    for dx in [30., 55.] {
        ctx.input.pointer = Some((x + dx, y));
        assert!(ctx.pointer_moved());
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(mic(&ctx).width(), initial.width() + f64::from(dx));
        assert!(!ctx.frame(&mut target, &mut host).repaint, "the grip has stopped");
    }
    run.shutdown();
}

#[test]
fn resize_keeps_both_ends_and_commits_once() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core().clone();
    let mut p = core.default_project().duplicate("字幕".into());
    p.graph = Default::default();
    let id = p.graph.add_node("core.plugin", [0, 0]).unwrap();
    let other = p.graph.add_node("core.plugin", [0, 190]).unwrap();
    let name = "配信用の字幕を読みやすく整えるプラグイン-ja.wav";
    p.graph.rename_node(&id, name).unwrap();
    p.graph.rename_node(&other, &name.replace("-ja","-en")).unwrap();
    p.sync_runtime_from_graph();
    let saved = core.save_project(p).unwrap();
    GraphViewState { last_plan_id: saved.id, ..Default::default() }
        .save(&core.config().environment().state_dir).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let camera = &mut app.node_graph_mut().canvas.camera;
    camera.zoom = 1.;
    camera.pan_x = 50.;
    camera.pan_y = 50.;
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let bounds = |ctx: &Context| ctx.accessibility().nodes.iter().find_map(|(_,n)| {
        (n.role()==Role::Button && n.label()?.contains(name)).then(||n.bounds()).flatten()
    }).expect("complete node name");
    // The accessible canvas includes the port rings on both sides. Resize the card body.
    let overhang = f64::from(segal_cpui::node_card::PORT_OVERHANG);
    let body_width = |ctx: &Context| bounds(ctx).width() - 2. * overhang;
    let initial = bounds(&ctx);
    assert_eq!(body_width(&ctx),284.);
    save_offscreen_png(&target, "width-default100.png");
    let grip = |ctx:&Context| { let r = bounds(ctx); ((r.x1 - overhang - 2.) as f32, (r.y0+20.) as f32) };
    let start = grip(&ctx);
    drag_between(&mut ctx,&mut target,&mut app,start,(start.0+470.,start.1));
    assert_eq!(body_width(&ctx),720.);
    assert_eq!(bounds(&ctx).height(),initial.height());
    save_offscreen_png(&target,"width-max100.png");
    click_access_node(&mut ctx,&mut target,&mut app,&ng::UNDO.to_string());
    assert_eq!(bounds(&ctx),initial);
    let start = grip(&ctx);
    ctx.input.pointer = Some(start);
    step_frames(&mut ctx,&mut target,&mut app,2);
    (ctx.input.pressed,ctx.input.down)=(true,true);
    step_frames(&mut ctx,&mut target,&mut app,1);
    ctx.input.pressed=false;
    ctx.input.pointer=Some((start.0+160.,start.1));
    step_frames(&mut ctx,&mut target,&mut app,4);
    assert_eq!(body_width(&ctx),444.);
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx,&mut target,&mut app,2);
    (ctx.input.down,ctx.input.released)=(false,true);
    step_frames(&mut ctx,&mut target,&mut app,1);
    ctx.input.released=false;
    ctx.input.pointer=None;
    step_frames(&mut ctx,&mut target,&mut app,3);
    assert_eq!(bounds(&ctx),initial);
    drag_between(&mut ctx,&mut target,&mut app,start,(start.0-120.,start.1));
    assert_eq!(body_width(&ctx),220.);
    save_offscreen_png(&target,"width-min100.png");
    app.node_graph_mut().canvas.request_focus_node(id.clone());
    step_frames(&mut ctx,&mut target,&mut app,3);
    assert!(focused_label(&ctx).contains(name));
    ctx.input.pointer=Some((initial.x0 as f32+60.,initial.y0 as f32+30.));
    let mut now = ctx.input.time.unwrap_or_else(Instant::now);
    for _ in 0..10 {
        now += std::time::Duration::from_millis(60);
        ctx.input.time = Some(now);
        let _=ctx.frame(&mut target,&mut app);
    }
    assert!(!ctx.accessibility().nodes.iter().any(|(_,n)|n.value().is_some_and(|s|s.contains(&ng::RESIZE_HINT.to_string()))));
    ctx.input.pointer = Some(grip(&ctx));
    for _ in 0..10 {
        now += Duration::from_millis(60);
        ctx.input.time = Some(now);
        let _ = ctx.frame(&mut target, &mut app);
    }
    save_offscreen_png(&target,"width-tooltip100.png");
    assert!(ctx.accessibility().nodes.iter().any(|(_,n)|n.value().is_some_and(|s|s.contains(name) && s.contains(&ng::RESIZE_HINT.to_string()))));
    ctx.input.shift=true;
    for (key,width) in [(Key::Right,240.),(Key::Left,220.),(Key::Down,284.)] {
        ctx.input.push_key(key);
        step_frames(&mut ctx,&mut target,&mut app,4);
        assert_eq!(body_width(&ctx),width);
    }
    run.shutdown();
}

#[test]
fn enter_shows_the_full_custom_plugin_name_at_double_scale() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core().clone();
    core.config().set("UI_SCALING", json!(200)).unwrap();
    let mut p = core.default_project().duplicate("字幕の見本".into());
    p.graph = Default::default();
    let id = p.graph.add_node("core.plugin", [0, 0]).unwrap();
    let name = "配信用の字幕を読みやすく整えるプラグイン（日本語と英語）";
    p.graph.rename_node(&id, name).unwrap();
    p.sync_runtime_from_graph();
    let p = core.save_project(p).unwrap();
    GraphViewState { last_plan_id: p.id, ..Default::default() }
        .save(&core.config().environment().state_dir).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    app.node_graph_mut().canvas.request_focus_node(id.clone());
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert!(focused_label(&ctx).contains(name));
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    save_offscreen_png(&target, "plugin-full-200.png");
    assert_eq!(app.node_graph().selected_node_id(), Some(id.as_str()));
    assert!(ctx.accessibility().nodes.iter().any(|(_, node)| {
        node.role() == Role::Label && (node.label() == Some(name) || node.value() == Some(name))
            && node.bounds().is_some_and(|b| b.height() > 40. && b.x1 <= 1280.)
    }));
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.node_graph().drawer, DetailDrawer::Closed);
    // The part beyond the painted card must still be searchable at 200%.
    click_access_node(&mut ctx, &mut target, &mut app, &ng::SEARCH_LIST.to_string());
    assert_eq!(focused_label(&ctx), ng::SEARCH_LIST.to_string());
    ctx.input.text = "日本語と英語".into();
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.text.clear();
    step_frames(&mut ctx, &mut target, &mut app, 2);
    let panel = app.node_graph().metrics.panel_rect.unwrap();
    let tree = ctx.accessibility();
    let row = tree.nodes.iter().find_map(|(_, n)| {
        (n.role() == Role::Button && n.label()?.starts_with(&format!("01  {name}")))
            .then(|| n.bounds()).flatten()
    }).expect("search result with the full custom name");
    assert!(row.y0 >= panel.y as f64 && row.y1 <= (panel.y + panel.h) as f64 && row.height() > 0.);
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(app.node_graph().drawer, DetailDrawer::Node(id));
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.role() == Role::Label && (n.label() == Some(name) || n.value() == Some(name))
    }));
    run.shutdown();
}

#[test]
fn registering_a_plugin_asks_once_and_its_node_then_turns_on_without_a_question() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core().clone();
    let mut p = core.default_project().duplicate("字幕の見本".into());
    p.graph = Default::default();
    let input = p.graph.add_node("core.chat", [0, 0]).unwrap();
    let plugin = p.graph.add_node("core.plugin", [300, 0]).unwrap();
    let sink = p.graph.add_node("core.file.srt", [600, 0]).unwrap();
    p.graph
        .connect_ports(&input, "text", &plugin, "text")
        .unwrap();
    p.graph
        .connect_ports(&plugin, "text", &sink, "text")
        .unwrap();
    p.sync_runtime_from_graph();
    let p = core.save_project(p).unwrap();
    let mut vs = GraphViewState::default();
    vs.last_plan_id = p.id;
    vs.save(&core.config().environment().state_dir).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert_eq!(app.node_graph().current_plan_id(), p.id);
    save_offscreen_png(&target, "plugin-start.png");
    click_access_node(
        &mut ctx,
        &mut target,
        &mut app,
        &ng::stage2::KIND_PLUGIN.to_string(),
    );
    save_offscreen_png(&target, "plugin-panel.png");
    // Management moved to the Plugins settings page (Decision 2). Open it from the node panel.
    click_access_node(
        &mut ctx,
        &mut target,
        &mut app,
        &ng::stage2::PLUGIN_OPEN_SETTINGS.to_string(),
    );
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert!(!app.is_graph_workspace());
    assert_eq!(app.settings_frame().page(), astarot_ui::settings_frame::PageId::Plugins);
    let reg = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.role() == Role::Button
                && n.label() == Some(ng::stage2::PLUGIN_REGISTER.to_string().as_str()))
            .then(|| n.bounds())
            .flatten()
        })
        .unwrap();
    click_at(
        &mut ctx,
        &mut target,
        &mut app,
        ((reg.x0 + reg.x1) * 0.5) as f32,
        ((reg.y0 + reg.y1) * 0.5) as f32,
    );
    assert!(core.plugins().unwrap().is_empty(), "nothing is copied before the user agrees");
    // Consent dialog lists the declared node name and functional type (Decision 3).
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.label().or_else(|| n.value()).is_some_and(|s| s.contains(&ng::stage2::PLUGIN_DECLARED_NODES.to_string()))
    }));
    save_offscreen_png(&target, "plugin-consent.png");
    let mut narrow = offscreen_with_jp_fonts(420.0, 740.0, 1.0);
    step_frames(&mut ctx, &mut narrow, &mut app, 3);
    save_offscreen_png(&narrow, "plugin-narrow.png");
    step_frames(&mut ctx, &mut target, &mut app, 3);
    for label in [
        ng::stage2::PLUGIN_DATA,
        ng::stage2::PLUGIN_RIGHTS,
        ng::stage2::PLUGIN_BOTH_SIDES,
        ng::stage2::PLUGIN_ONCE,
    ] {
        let bounds = ctx
            .accessibility()
            .nodes
            .iter()
            .find_map(|(_, n)| {
                (n.label() == Some(label.to_string().as_str()))
                    .then(|| n.bounds())
                    .flatten()
            })
            .unwrap();
        click_at(
            &mut ctx,
            &mut target,
            &mut app,
            (bounds.x0 + 8.0) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        );
    }
    click_access_node(
        &mut ctx,
        &mut target,
        &mut app,
        &ng::stage2::PLUGIN_ALLOW.to_string(),
    );
    assert_eq!(core.plugins().unwrap().len(), 1);
    // Return to the graph: the plugin node panel is still open, so select the registered plugin
    // and turn the node on without another question.
    app.open_graph_workspace();
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(app.is_graph_workspace());
    assert_eq!(app.node_graph().selected_node_id(), Some(plugin.as_str()));
    let use_btn = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.role() == Role::Button
                && n.label() == Some(ng::stage2::PLUGIN_USE.to_string().as_str()))
            .then(|| n.bounds())
            .flatten()
        })
        .expect("Use button in plugin node panel");
    click_at(
        &mut ctx,
        &mut target,
        &mut app,
        ((use_btn.x0 + use_btn.x1) * 0.5) as f32,
        ((use_btn.y0 + use_btn.y1) * 0.5) as f32,
    );
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "plugin-card.png");
    let switches: Vec<_> = ctx
        .accessibility()
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Switch)
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect();
    let bounds = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.role() == Role::Switch && n.label().is_some_and(|s| s.contains("文の変換（接頭辞を付ける見本）")))
                .then(|| n.bounds())
                .flatten()
        })
        .unwrap_or_else(|| panic!("missing plugin switch, switches={switches:?}"));
    click_at(
        &mut ctx,
        &mut target,
        &mut app,
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );
    assert!(app.node_graph().pending_consent.is_none(), "it was allowed when it was registered");
    let saved = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| {
            (n.role() == Role::Button
                && n.label() == Some(flow_text::SAVE_PLAN.to_string().as_str()))
            .then(|| n.bounds())
            .flatten()
        })
        .unwrap();
    click_at(
        &mut ctx,
        &mut target,
        &mut app,
        ((saved.x0 + saved.x1) * 0.5) as f32,
        ((saved.y0 + saved.y1) * 0.5) as f32,
    );
    let p = core.saved_projects().remove(0);
    assert!(p.graph.node_is_enabled_in_graph(&plugin));
    assert!(core.select_project(p.clone(), core.delivery_epoch()));
    core.start_files(&p, run._dir.path(), core.delivery_epoch())
        .unwrap();
    let copy = std::fs::read_dir(run._dir.path().join("plugins")).unwrap().flatten().find(|e| e.path().is_dir()).unwrap();
    std::fs::write(copy.path().join("allowed"), "{").unwrap();
    core.process_message(
        &astarot_core::controller::messages::CHAT,
        "synthetic",
        None,
        None,
        None,
        None,
    );
    let deadline = Instant::now() + TIMEOUT;
    while core.plugin_fault(p.id, &plugin).is_none() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "plugin-fault.png");
    core.revoke_delivery();
}

#[test]
fn stop_all_hotkey_is_unassigned_and_stops_without_restarting_the_workflow() {
    use astarot_platform::{AppCommand, HotkeyId};
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    assert_eq!(core.config().hotkeys().hotkeys.get("stop_all"), Some(&astarot_core::config::HotkeyEntry::Unbound));
    let saved = core.save_project(core.default_project().duplicate("Local".into())).unwrap();
    assert!(core.activate_workflow(saved.clone(), core.revoke_delivery()));
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let mut target = offscreen_with_jp_fonts(860.0, 600.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    let epoch = core.delivery_epoch();
    // Each press brings the one question to the front and stops nothing by itself.
    for _ in 0..2 {
        let effect = app.apply_command(AppCommand::Hotkey(HotkeyId("stop_all".into())));
        assert_eq!(effect, astarot_ui::settings::CommandEffect::FocusMainWindow);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        assert!(stop_question(&ctx).is_some());
        assert_eq!(core.delivery_epoch(), epoch);
        assert_eq!(core.running_workflow().as_ref(), Some(&saved));
    }
    confirm_stop_all(&mut ctx, &mut target, &mut app);
    assert_ne!(epoch, core.delivery_epoch());
    assert!(stop_question(&ctx).is_none());
    wait_for_stop(&mut ctx, &mut target, &mut app);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(core.running_workflow().is_none());
    assert_eq!(core.active_project(), Some(saved));
    assert!(!core.active_features().contains(&true));
    run.shutdown();
}

/// Starts a file recording of a running workflow with translation on, and returns the workflow.
fn record_files(core: &Arc<astarot_core::controller::Core>, folder: &std::path::Path) -> Project {
    use astarot_core::controller::messages::{CHAT, plan::files::TXT};
    let mut project = core.default_project().duplicate("Local".into());
    project.files = [TXT; 4];
    let saved = core.save_project(project).unwrap();
    assert!(core.activate_workflow(saved.clone(), core.revoke_delivery()));
    core.start_files(&saved, folder, core.delivery_epoch()).unwrap();
    core.process_message(&CHAT, "kept", None, None, None, None);
    // After the message, which then asks no translation service.
    core.config().write(astarot_core::config::keys::ENABLE_TRANSLATION, true).unwrap();
    saved
}

/// Nothing else in the app ends a file recording, so Stop all has to close the files itself, and
/// asks before it does. Each way to press it asks the same.
#[test]
fn every_way_to_stop_all_asks_before_it_ends_a_file_recording() {
    use astarot_platform::{AppCommand, HotkeyId};
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Way {
        Bar,
        Row,
        Panel,
        Hotkey,
    }
    let _lang = astarot_i18n::testing::use_language("ja");
    let panel = astarot_ui::settings::control_panel_window();
    for way in [Way::Bar, Way::Row, Way::Panel, Way::Hotkey] {
        let run = TestRealtime::start();
        let core = run.realtime.backend().core().clone();
        let folder = tempfile::tempdir().unwrap();
        let saved = record_files(&core, folder.path());
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        if way == Way::Panel {
            ctx.set_windows(panel, &[cpui::Window::MAIN, panel]);
        }
        let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
        step_frames(&mut ctx, &mut target, &mut app, 6);
        let press = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp| match way {
            Way::Bar | Way::Panel => click_access_node(ctx, target, app, &flow_text::STOP_ALL.to_string()),
            Way::Row => {
                let switch = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
                    (n.role() != Role::Button && n.label() == Some(&saved.name)).then(|| n.bounds()).flatten()
                });
                let (x, y) = middle(switch.expect("the switch of the running workflow"));
                click_at(ctx, target, app, x, y);
            }
            Way::Hotkey => {
                app.apply_command(AppCommand::Hotkey(HotkeyId("stop_all".into())));
            }
        };
        let epoch = core.delivery_epoch();
        // Arm inline confirmation: verify description names what stops, double-click within 400 ms
        // is ignored, Escape disarms without closing the window, and 5 s timeout reverts cleanly.
        press(&mut ctx, &mut target, &mut app);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        let detail = stop_question(&ctx).unwrap_or_else(|| panic!("{way:?} stops without asking"));
        for named in [astarot_i18n::keys::main_page::TRANSLATION, flow_text::STOP_FILES, flow_text::STOP_FILES_END] {
            assert!(detail.contains(&named.to_string()), "{way:?}: {detail}");
        }
        // Double-click guard: pressing immediately (before 400 ms) must not stop.
        ctx.input.push_key(Key::Enter);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        assert!(stop_question(&ctx).is_some(), "{way:?}: double-click guard keeps armed");
        assert!(core.saving_files() && core.active_features()[0], "{way:?}: guard blocked stop");
        // Escape disarms without closing the panel.
        ctx.input.push_key(Key::Escape);
        assert!(!ctx.frame(&mut target, &mut app).close_window, "{way:?}: Escape disarms instead of closing");
        step_frames(&mut ctx, &mut target, &mut app, 2);
        assert_eq!(stop_question(&ctx), None, "{way:?} Escape");
        assert!(core.saving_files() && core.active_features()[0], "{way:?} Escape");
        assert_eq!((core.delivery_epoch(), core.running_workflow().as_ref()), (epoch, Some(&saved)), "{way:?} Escape");
        assert!(!app.node_graph().stop_pending && !app.node_graph().has_pre_stop_snapshot(), "{way:?} Escape");

        // Timeout after 5 s reverts the button back to Stop all without stopping.
        press(&mut ctx, &mut target, &mut app);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        assert!(stop_question(&ctx).is_some(), "{way:?}: armed before timeout");
        advance_time(&mut ctx, Duration::from_secs(5));
        step_frames(&mut ctx, &mut target, &mut app, 2);
        assert_eq!(stop_question(&ctx), None, "{way:?}: expired after 5 s");
        assert!(core.saving_files() && core.active_features()[0], "{way:?}: timeout did not stop");

        press(&mut ctx, &mut target, &mut app);
        confirm_stop_all(&mut ctx, &mut target, &mut app);
        assert!(!core.saving_files(), "{way:?}");
        let end = Instant::now() + TIMEOUT;
        while !core.file_status().finalizing.is_empty() || core.running_workflow().is_some() {
            assert!(Instant::now() < end, "files still open: {:?}", core.file_status().finalizing);
            step_frames(&mut ctx, &mut target, &mut app, 1);
        }
        let files: Vec<_> = std::fs::read_dir(folder.path()).unwrap().map(|e| e.unwrap().path())
            .filter(|p| p.is_file()).collect();
        assert!(!files.is_empty() && files.iter().all(|f| f.extension().is_some_and(|e| e == "txt")), "{files:?}");
        assert!(files.iter().any(|f| std::fs::read_to_string(f).unwrap() == "kept\n"), "{files:?}");
        run.shutdown();
    }
}

#[test]
fn sidebar_dialogs_yield_focus_to_stop_and_quit_confirmation() {
    use astarot_platform::AppCommand;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 800., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    for key in [ng::sidebar::MODELS, ng::sidebar::SETTINGS, ng::sidebar::RESOURCES, PageId::Hotkeys.label()] {
        for (command, label) in [
            (AppCommand::StopAll, flow_text::CONFIRM_STOP_ALL),
            (AppCommand::Quit, astarot_i18n::keys::cpui::safeguard::CONFIRM_QUIT),
        ] {
            click_access_node(&mut ctx, &mut target, &mut app, &key.to_string());
            step_frames(&mut ctx, &mut target, &mut app, 5);
            assert!(sidebar_dialog_open(&ctx, key));
            app.apply_command(command);
            step_frames(&mut ctx, &mut target, &mut app, 5);
            assert!(!sidebar_dialog_open(&ctx, key));
            assert_eq!(focused_label(&ctx), label.to_string(), "{key}");
            ctx.input.push_key(Key::Escape);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            assert_ne!(focused_label(&ctx), label.to_string());
        }
    }
    run.shutdown();
}

#[test]
fn voice_indicators_fit_the_narrow_page_at_double_scale() {
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    run.realtime.config().set("UI_SCALING", json!(200)).unwrap();
    let mut app = run.build_app();
    app.open_common_settings();
    app.settings_frame_mut().open_page(PageId::Transcription);
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let mut target = offscreen_with_jp_fonts(400., 1800., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 8);
    let tree = ctx.accessibility();
    for name in ["State: ", "Utterances: ", "Captions: ", "Chatbox: ", "TTS: "] {
        let bounds = tree.nodes.iter().find_map(|(_, n)| {
            (n.role() == Role::Image && n.label()?.starts_with(name)).then(|| n.bounds()).flatten()
        }).unwrap_or_else(|| panic!("missing {name}"));
        assert!(bounds.x0 >= 0. && bounds.x1 <= 400. && bounds.width() > 0. && bounds.height() > 0., "{name} {bounds:?}");
    }
    run.shutdown();
}

#[test]
fn one_window_at_a_time_asks_before_stop_all() {
    use astarot_platform::{AppCommand, HotkeyId};
    use astarot_ui::settings::CommandEffect;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core().clone();
    let folder = tempfile::tempdir().unwrap();
    let saved = record_files(&core, folder.path());
    let mut app = run.build_app();
    let panel = astarot_ui::settings::control_panel_window();
    // Each window has a context of its own, as in the app.
    let [mut main, mut side] = [cpui::Window::MAIN, panel].map(|window| {
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        ctx.set_windows(window, &[cpui::Window::MAIN, panel]);
        ctx
    });
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    let mut asked_in = |app: &mut SettingsApp, main: &mut Context, side: &mut Context, press: Option<cpui::Window>| {
        for (ctx, window) in [(&mut *side, panel), (&mut *main, cpui::Window::MAIN)] {
            step_frames(ctx, &mut target, app, 4);
            if press == Some(window) {
                click_access_node(ctx, &mut target, app, &flow_text::STOP_ALL.to_string());
            }
        }
        for ctx in [&mut *side, &mut *main] {
            step_frames(ctx, &mut target, app, 2);
        }
        [main, side].map(|ctx| stop_question(ctx).is_some())
    };
    let hotkey = || AppCommand::Hotkey(HotkeyId("stop_all".into()));
    let epoch = core.delivery_epoch();

    assert_eq!(asked_in(&mut app, &mut main, &mut side, None), [false, false]);
    assert_eq!(asked_in(&mut app, &mut main, &mut side, Some(panel)), [false, true]);
    // The hotkey brings the question to the front where it is.
    assert_eq!(app.apply_command(hotkey()), CommandEffect::OpenControlPanel);
    assert_eq!(asked_in(&mut app, &mut main, &mut side, None), [false, true]);
    assert_eq!(asked_in(&mut app, &mut main, &mut side, Some(cpui::Window::MAIN)), [true, false]);
    assert_eq!(app.apply_command(hotkey()), CommandEffect::FocusMainWindow);
    assert_eq!(asked_in(&mut app, &mut main, &mut side, None), [true, false]);

    // A window takes its question with it.
    assert_eq!(asked_in(&mut app, &mut main, &mut side, Some(panel)), [false, true]);
    assert!(app.close_requested(panel));
    assert_eq!(asked_in(&mut app, &mut main, &mut side, None), [false, false]);
    assert_eq!(app.apply_command(hotkey()), CommandEffect::FocusMainWindow);
    assert_eq!(asked_in(&mut app, &mut main, &mut side, None), [true, false]);

    // Inline confirmation before quitting takes its place: quitting stops everything too. It names
    // what stops in its description, uses no modal dialog, and shows in the window that was pressed.
    let quit_dialog = astarot_i18n::keys::cpui::safeguard::QUIT.to_string();
    let confirm_quit = astarot_i18n::keys::cpui::safeguard::CONFIRM_QUIT.to_string();
    let quits = |ctx: &Context| {
        let nodes = ctx.accessibility().nodes;
        let named = astarot_i18n::keys::main_page::TRANSLATION.to_string();
        assert!(!nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(&quit_dialog)), "Quit must not open a modal");
        nodes.iter().any(|(_, n)| {
            n.role() == Role::Button
                && n.label() == Some(&confirm_quit)
                && n.description().is_some_and(|words| words.starts_with("止まるもの") && words.contains(&named))
        })
    };
    assert_eq!(app.apply_command(AppCommand::Quit), CommandEffect::FocusMainWindow);
    assert_eq!(asked_in(&mut app, &mut main, &mut side, None), [false, false]);
    assert!(quits(&main) && !quits(&side));
    assert_eq!(app.apply_command(hotkey()), CommandEffect::FocusMainWindow);
    assert_eq!(asked_in(&mut app, &mut main, &mut side, None), [true, false]);
    assert!(!quits(&main), "the last one asked is the one that shows");
    click_access_node(&mut side, &mut offscreen_with_jp_fonts(1280.0, 720.0, 1.0), &mut app, &astarot_i18n::keys::companion::QUIT.to_string());
    assert_eq!(asked_in(&mut app, &mut main, &mut side, None), [false, false]);
    assert!(quits(&side) && !quits(&main));
    assert_eq!(app.apply_command(AppCommand::Quit), CommandEffect::OpenControlPanel, "it stays where it is asked");
    assert!(core.saving_files());
    assert_eq!((core.delivery_epoch(), core.running_workflow()), (epoch, Some(saved)));
    run.shutdown();
}

#[test]
fn stop_all_hotkey_offers_recovery_without_automatically_restarting_translation() {
    use astarot_core::config::keys;
    use astarot_platform::{AppCommand, HotkeyId};

    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let config = run.realtime.config();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    config.write(keys::ENABLE_TRANSLATION, true).unwrap();
    step_frames(&mut ctx, &mut target, &mut app, 6);
    app.apply_command(AppCommand::Hotkey(HotkeyId("stop_all".into())));
    confirm_stop_all(&mut ctx, &mut target, &mut app);
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::RESTORE_PREVIOUS);
    assert!(app.node_graph().has_stop_receipt());
    assert!(app.node_graph().has_pre_stop_snapshot());
    assert!(!config.read(keys::ENABLE_TRANSLATION));
    run.shutdown();
}

fn asks_to_switch(ctx: &Context, before: &str, after: &str) -> bool {
    let tree = ctx.accessibility();
    let title = flow_text::SWITCH_TITLE.to_string();
    let labels: Vec<_> = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Label)
        .filter_map(|(_, n)| n.label().or(n.value())).collect();
    let pair = |key: astarot_i18n::Key, name: &str| labels.windows(2).any(|w| w == [key.to_string().as_str(), name]);
    tree.nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(&title))
        && pair(flow_text::SWITCH_STOP, before) && pair(flow_text::SWITCH_START, after)
}

#[test]
fn delete_default_workflow_from_its_menu_then_reorder_and_undo() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let [a, b] = ["字幕A", "字幕B"].map(|name| core.save_project(core.default_project().duplicate(name.into())).unwrap());
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    macro_rules! press {
        ($key:expr) => {{
            ctx.input.push_key($key);
            step_frames(&mut ctx, &mut target, &mut app, 4);
        }};
    }
    fn focus(label: &str, ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
        for _ in 0..70 {
            if focused_label(ctx).contains(label) { return; }
            ctx.input.push_key(Key::Tab);
            step_frames(ctx, target, app, 4);
        }
        panic!("could not focus {label}");
    }

    focus("1 / 3", &mut ctx, &mut target, &mut app);
    ctx.input.shift = true;
    press!(Key::F10);
    ctx.input.shift = false;
    press!(Key::Up);
    press!(Key::Enter);
    let default_name = ng::sidebar::DEFAULT_NAME.to_string();
    let question = astarot_i18n::tr!(ng::sidebar::DELETE_QUESTION, name = &default_name).to_string();
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(&question)));
    assert!(!core.default_workflow_deleted(0));
    focus(&ng::sidebar::REMOVE.to_string(), &mut ctx, &mut target, &mut app);
    press!(Key::Enter);
    assert!(core.default_workflow_deleted(0));
    assert_eq!(app.node_graph().current_plan_id(), a.id);
    assert!(core.active_project().is_none());
    focus("1 / 2  字幕A", &mut ctx, &mut target, &mut app);
    press!(Key::Space);
    press!(Key::Down);
    press!(Key::Enter);
    assert_eq!(core.saved_projects(), [b.clone(), a.clone()]);
    focus(&ng::sidebar::UNDO_DELETE.to_string(), &mut ctx, &mut target, &mut app);
    press!(Key::Enter);
    assert!(!core.default_workflow_deleted(0));
    focus("1 / 3", &mut ctx, &mut target, &mut app);
    assert!(focused_label(&ctx).contains(&default_name));
    run.shutdown();
}

#[test]
fn workflow_keyboard_order_collapse_and_cancel_start() {
    let _lang = astarot_i18n::testing::use_language("ja");
    use astarot_core::config::keys;
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let saved = |name: &str| core.save_project(core.default_project().duplicate(name.into())).unwrap();
    let a = saved("字幕A");
    let b = saved("字幕B");
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.,720.,1.);
    step_frames(&mut ctx,&mut target,&mut app,4);
    macro_rules! press {
        ($key:ident) => {{
            ctx.input.push_key(Key::$key);
            step_frames(&mut ctx,&mut target,&mut app,4);
        }};
    }
    macro_rules! tab {
        ($name:expr) => {{
            let mut path = Vec::new();
            for _ in 0..70 {
                press!(Tab);
                let label=focused_label(&ctx);
                if label.contains(&$name.to_string()) {break;}
                path.push(label);
            }
            assert!(focused_label(&ctx).contains(&$name.to_string()),"{path:?}");
        }};
    }
    tab!(ng::sidebar::COLLAPSE);
    press!(Enter);
    assert!(core.config().read(keys::WORKFLOW_SIDEBAR_COLLAPSED));
    save_offscreen_png(&target,"manual-rail.png");
    tab!(ng::sidebar::EXPAND);
    press!(Enter);
    assert!(!core.config().read(keys::WORKFLOW_SIDEBAR_COLLAPSED));
    tab!("1 / 3");
    press!(Down);
    assert!(focused_label(&ctx).contains("字幕A"));
    press!(Space);
    press!(Down);
    press!(Enter);
    assert_eq!(core.saved_projects().iter().map(|p|p.id).collect::<Vec<_>>(),[b.id,a.id]);
    tab!("2 / 3  字幕B");
    ctx.input.shift = true;
    press!(F10);
    ctx.input.shift = false;
    save_offscreen_png(&target,"workflow-menu.png");
    press!(Escape);
    assert_eq!(app.node_graph().current_plan_id(),0);
    assert!(core.running_workflow().is_none());
    tab!("2 / 3  字幕B");
    ctx.input.shift = true;
    press!(F10);
    ctx.input.shift = false;
    press!(Up);
    press!(Enter);
    save_offscreen_png(&target,"delete.png");
    // The question starts on the way back, and a press outside does not answer it.
    let question = astarot_i18n::tr!(ng::sidebar::DELETE_QUESTION, name = "字幕B").to_string();
    let asked = |ctx: &Context| ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(&question));
    let back = astarot_i18n::keys::cpui::safeguard::BACK.to_string();
    assert!(asked(&ctx));
    assert_eq!(focused_label(&ctx), back);
    click_at(&mut ctx, &mut target, &mut app, 4., 4.);
    assert!(asked(&ctx));
    press!(Escape);
    assert!(!asked(&ctx));
    assert_eq!(core.saved_projects().len(), 2);
    tab!("2 / 3  字幕B");
    ctx.input.shift = true;
    press!(F10);
    ctx.input.shift = false;
    press!(Up);
    press!(Enter);
    tab!(ng::sidebar::REMOVE);
    press!(Enter);
    assert_eq!(core.saved_projects(),[a.clone()]);
    tab!(ng::sidebar::UNDO_DELETE);
    press!(Enter);
    assert_eq!(core.saved_projects(),[b.clone(),a.clone()]);
    assert!(core.activate_workflow(a.clone(),core.revoke_delivery()));
    step_frames(&mut ctx,&mut target,&mut app,5);
    tab!("2 / 3");
    press!(Tab);
    assert_eq!(focused_label(&ctx),"字幕B");
    press!(Space);
    save_offscreen_png(&target,"switch.png");
    assert!(asks_to_switch(&ctx, &a.name, &b.name));
    press!(Escape);
    assert_eq!(core.running_workflow().unwrap().id,a.id);
    assert_eq!(focused_label(&ctx),"字幕B");
    press!(Space);
    tab!(ng::sidebar::CANCEL);
    press!(Enter);
    assert_eq!(core.running_workflow().unwrap().id,a.id);
    assert!(!core.active_features().contains(&true));
    tab!("2 / 3  字幕B");
    ctx.input.shift = true;
    press!(F10);
    ctx.input.shift = false;
    // Up goes round from the last entry to the first, which renames.
    for _ in 0..4 {
        press!(Up);
    }
    press!(Enter);
    tab!(ng::sidebar::RENAME);
    if !ctx.accessibility().nodes.iter().any(|(id,n)| *id == ctx.accessibility().focus && n.role() == Role::TextInput) {
        tab!(ng::sidebar::RENAME);
    }
    ctx.input.text = "編集".into();
    step_frames(&mut ctx,&mut target,&mut app,1);
    ctx.input.text.clear();
    press!(Tab);
    press!(Tab);
    press!(Enter);
    assert_eq!(app.node_graph().current_plan_id(),b.id);
    tab!("2 / 3");
    press!(Tab);
    press!(Space);
    save_offscreen_png(&target,"unsaved.png");
    for key in [ng::sidebar::CANCEL,ng::sidebar::USE_SAVED,ng::sidebar::SAVE_START] {
        assert!(ctx.accessibility().nodes.iter().any(|(_,n)|n.label()==Some(&key.to_string())),"{key}");
    }
    core.revoke_delivery();
    tab!(ng::sidebar::SAVE_START);
    press!(Enter);
    assert_eq!(core.saved_projects().into_iter().find(|p|p.id==b.id).unwrap().name,"字幕B");
    assert_ne!(core.running_workflow().map(|p|p.id),Some(b.id));
    run.shutdown();
}

#[test]
fn only_a_confirmed_workflow_switch_retires_the_stop_warning() {
    use astarot_platform::{AppCommand, HotkeyId};
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let saved = core.save_project(core.default_project().duplicate("Local workflow".into())).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 3);

    // Invalidate the acknowledgement before the app can consume it.
    app.apply_command(AppCommand::Hotkey(HotkeyId("stop_all".into())));
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert!(stop_question(&ctx).is_some());
    advance_time(&mut ctx, Duration::from_millis(500));
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.push_key(Key::Enter);
    let mut confirm = Start { app, epoch: core.delivery_epoch(), invalidate: true };
    let _ = ctx.frame(&mut target, &mut confirm);
    assert!(!confirm.invalidate, "Enter confirms the stop");
    app = confirm.app;
    wait_for_graph(&mut ctx, &mut target, &mut app, ng::sidebar::UNCONFIRMED);
    let has = |ctx: &Context, key: astarot_i18n::Key| {
        ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&key.to_string()))
    };
    // The current report lives in Notifications. Archived entries remain searchable.
    // An archived one looks as the current one does, so they are counted.
    let check_report = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, expected| {
        let bell = if has(ctx, ng::UNREAD_NOTIFICATIONS) { ng::UNREAD_NOTIFICATIONS } else { ng::NOTIFICATIONS };
        click_access_node(ctx, target, app, &bell.to_string());
        let tree = ctx.accessibility();
        assert!(!tree.nodes.iter().any(|(_, n)| n.label() == Some(&ng::FILTER_NOTICES.to_string())));
        assert_eq!(tree.nodes.iter().filter(|(_, n)| {
            n.label().or(n.value()) == Some(&ng::sidebar::REPORT.to_string())
        }).count(), expected);
        ctx.input.push_key(Key::Escape);
        step_frames(ctx, target, app, 2);
    };
    check_report(&mut ctx, &mut target, &mut app, 1);

    // CPUI can run several layout passes per frame. Invalidate the request
    // after the key is handled, before a second pass can poll its replies.
    struct Start {
        app: SettingsApp,
        epoch: u64,
        invalidate: bool,
    }
    impl App for Start {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.app.ui(ui);
            let core = self.app.realtime().unwrap().backend().core();
            if self.invalidate && core.delivery_epoch() != self.epoch {
                core.revoke_delivery();
                self.invalidate = false;
            }
        }
    }
    for invalidate in [true, false] {
        for _ in 0..70 {
            if focused_label(&ctx) == saved.name { break; }
            ctx.input.push_key(Key::Tab);
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert_eq!(focused_label(&ctx), saved.name);
        assert!(has(&ctx, ng::sidebar::UNCONFIRMED));
        let epoch = core.delivery_epoch();
        ctx.input.push_key(Key::Space);
        let mut start = Start { app, epoch, invalidate };
        let _ = ctx.frame(&mut target, &mut start);
        app = start.app;
        assert_ne!(core.delivery_epoch(), epoch);
        let deadline = Instant::now() + TIMEOUT;
        while app.poll_project_switch().is_some() {
            assert!(Instant::now() < deadline, "workflow switch did not finish");
            std::thread::yield_now();
        }
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(has(&ctx, ng::sidebar::UNCONFIRMED), invalidate);
        // The refused switch leaves the warning beside the result of the first stop. The confirmed
        // one leaves only what the bell keeps.
        check_report(&mut ctx, &mut target, &mut app, 1 + usize::from(invalidate));
        assert!(!app.node_graph().has_stop_receipt());
        assert!(!has(&ctx, ng::RESTORE_PREVIOUS));
        assert_eq!(core.running_workflow().as_ref(), (!invalidate).then_some(&saved));
    }
    run.shutdown();
}

#[test]
fn running_workflow_row_asks_and_then_stops_delivery_in_the_same_frame() {
    let _lang = astarot_i18n::testing::use_language("en");
    for screen in [None, Some(ng::sidebar::RESOURCES), Some(ng::sidebar::SETTINGS)] {
        let run = TestRealtime::start();
        let core = run.realtime.backend().core();
        let saved = core.save_project(core.default_project().duplicate("Local workflow".into())).unwrap();
        assert!(core.activate_workflow(saved.clone(), core.revoke_delivery()));

        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
        step_frames(&mut ctx, &mut target, &mut app, 3);
        if let Some(screen) = screen {
            click_access_node(&mut ctx, &mut target, &mut app, &screen.to_string());
            assert!(sidebar_dialog_open(&ctx, screen));
            dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
        }
        for _ in 0..70 {
            ctx.input.push_key(Key::Tab);
            let _ = ctx.frame(&mut target, &mut app);
            if focused_label(&ctx) == saved.name {
                break;
            }
        }
        assert_eq!(focused_label(&ctx), saved.name);
        assert_eq!(core.running_workflow().as_ref(), Some(&saved));
        let epoch = core.delivery_epoch();
        ctx.input.push_key(Key::Space);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        assert!(stop_question(&ctx).is_some(), "{screen:?}");
        assert_eq!((core.delivery_epoch(), core.running_workflow().as_ref()), (epoch, Some(&saved)));
        advance_time(&mut ctx, Duration::from_millis(500));
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.push_key(Key::Enter);
        let _ = ctx.frame(&mut target, &mut app);
        assert_ne!(core.delivery_epoch(), epoch, "stop must revoke delivery before another frame");
        assert_eq!(core.active_project(), Some(saved));
        assert!(!core.active_features().contains(&true));
        run.shutdown();
    }
}

#[test]
fn new_install_reaches_the_caption_template_and_can_dismiss_and_reopen_setup() {
    use astarot_core::config::keys;
    use astarot_ui::setup_progress::ReadinessSource;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::isolated(false, |_| {});
    let core = run.realtime.backend().core();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx,&mut target,&mut app,12);
    save_offscreen_png(&target,"fresh.png");
    if app.first_run_mut().is_open() {
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx,&mut target,&mut app,4);
    }
    assert!(!core.config().read(keys::WORKFLOW_CARD_DISMISSED));
    save_offscreen_png(&target,"setup-card.png");
    click_access_node(&mut ctx,&mut target,&mut app,&ng::stage2::NEW_WORKFLOW.to_string());
    save_offscreen_png(&target,"caption-template.png");
    click_template_create(&mut ctx, &mut target, &mut app);
    assert!(astarot_ui::node_graph::is_unsaved_plan_id(app.node_graph().current_plan_id()));
    assert!(!core.active_features().contains(&true));
    save_offscreen_png(&target,"caption-draft.png");
    click_access_node(&mut ctx,&mut target,&mut app,&flow_text::SAVE_PLAN.to_string());
    let saved = core.saved_projects();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].graph.template_origin, WorkflowTemplate::CaptionOnly.origin());
    assert!(saved[0].graph.nodes.iter().all(|n| n.explicit_enabled() == Some(true)));
    save_offscreen_png(&target,"caption-saved.png");
    assert!(!core.active_features().contains(&true));
    setup_card::unfold(&mut ctx, &mut target, &mut app);
    let mic = ctx.accessibility().nodes.into_iter().find_map(|(_, n)| {
        (n.role() == Role::Button && n.label() == Some(&ng::SETUP_ENGINE.to_string())
            && n.description() == Some("音声認識エンジンが未選択です。")).then(|| n.bounds()).flatten()
    }).expect("the microphone action explains the missing engine");
    click_at(&mut ctx, &mut target, &mut app, (mic.x0 + mic.x1) as f32 / 2., (mic.y0 + mic.y1) as f32 / 2.);
    step_frames(&mut ctx,&mut target,&mut app,4);
    save_offscreen_png(&target,"caption-engine.png");
    assert_eq!(app.settings_frame().revealed_setting().map(|entry|entry.id),Some("transcription.engine"));
    let tree = ctx.accessibility();
    if tree.nodes.iter().any(|(id,n)| *id==tree.focus && n.role()==Role::ComboBox) {
        ctx.input.push_key(Key::Down);
        step_frames(&mut ctx,&mut target,&mut app,12);
        save_offscreen_png(&target,"caption-local.png");
    }
    eprintln!("caption setup engine selected = {}, active = {:?}",core.config().transcription().engine.is_some(),core.active_features());
    assert!(!core.active_features().contains(&true));
    // Isolated rendering probes after the end of the UI-only walkthrough.
    app.open_graph_workspace();
    for (name,state) in [
        ("waiting",ReadinessSource::Waiting),
        ("failed",ReadinessSource::Failed),
        ("missing",ReadinessSource::Loaded(json!({"transcription_send":{"ready":false,"reason":"asr_models"}}))),
        ("engine",ReadinessSource::Loaded(json!({"transcription_send":{"ready":false,"reason":"asr_engine"}}))),
        ("downloading",ReadinessSource::Loaded(json!({"translation":{"ready":false,"reason":"translation_downloading"}}))),
    ] {
        app.setup_monitor_mut().set_for_test(state,None);
        step_frames(&mut ctx,&mut target,&mut app,4);
        save_offscreen_png(&target,&format!("setup-{name}.png"));
        assert!(ctx.accessibility().nodes.iter().any(|(_,n)|n.label()==Some(&ng::sidebar::CHECKLIST.to_string())));
    }
    // After creation the wide summary owns its close button. On the rail
    // the same action must still be reachable without a second copy.
    let close = ng::sidebar::CLOSE_SETUP.to_string();
    let close_count = |ctx: &Context| ctx.accessibility().nodes.iter().filter(|(_, n)| {
        n.role() == Role::Button && n.label() == Some(&close)
    }).count();
    assert_eq!(close_count(&ctx), 1);
    let mut narrow = offscreen_with_jp_fonts(640., 720., 1.);
    step_frames(&mut ctx, &mut narrow, &mut app, 4);
    assert_eq!(close_count(&ctx), 1);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert_eq!(close_count(&ctx), 1);
    click_access_node(&mut ctx, &mut target, &mut app, &close);
    assert!(core.config().read(keys::WORKFLOW_CARD_DISMISSED));
    click_access_node(&mut ctx,&mut target,&mut app,&ng::sidebar::RESOURCES.to_string());
    save_offscreen_png(&target,"resource-links.png");
    let restore = ng::sidebar::SHOW_SETUP.to_string();
    assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&restore)));
    dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
    click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::SETTINGS.to_string());
    let field = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
        (n.role() == Role::TextInput && n.label()?.contains("設定を検索")).then(|| n.bounds()).flatten()
    }).unwrap();
    click_at(&mut ctx, &mut target, &mut app, field.x0 as f32 + 14., field.y0 as f32 + 12.);
    ctx.input.text = "セットアップ".into();
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.text.clear();
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "setup-search.png");
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    save_offscreen_png(&target, "setup-dialog.png");
    assert!(app.first_run_mut().is_open());
    assert!(core.config().read(keys::WORKFLOW_CARD_DISMISSED));
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(core.config().read(keys::WORKFLOW_CARD_DISMISSED));
    assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&restore)));
    click_access_node(&mut ctx, &mut target, &mut app, &astarot_i18n::keys::first_run_setup::TITLE.to_string());
    click_access_node(&mut ctx, &mut target, &mut app, &restore);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    // It comes back as the app starts with it.
    assert_eq!(setup_card::arrow(&ctx).map(|arrow| arrow.1), Some(false));
    assert!(!core.active_features().contains(&true));
    save_offscreen_png(&target, "setup-restored.png");
    open_resources(&mut ctx, &mut target, &mut app);
    assert!(!core.config().read(keys::WORKFLOW_CARD_DISMISSED));
    press_in_resources(&mut ctx, &mut target, &mut app, &ng::sidebar::CATALOG.to_string());
    let end = Instant::now() + TIMEOUT;
    while !ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(&ng::sidebar::MODELS.to_string()))
        || app.downloads_mut().models().is_empty()
    {
        assert!(Instant::now() < end, "Model Catalog modal never opened or finished loading");
        step_frames(&mut ctx, &mut target, &mut app, 1);
    }
    step_frames(&mut ctx, &mut target, &mut app, 4);
    save_offscreen_png(&target, "model-catalog.png");
    app.open_graph_workspace();
    step_frames(&mut ctx, &mut narrow, &mut app, 4);
    click_access_node(&mut ctx, &mut narrow, &mut app, &close);
    assert!(core.config().read(keys::WORKFLOW_CARD_DISMISSED));
    assert_eq!(close_count(&ctx), 0);
    run.shutdown();
}


#[test]
fn stop_report_lists_all_five_results() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.,720.,1.);
    step_frames(&mut ctx,&mut target,&mut app,4);
    stop_all(&mut ctx, &mut target, &mut app);
    wait_for_graph(&mut ctx,&mut target,&mut app,ng::UNREAD_NOTIFICATIONS);
    save_offscreen_png(&target,"unread100.png");
    click_access_node(&mut ctx,&mut target,&mut app,&ng::UNREAD_NOTIFICATIONS.to_string());
    save_offscreen_png(&target,"stop-report.png");
    let previous = app.node_graph().canvas.camera.zoom;
    ctx.input.pointer = Some((920.,460.));
    ctx.input.scroll = 30.;
    step_frames(&mut ctx,&mut target,&mut app,1);
    ctx.input.scroll = 0.;
    step_frames(&mut ctx,&mut target,&mut app,3);
    assert_eq!(app.node_graph().canvas.camera.zoom,previous);
    let tree=ctx.accessibility();
    for key in [ng::sidebar::ROUTES,ng::sidebar::DOWNLOADS,ng::sidebar::SERVERS,ng::sidebar::TRANSLATION,ng::sidebar::CONNECTIONS] {
        assert!(tree.nodes.iter().any(|(_,n)| n.label().or_else(||n.value()).is_some_and(|s|s.contains(&key.to_string()) && s.contains(&ng::sidebar::STOPPED.to_string()))),"{key}");
    }
    // Five rows make one notification. The filter appears at five notifications.
    assert!(!tree.nodes.iter().any(|(_, n)| n.label() == Some(&ng::FILTER_NOTICES.to_string())));
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx,&mut target,&mut app,3);
    click_access_node(&mut ctx,&mut target,&mut app,&ng::NOTIFICATIONS.to_string());
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.label().or(n.value()) == Some(&ng::sidebar::REPORT.to_string())));
    run.shutdown();
}

#[test]
fn sidebar_models_opens_the_catalog_and_escape_leaves_the_review_before_the_list() {
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 900., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    let previous = app.settings_frame().page();
    click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::MODELS.to_string());
    let deadline = Instant::now() + TIMEOUT;
    let first = loop {
        step_frames(&mut ctx, &mut target, &mut app, 2);
        if let Some(label) = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
            let label = n.label()?;
            (n.role() == Role::Button && label.starts_with("Review download (") && n.bounds()?.height() > 10.).then(|| label.to_owned())
        }) { break label; }
        assert!(Instant::now() < deadline, "no model available for review");
    };
    assert!(sidebar_dialog_open(&ctx, ng::sidebar::MODELS));
    assert!(app.is_graph_workspace());
    assert_eq!(app.settings_frame().page(), previous);
    click_access_node(&mut ctx, &mut target, &mut app, &first);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(app.downloads_mut().reviewed().is_some());
    assert!(!app.downloads_mut().is_busy());
    ctx.input.push_key(Key::Escape);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    assert!(app.downloads_mut().reviewed().is_none());
    assert!(sidebar_dialog_open(&ctx, ng::sidebar::MODELS));
    dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
    assert!(!app.downloads_mut().is_busy());
    assert!(app.is_graph_workspace());
    run.shutdown();
}

#[test]
fn sidebar_models_catalog_renders_grid_list_search_popover_and_high_scale() {
    use astarot_i18n::keys::model_catalog as cat;

    let gib = 1024u64 * 1024 * 1024;
    let rtx_hw = json!({
        "phase": "ready",
        "devices": [
            { "name": "Vulkan0", "description": "NVIDIA GeForce RTX 4070", "kind": "gpu", "memory_total": 12 * gib, "memory_free": 10 * gib },
            { "name": "CPU", "description": "CPU", "kind": "cpu", "memory_total": 32 * gib, "memory_free": 20 * gib }
        ]
    });

    let wait_catalog = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp| {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            step_frames(ctx, target, app, 2);
            if !app.downloads_mut().models().is_empty()
                && ctx.accessibility().nodes.iter().any(|(_, n)| {
                    n.role() == Role::Button
                        && n.bounds().is_some_and(|b| b.height() > 10.)
                        && n.label().is_some_and(|l| {
                            l.starts_with("Review download (") || l.starts_with("取得内容を確認（")
                        })
                })
            {
                break;
            }
            assert!(Instant::now() < deadline, "catalog did not finish loading");
        }
    };

    let assert_buttons_inside_dialog = |ctx: &Context, label: &str| {
        let tree = ctx.accessibility();
        let dialog_bounds = tree
            .nodes
            .iter()
            .find_map(|(_, n)| {
                (n.role() == Role::Dialog && n.label() == Some(ng::sidebar::MODELS.to_string().as_str()))
                    .then(|| n.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("{label}: missing Models dialog"));
        for (_, n) in &tree.nodes {
            if n.role() != Role::Button {
                continue;
            }
            let Some(b) = n.bounds() else { continue };
            if b.width() <= 0. || b.height() <= 0. {
                continue;
            }
            // Only inspect buttons vertically inside the visible dialog box.
            if b.y0 >= dialog_bounds.y0 && b.y1 <= dialog_bounds.y1 {
                assert!(
                    b.x0 >= dialog_bounds.x0 - 2. && b.x1 <= dialog_bounds.x1 + 2.,
                    "{label}: button {:?} overflows dialog horizontally: btn={b:?} dialog={dialog_bounds:?}",
                    n.label()
                );
            }
        }
        dialog_bounds
    };

    for (lang, scale, shot_name) in [
        ("ja", 100, "models-ja-100-grid.png"),
        ("en", 100, "models-en-100-grid.png"),
        ("ja", 150, "models-ja-150-highscale.png"),
        ("en", 150, "models-en-150-highscale.png"),
        ("ja", 200, "models-ja-200-highscale.png"),
    ] {
        let _lang = astarot_i18n::testing::use_language(lang);
        let run = TestRealtime::start();
        run.realtime
            .backend()
            .core()
            .config()
            .set("UI_SCALING", json!(scale))
            .unwrap();
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(1280., 860., 1.);
        step_frames(&mut ctx, &mut target, &mut app, 5);
        click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::MODELS.to_string());
        wait_catalog(&mut ctx, &mut target, &mut app);
        app.downloads_mut().set_hardware_for_test(&rtx_hw);
        step_frames(&mut ctx, &mut target, &mut app, 5);
        assert!(sidebar_dialog_open(&ctx, ng::sidebar::MODELS));
        let dialog_bounds = assert_buttons_inside_dialog(&ctx, shot_name);
        save_offscreen_png(&target, shot_name);

        if lang == "ja" && scale == 100 {
            // Check 2-column uniform card alignment: first two visible review buttons share exact y0.
            let review_buttons: Vec<_> = ctx
                .accessibility()
                .nodes
                .iter()
                .filter_map(|(_, n)| {
                    (n.role() == Role::Button
                        && n.label().is_some_and(|l| l.starts_with("取得内容を確認（")))
                    .then(|| n.bounds())
                    .flatten()
                })
                .filter(|b| b.y0 >= dialog_bounds.y0 && b.y1 <= dialog_bounds.y1 && b.height() > 10.)
                .collect();
            assert!(review_buttons.len() >= 4, "expected at least 4 visible cards: {review_buttons:?}");
            assert!(
                (review_buttons[0].y0 - review_buttons[1].y0).abs() <= 1.0,
                "first two cards should align horizontally: {:?}",
                &review_buttons[..2]
            );
            assert!(
                review_buttons[0].x1 < review_buttons[1].x0,
                "first two cards should sit side by side: {:?}",
                &review_buttons[..2]
            );

            // Capture Slot 4 floating variant popover on a card with 3+ other quantizations.
            let slot4_label = ctx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, n)| {
                    (n.role() == Role::Button
                        && n.label().is_some_and(|l| l.contains("他の量子化") && (l.contains("3件") || l.contains("4件")))
                        && n.bounds().is_some_and(|b| b.y0 >= dialog_bounds.y0 && b.y1 <= dialog_bounds.y1))
                    .then(|| n.label().unwrap().to_owned())
                })
                .expect("expected a multi-quant Slot 4 trigger");
            click_access_node(&mut ctx, &mut target, &mut app, &slot4_label);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            save_offscreen_png(&target, "models-ja-100-variants-popover.png");
            // First Escape closes the popover while keeping the Models modal open.
            ctx.input.push_key(Key::Escape);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            assert!(sidebar_dialog_open(&ctx, ng::sidebar::MODELS));

            // Capture Comparison List mode.
            click_access_node(&mut ctx, &mut target, &mut app, &cat::layout::LIST.to_string());
            step_frames(&mut ctx, &mut target, &mut app, 5);
            assert_buttons_inside_dialog(&ctx, "models-ja-100-list.png");
            save_offscreen_png(&target, "models-ja-100-list.png");

            // Switch back to Grid and search for VOICEVOX character "ずんだ", verify Slot 4 hit + staged Escape.
            click_access_node(&mut ctx, &mut target, &mut app, &cat::layout::GRID.to_string());
            step_frames(&mut ctx, &mut target, &mut app, 4);
            let search_bounds = ctx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, n)| {
                    (n.role() == Role::TextInput
                        && n.label() == Some(cat::SEARCH_LABEL.to_string().as_str()))
                    .then(|| n.bounds())
                    .flatten()
                })
                .expect("expected catalog search TextInput");
            let sx = ((search_bounds.x0 + search_bounds.x1) * 0.5) as f32;
            let sy = ((search_bounds.y0 + search_bounds.y1) * 0.5) as f32;
            ctx.input.pointer = Some((sx, sy));
            ctx.input.pressed = true;
            ctx.input.down = true;
            let _ = ctx.frame(&mut target, &mut app);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            let _ = ctx.frame(&mut target, &mut app);
            ctx.input.released = false;
            ctx.input.text.push_str("ずんだ");
            step_frames(&mut ctx, &mut target, &mut app, 5);
            assert!(
                ctx.accessibility()
                    .nodes
                    .iter()
                    .any(|(_, n)| n.label().is_some_and(|l| l.contains("ずんだもん"))),
                "expected VOICEVOX character hit in Slot 4"
            );
            save_offscreen_png(&target, "models-ja-100-search-voicevox.png");

            // Staged Escape: first Escape clears search query, dialog stays open.
            ctx.input.push_key(Key::Escape);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            assert!(sidebar_dialog_open(&ctx, ng::sidebar::MODELS), "first Escape should only clear search");
            assert!(
                !app.downloads_mut().has_active_search_query(),
                "search query should be cleared on first Escape"
            );
            // Second Escape closes the Models modal.
            ctx.input.push_key(Key::Escape);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            assert!(!sidebar_dialog_open(&ctx, ng::sidebar::MODELS), "second Escape should close modal");
        }
        run.shutdown();
    }
}

#[test]
fn sidebar_shortcut_opens_hotkeys_above_resources() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let name = PageId::Hotkeys.label().to_string();
    // Start from the graph for each click. Probe the center and two pixels inside each edge.
    for (width, height, fx, fy) in [
        (870., 654., 0.5, 0.5),
        (870., 654., 0., 0.5),
        (870., 654., 1., 0.5),
        (870., 654., 0.5, 0.),
        (870., 654., 0.5, 1.),
        (640., 480., 0.5, 0.5),
    ] {
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(width, height, 1.);
        step_frames(&mut ctx, &mut target, &mut app, 5);
        let tree = ctx.accessibility();
        let button = |label: &str| tree.nodes.iter().find_map(|(_, n)| {
            (n.role() == Role::Button && n.label() == Some(label)).then(|| n.bounds()).flatten()
        }).unwrap();
        let models = button(&ng::sidebar::MODELS.to_string());
        let shortcut = button(&name);
        assert!(models.y1 <= shortcut.y0);
        assert_eq!((models.x0, models.x1, models.height()), (shortcut.x0, shortcut.x1, shortcut.height()));
        let resources = button(&ng::sidebar::RESOURCES.to_string());
        assert!(shortcut.y1 <= resources.y0);
        assert_eq!((shortcut.x0, shortcut.x1, shortcut.height()), (resources.x0, resources.x1, resources.height()));
        if fx == 0.5 && fy == 0.5 {
            save_offscreen_png(&target, &format!("hotkeys-{width}.png"));
        }
        let x = shortcut.x0 + 2. + (shortcut.width() - 4.) * fx;
        let y = shortcut.y0 + 2. + (shortcut.height() - 4.) * fy;
        click_at(&mut ctx, &mut target, &mut app, x as f32, y as f32);
        assert!(sidebar_dialog_open(&ctx, PageId::Hotkeys.label()), "click at ({x}, {y}) in {shortcut:?}");
        assert!(app.is_graph_workspace());
        assert_ne!(app.settings_frame().page(), PageId::Hotkeys);
        if fx == 0.5 && fy == 0.5 {
            save_offscreen_png(&target, &format!("hotkeys-list-{width}.png"));
        }
        dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
    }
    run.shutdown();
}

#[test]
fn narrow_sidebar_reaches_settings_search_and_the_engine() {
    let _lang=astarot_i18n::testing::use_language("ja");
    let run=TestRealtime::start();
    let mut app=run.build_app();
    let mut ctx=Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target=offscreen_with_jp_fonts(640.,740.,1.);
    step_frames(&mut ctx,&mut target,&mut app,5);
    click_access_node(&mut ctx,&mut target,&mut app,&ng::sidebar::SETTINGS.to_string());
    let field=ctx.accessibility().nodes.iter().find_map(|(_,n)|{
        (n.role()==Role::TextInput && n.label()?.contains("設定を検索")).then(||n.bounds()).flatten()
    }).unwrap();
    assert!(field.x0>=0. && field.x1<=640. && field.y0>=0. && field.y1<=740.);
    click_at(&mut ctx,&mut target,&mut app,field.x0 as f32+14.,field.y0 as f32+12.);
    ctx.input.text="音声認識で使用するエンジン".into();
    step_frames(&mut ctx,&mut target,&mut app,1);
    ctx.input.text.clear();
    step_frames(&mut ctx,&mut target,&mut app,3);
    save_offscreen_png(&target,"settings-search-640.png");
    ctx.input.push_key(Key::Down);
    step_frames(&mut ctx,&mut target,&mut app,2);
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx,&mut target,&mut app,4);
    assert_eq!(app.settings_frame().revealed_setting().map(|e|e.id),Some("transcription.engine"));
    run.shutdown();
}

#[test]
fn drag_saved_workflow_keeps_default_pinned_and_does_not_apply() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let saved = |name: &str| core.save_project(core.default_project().duplicate(name.into())).unwrap();
    let a = saved("字幕A");
    let b = saved("字幕B");
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.,720.,1.);
    step_frames(&mut ctx,&mut target,&mut app,4);
    let tree=ctx.accessibility();
    let center=|row: &str| {
        let r=tree.nodes.iter().find_map(|(_,n)|n.label()?.starts_with(row).then(||n.bounds()).flatten()).unwrap();
        ((r.x0+r.x1) as f32/2.,(r.y0+r.y1) as f32/2.)
    };
    drag_between(&mut ctx,&mut target,&mut app,center("3 / 3"),center("2 / 3"));
    assert_eq!(core.saved_projects(),[b,a]);
    assert_eq!(app.node_graph().current_plan_id(),0);
    assert!(core.running_workflow().is_none());
    run.shutdown();
}

// Expected layout at 100% in logical pixels. The icon column stays centered when the list opens.
const WINDOW_MARGIN: f64 = 12.;
const RAIL_WIDTH: f64 = 54.;

/// What stands in the sidebar: the role, the name and the place of every part of it.
fn sidebar_parts(ctx: &Context, right: f64) -> Vec<(Role, String, [i64; 4])> {
    let place = |r: cpui::accesskit::Rect| [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 10.).round() as i64);
    let tree = ctx.accessibility();
    // The bottom bar starts under the rail.
    let foot = tree.nodes.iter()
        .find_map(|(_, n)| (n.label()? == flow_text::STOP_ALL.to_string()).then(|| n.bounds()).flatten())
        .expect("Stop all").y0;
    tree.nodes
        .iter()
        .filter_map(|(_, n)| {
            let (label, bounds) = (n.label()?, n.bounds()?);
            (bounds.x1 <= right && bounds.y1 <= foot).then(|| (n.role(), label.to_owned(), place(bounds)))
        })
        .collect()
}

fn sidebar_dialog_open(ctx: &Context, key: astarot_i18n::Key) -> bool {
    let title = key.to_string();
    ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(&title))
}

fn dismiss_sidebar_dialog(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    ctx.input.push_key(Key::Escape);
    step_frames(ctx, target, app, 6);
    assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog));
}

fn described_as_open(ctx: &Context, key: astarot_i18n::Key) -> bool {
    let (name, open) = (key.to_string(), ng::sidebar::SELECTED.to_string());
    let tree = ctx.accessibility();
    let (_, button) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(&name)).expect("a page button");
    button.description() == Some(&open)
}

#[test]
fn the_graph_the_resources_and_the_settings_share_one_sidebar() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    run.realtime.config().write(astarot_core::config::keys::UI_LANGUAGE, "ja".to_owned()).unwrap();
    let core = run.realtime.backend().core();
    for name in ["字幕A", "字幕B"] {
        core.save_project(core.default_project().duplicate(name.into())).unwrap();
    }
    let (resources, settings) = (ng::sidebar::RESOURCES, ng::sidebar::SETTINGS);
    for (width, height, sidebar_width) in [(1600., 900., 262.), (1280., 720., 262.), (870., 654., 234.), (640., 480., RAIL_WIDTH)] {
        let right = WINDOW_MARGIN + sidebar_width;
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(width, height, 1.);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        let beside_graph = sidebar_parts(&ctx, right);
        let has = |key: astarot_i18n::Key| beside_graph.iter().any(|(_, label, _)| *label == key.to_string());
        assert!(has(resources) && has(settings), "{width}: {beside_graph:?}");
        if width > 680. {
            assert!(beside_graph.iter().any(|(_, label, _)| label.contains("字幕B")), "{width}: {beside_graph:?}");
        }
        assert!(!described_as_open(&ctx, resources) && !described_as_open(&ctx, settings));

        let viewport = app.node_graph().canvas.viewport;
        save_offscreen_png(&target, &format!("sidebar-{width}.png"));
        for (key, shot) in [(ng::sidebar::MODELS, "models"), (resources, "resources"), (settings, "settings"), (PageId::Hotkeys.label(), "hotkeys")] {
            if key == resources {
                open_resources(&mut ctx, &mut target, &mut app);
            } else {
                click_access_node(&mut ctx, &mut target, &mut app, &key.to_string());
            }
            step_frames(&mut ctx, &mut target, &mut app, 6);
            assert!(sidebar_dialog_open(&ctx, key), "{width}: {shot}");
            let tree = ctx.accessibility();
            for (name, expected) in [(ng::sidebar::CLOSE_DIALOG, 1), (flow_text::STOP_ALL, 0), (voice_ui::MUTE_ROW, 0)] {
                let label = name.to_string();
                assert_eq!(tree.nodes.iter().filter(|(_, n)| n.label() == Some(&label)).count(),
                    expected, "{width}: {shot}: {label}");
            }
            if key == PageId::Hotkeys.label() {
                use astarot_i18n::keys::config_page::hotkeys as labels;
                let tree = ctx.accessibility();
                for heading in [labels::SECTION_LABEL_STOP, labels::SECTION_LABEL_QUICK_CHAT, labels::SECTION_LABEL_TOGGLES] {
                    let title = heading.to_string();
                    assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Heading && n.label() == Some(&title)), "{title}");
                }
                assert!(app.is_graph_workspace());
            }
            assert_eq!(app.node_graph().canvas.viewport, viewport);
            save_offscreen_png(&target, &format!("modal-{shot}-{width}.png"));
            if key == PageId::Hotkeys.label() {
                click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::EDIT_HOTKEYS.to_string());
                step_frames(&mut ctx, &mut target, &mut app, 6);
                assert!(sidebar_dialog_open(&ctx, settings));
                assert_eq!(app.settings_frame().page().id(), "hotkeys");
            }
            dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
            assert_eq!(sidebar_parts(&ctx, right), beside_graph, "{width}: after {shot}");
        }
    }
    run.shutdown();
}

/// How wide and high what is drawn in `area` is, apart from the ground, which its corner shows.
fn drawn_size(target: &Offscreen, area: cpui::accesskit::Rect) -> (i32, i32) {
    let shot = target.snapshot();
    let pixel = |x: i32, y: i32| shot.pixels[y as usize * shot.width as usize + x as usize];
    let (left, right, top, bottom) = (area.x0.ceil() as i32, area.x1 as i32, area.y0.ceil() as i32, area.y1 as i32);
    let ground = pixel(left + 1, top + 1);
    let inked = |x: i32, y: i32| pixel(x, y) != ground;
    let columns: Vec<_> = (left..right).filter(|&x| (top..bottom).any(|y| inked(x, y))).collect();
    let rows: Vec<_> = (top..bottom).filter(|&y| (left..right).any(|x| inked(x, y))).collect();
    let span = |marks: &[i32]| marks.first().zip(marks.last()).map_or(0, |(first, last)| last - first + 1);
    (span(&columns), span(&rows))
}

/// [`drawn_size`] of `icon` in a box with this side.
fn icon_size(icon: cpui::IconName, side: f32) -> (i32, i32) {
    struct Icon(cpui::IconName, f32);
    impl App for Icon {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (icon, side) = (self.0, self.1);
            ui.canvas(48., 48.).paint(|p| {
                let at = (48. - side) / 2.;
                p.icon(icon, cpui::Rect::new(at, at, side, side), p.theme().foreground);
            });
        }
    }
    let mut target = Offscreen::new(48., 48., 1.).unwrap();
    let _ = Context::new(SegalTheme::lilac().to_cpui_theme()).frame(&mut target, &mut Icon(icon, side));
    drawn_size(&target, cpui::accesskit::Rect::new(0., 0., 48., 48.))
}

#[test]
fn every_icon_of_the_sidebar_has_one_size_and_every_icon_of_the_bottom_bar_another() {
    use cpui::IconName;
    let _lang = astarot_i18n::testing::use_language("ja");
    let check_named = |target: &Offscreen, ctx: &Context, name: &str, icon: IconName, side: f32, at: &str| {
        let tree = ctx.accessibility();
        let bounds = tree.nodes.iter().find_map(|(_, n)| (n.role() == Role::Button && n.label() == Some(name)).then(|| n.bounds()).flatten());
        let r = bounds.unwrap_or_else(|| panic!("{at}: no {name}"));
        // The icon of a button with its name stands in the middle of the rail.
        let x = if r.width() > 200. { WINDOW_MARGIN + RAIL_WIDTH / 2. } else { (r.x0 + r.x1) / 2. };
        let y = (r.y0 + r.y1) / 2.;
        // The arrow of the heading stands in the rounded end of the ground under the pointer.
        let end = name == ng::sidebar::FOLD_LIST.to_string();
        let most = if end { 26. } else { 48. };
        let (w, h) = (r.width().min(if r.width() > 200. { 32. } else { most }) / 2., r.height().min(most) / 2.);
        let (drawn, wanted) = (drawn_size(target, cpui::accesskit::Rect::new(x - w, y - h, x + w, y + h)), icon_size(icon, side));
        // The place of an icon in its button may round either edge.
        let close = (drawn.0 - wanted.0).abs() <= 1 && (drawn.1 - wanted.1).abs() <= 1;
        assert!(close, "{at}: {name} is {drawn:?}, not {wanted:?}");
    };
    let check = |target: &Offscreen, ctx: &Context, key: astarot_i18n::Key, icon: IconName, side: f32, at: &str| {
        check_named(target, ctx, &key.to_string(), icon, side, at);
    };
    for (percent, side, bar) in [(100, 16., 20.), (150, 20., 24.), (200, 20., 24.)] {
        // Without a workflow of the user's own, so that the setup card is there.
        let run = TestRealtime::isolated(false, |_| {});
        run.realtime.config().write(astarot_core::config::keys::UI_SCALING, percent).unwrap();
        // Wide enough for the names at every size.
        run.realtime.config().write(astarot_core::config::keys::WORKFLOW_SIDEBAR_WIDTH, 274).unwrap();
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(1280., 900., 1.);
        step_frames(&mut ctx, &mut target, &mut app, 8);
        if app.first_run_mut().is_open() {
            ctx.input.push_key(Key::Escape);
            step_frames(&mut ctx, &mut target, &mut app, 4);
        }
        let both = [
            (ng::sidebar::MODELS, IconName::Cube, side),
            (PageId::Hotkeys.label(), IconName::Keyboard, side),
            (ng::sidebar::RESOURCES, IconName::Layers, side),
            (ng::sidebar::SETTINGS, IconName::Settings, side),
            (ng::NOTIFICATIONS, IconName::Bell, bar),
            (voice_ui::MUTE_ROW, IconName::VolumeHigh, bar),
            // Nothing but the square: a ground of its own would be as large as the button.
            (flow_text::STOP_ALL, IconName::Stop, bar),
        ];
        // Keep the keyboard's ring off the button that folds the sidebar.
        click_at(&mut ctx, &mut target, &mut app, 700., 700.);
        let open = [
            (ng::sidebar::COLLAPSE, IconName::Sidebar, side),
            (ng::sidebar::FIND, IconName::Search, side),
            (ng::sidebar::FOLD_LIST, IconName::ChevronUp, side),
        ];
        for (key, icon, side) in both.into_iter().chain(open) {
            check(&target, &ctx, key, icon, side, &format!("{percent}% open"));
        }
        check_named(&target, &ctx, &setup_card::name(&ctx), IconName::ChevronDown, side, &format!("{percent}% setup folded"));
        setup_card::unfold(&mut ctx, &mut target, &mut app);
        click_at(&mut ctx, &mut target, &mut app, 700., 700.);
        check_named(&target, &ctx, &setup_card::name(&ctx), IconName::ChevronUp, side, &format!("{percent}% setup open"));
        check(&target, &ctx, ng::sidebar::CLOSE_SETUP, IconName::Close, side, &format!("{percent}% setup open"));
        click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::COLLAPSE.to_string());
        click_at(&mut ctx, &mut target, &mut app, 700., 700.);
        ctx.input.pointer = None;
        step_frames(&mut ctx, &mut target, &mut app, 12);
        // The icon of the workflows has its mark over it: `rail.rs` looks at that one.
        for (key, icon, side) in both.into_iter().chain([(ng::sidebar::EXPAND, IconName::Sidebar, side)]) {
            check(&target, &ctx, key, icon, side, &format!("{percent}% folded"));
        }

        // The bar has room for its icons at the same size in a narrow window.
        for width in [1280., 860., 600., 400.] {
            let mut host = sidebar_host(&run);
            host.theme = host.theme.with_ui_scaling(percent);
            host.width = width;
            let mut ctx = Context::new(host.theme.to_cpui_theme());
            let mut target = offscreen_with_jp_fonts(width, host.height, 1.);
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            save_offscreen_png(&target, &format!("bar-{width}-{percent}.png"));
            let at = format!("{percent}% {width} px");
            for (key, icon) in [(ng::NOTIFICATIONS, IconName::Bell), (flow_text::STOP_ALL, IconName::Stop)] {
                check(&target, &ctx, key, icon, bar, &at);
            }
        }
        run.shutdown();
    }
}

#[test]
fn the_page_buttons_stand_one_above_the_other_open_and_folded() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let button = |ctx: &Context, key: astarot_i18n::Key| {
        let name = key.to_string();
        let tree = ctx.accessibility();
        tree.nodes.iter().find_map(|(_, n)| (n.role() == Role::Button && n.label() == Some(&name)).then(|| n.bounds()).flatten())
    };
    // The room a workflow's row takes: its name, and its switch to the end of the row.
    let row = |ctx: &Context| {
        let tree = ctx.accessibility();
        tree.nodes.iter().find_map(|(_, n)| (n.role() == Role::Button && n.label()?.starts_with("1 / ")).then(|| n.bounds()).flatten()).expect("a workflow")
    };
    for percent in [100, 150, 200] {
        run.realtime.config().write(astarot_core::config::keys::UI_SCALING, percent).unwrap();
        run.realtime.config().write(astarot_core::config::keys::WORKFLOW_SIDEBAR_WIDTH, 274).unwrap();
        for screen in [None, Some(ng::sidebar::RESOURCES), Some(ng::sidebar::SETTINGS)] {
            let mut app = run.build_app();
            let mut ctx = Context::new(app.theme().to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = offscreen_with_jp_fonts(1280., 900., 1.);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            if let Some(screen) = screen {
                click_access_node(&mut ctx, &mut target, &mut app, &screen.to_string());
                assert!(sidebar_dialog_open(&ctx, screen));
                dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
            }
            let mut places = Vec::new();
            for fold in [ng::sidebar::COLLAPSE, ng::sidebar::EXPAND] {
                let at = format!("{percent}%, {screen:?}, {fold}");
                let toggle = button(&ctx, fold).unwrap_or_else(|| panic!("{at}: no fold button"));
                let pages = [ng::sidebar::MODELS, PageId::Hotkeys.label(), ng::sidebar::RESOURCES, ng::sidebar::SETTINGS].map(|key| button(&ctx, key).expect("a page button"));
                assert!(pages.windows(2).all(|pair| pair[1].y0 >= pair[0].y1), "{at}: {pages:?}");
                for page in pages {
                    if fold == ng::sidebar::COLLAPSE {
                        // With its name beside the icon, as wide as the rows of the workflows.
                        let row = row(&ctx);
                        assert!(page.x0 == row.x0 && page.x1 > row.x1 + 30., "{at}: {page:?} is not a row as {row:?}");
                        let words = drawn_size(&target, cpui::accesskit::Rect::new(toggle.x1 - 2., page.y0, page.x1 - 4., page.y1));
                        assert!(words.0 >= 24 && words.1 >= 10, "{at}: no name beside the icon, {words:?}");
                    } else {
                        assert!((page.x0 + page.x1 - toggle.x0 - toggle.x1).abs() <= 1., "{at}: {page:?} is not under {toggle:?}");
                    }
                }
                places.push(pages.map(|page| (page.y0, page.y1)));
                click_access_node(&mut ctx, &mut target, &mut app, &fold.to_string());
            }
            assert_eq!(places[0], places[1], "{percent}%, {screen:?}: folding moves a button");
        }
    }
    run.shutdown();
}

#[test]
fn the_resources_and_the_settings_stay_inside_the_smallest_window() {
    for language in ["ja", "en"] {
        let _lang = astarot_i18n::testing::use_language(language);
        let run = TestRealtime::start();
        for screen in [ng::sidebar::MODELS, ng::sidebar::RESOURCES, ng::sidebar::SETTINGS] {
            let mut app = run.build_app();
            let mut ctx = Context::new(app.theme().to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            click_access_node(&mut ctx, &mut target, &mut app, &screen.to_string());
            for width in [870., 640., 400.] {
                let mut target = offscreen_with_jp_fonts(width, 600., 1.);
                step_frames(&mut ctx, &mut target, &mut app, 6);
                let tree = ctx.accessibility();
                // The panes end where the sidebar's edge begins on the other side.
                let out = tree.nodes.iter().find(|(_, n)| n.bounds().is_some_and(|r| r.x1 > f64::from(width) - 11.5));
                assert!(out.is_none(), "{language}, {screen:?} at {width}: {out:?}");
            }
        }
        run.shutdown();
    }
}

#[test]
fn the_sidebar_keeps_its_scroll_and_the_keyboard_from_screen_to_screen() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    for number in 1..=30 {
        core.save_project(core.default_project().duplicate(format!("字幕{number:02}"))).unwrap();
    }
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    let row = |ctx: &Context, name: &str| {
        ctx.accessibility().nodes.iter().find_map(|(_, n)| n.label()?.contains(name).then(|| n.bounds()).flatten()).map(|r| r.y0)
    };
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let before = row(&ctx, "字幕05").expect("a row in sight");
    ctx.input.pointer = Some((147., 300.));
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.scroll = 120.;
    step_frames(&mut ctx, &mut target, &mut app, 40);
    ctx.input.pointer = None;
    let scrolled = row(&ctx, "字幕05").expect("still in sight");
    assert!(scrolled < before - 50., "{before} → {scrolled}");

    // The keyboard opens the settings and then the resources, and stays on the button it pressed.
    let focused = |ctx: &Context| {
        let tree = ctx.accessibility();
        tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label().map(str::to_owned))
    };
    for (key, back) in [(ng::sidebar::SETTINGS, false), (ng::sidebar::RESOURCES, true), (ng::sidebar::SETTINGS, false)] {
        let name = key.to_string();
        for _ in 0..200 {
            if focused(&ctx).as_ref() == Some(&name) {
                break;
            }
            ctx.input.shift = back;
            ctx.input.push_key(cpui::Key::Tab);
            step_frames(&mut ctx, &mut target, &mut app, 1);
            ctx.input.shift = false;
        }
        assert_eq!(focused(&ctx), Some(name.clone()), "Tab reaches the button");
        let place = row(&ctx, "字幕05");
        ctx.input.push_key(cpui::Key::Enter);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        assert!(sidebar_dialog_open(&ctx, key), "{name}");
        dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
        assert_eq!(focused(&ctx), Some(name.clone()), "the keyboard stays where it was");
        assert_eq!(row(&ctx, "字幕05"), place, "{name}: the list stays where it was");
    }
    run.shutdown();
}

#[test]
fn workflows_are_available_again_after_closing_sidebar_dialogs() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let saved = core.save_project(core.default_project().duplicate("字幕A".into())).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    let settings = ng::sidebar::SETTINGS.to_string();
    let shows_graph = |ctx: &Context| {
        let fit = ng::FIT_VIEW.to_string();
        ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&fit))
    };
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(shows_graph(&ctx));

    click_access_node(&mut ctx, &mut target, &mut app, &settings);
    assert!(sidebar_dialog_open(&ctx, ng::sidebar::SETTINGS));
    dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
    click_access_node(&mut ctx, &mut target, &mut app, "字幕A");
    assert!(shows_graph(&ctx), "a row opens the graph of its workflow");
    assert_eq!(app.node_graph().current_plan_id(), saved.id);
    assert!(core.running_workflow().is_none(), "opening a workflow starts nothing");

    // Closing the settings leaves the active workflow untouched.
    let other = core.save_project(core.default_project().duplicate("字幕B".into())).unwrap();
    assert!(core.activate_workflow(other.clone(), core.revoke_delivery()));
    click_access_node(&mut ctx, &mut target, &mut app, &settings);
    dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
    let switch = ctx
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Switch && n.label() == Some(&saved.name)).then(|| n.bounds()).flatten())
        .expect("the switch of the workflow");
    let (x, y) = middle(switch);
    click_at(&mut ctx, &mut target, &mut app, x, y);
    let asks = |ctx: &Context| {
        asks_to_switch(ctx, &other.name, &saved.name)
    };
    assert!(asks(&ctx), "the question names both workflows");
    ctx.input.push_key(cpui::Key::Escape);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(!asks(&ctx) && shows_graph(&ctx));
    assert_eq!(core.running_workflow().map(|p| p.id), Some(other.id));

    // A new workflow starts from the settings as it does from the resources: on the graph.
    for page in [&settings, &ng::sidebar::RESOURCES.to_string()] {
        click_access_node(&mut ctx, &mut target, &mut app, page);
        assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog && n.label() == Some(page)), "{page}");
        dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
        click_access_node(&mut ctx, &mut target, &mut app, &ng::stage2::NEW_WORKFLOW.to_string());
        assert!(app.node_graph().template_dialog.open, "{page}");
        ctx.input.push_key(cpui::Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        assert!(!app.node_graph().template_dialog.open && shows_graph(&ctx), "{page}");
    }
    assert_eq!(core.saved_projects().len(), 2);
    run.shutdown();
}

/// The view commands over the canvas from the top: zoom in, the zoom with its reset, zoom out, fit,
/// the selection in the middle and the menu of how the canvas moves.
fn view_tools(ctx: &Context) -> [cpui::accesskit::Node; 6] {
    let tree = ctx.accessibility();
    [ng::ZOOM_IN, ng::RESET_ZOOM, ng::ZOOM_OUT, ng::FIT_VIEW, ng::CENTER_SELECTION, ng::view::OPTIONS].map(|name| {
        let name = name.to_string();
        let mut found = tree.nodes.iter().filter(|(_, n)| {
            n.role() == Role::Button
                && n.label().is_some_and(|label| label == name || label.ends_with(&format!("% · {name}")))
        });
        let node = found.next().unwrap_or_else(|| panic!("missing {name}")).1.clone();
        assert!(found.next().is_none(), "{name} is shown twice");
        node
    })
}

fn view_tool_bounds(ctx: &Context) -> [cpui::accesskit::Rect; 6] {
    view_tools(ctx).map(|node| node.bounds().unwrap())
}

/// Whether the open workflow has changes to save.
fn can_save(ctx: &Context) -> bool {
    let name = flow_text::SAVE_PLAN.to_string();
    ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some(&name) && !n.is_disabled())
}

/// Where Fit shows the graph in what a panel leaves of the canvas: beside the view commands.
fn fit_area(graph: &NodeGraphView, (w, h): (f32, f32)) -> cpui::Rect {
    let (vp, whole) = (graph.canvas.viewport, cpui::Rect::new(0., 0., w, h));
    let beside = match graph.metrics.tools_rect {
        Some(strip) if strip.h > strip.w => cpui::Rect { x: strip.x + strip.w - vp.x, w: w - (strip.x + strip.w - vp.x), ..whole },
        Some(strip) => cpui::Rect { h: strip.y - vp.y, ..whole },
        None => whole,
    };
    if beside.w.min(beside.h) < 64. { whole } else { beside }
}

/// Every card stands whole in `free` of the canvas, clear of the view commands.
fn assert_all_cards_show(graph: &NodeGraphView, nodes: &[GraphNode], free: (f32, f32), case: &str) {
    let camera = graph.canvas.camera;
    let area = fit_area(graph, free);
    for node in nodes {
        let (x, y) = camera.graph_to_local(node.xy[0] as f32, node.xy[1] as f32);
        let (w, h) = (node.card_width() as f32 * camera.zoom, astarot_ui::node_graph::canvas::node_card_size(&node.kind).1 * camera.zoom);
        assert!(x >= area.x && y >= area.y && x + w <= area.x + area.w && y + h <= area.y + area.h, "{case}: {} at {x} {y} by {w} {h} in {area:?}", node.id);
    }
}

/// The percentage on the reset command.
fn shown_zoom(ctx: &Context) -> i32 {
    let [_, reset, ..] = view_tools(ctx);
    reset.label().unwrap().split_once('%').unwrap().0.parse().unwrap()
}

fn middle(r: cpui::accesskit::Rect) -> (f32, f32) {
    (((r.x0 + r.x1) / 2.) as f32, ((r.y0 + r.y1) / 2.) as f32)
}

#[test]
fn the_graph_shows_each_wheel_step_without_waiting_for_another_frame() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    GraphViewState { wheel_zoom: false, ..Default::default() }
        .save(&run.realtime.config().environment().state_dir).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let vp = app.node_graph().canvas.viewport;
    let mic = |ctx: &Context| ctx.accessibility().nodes.iter().find_map(|(_, node)| {
        (node.role() == Role::Button && node.label()?.contains("01 マイク")).then(|| node.bounds()).flatten()
    }).expect("visible microphone");
    app.node_graph_mut().canvas.camera = Camera { zoom: 1., pan_x: 40., pan_y: 60. };
    // Hold the pointer over empty space, so a change of hover cannot mask a missed frame.
    // Zoom near the left edge to keep the whole card inside the viewport.
    ctx.input.pointer = Some((vp.x + 80., vp.y + 18.));
    step_frames(&mut ctx, &mut target, &mut app, 3);
    let initial = mic(&ctx);
    for i in 1..=3 {
        ctx.input.scroll = -8.;
        ctx.input.scroll_x = 4.;
        next_frame(&mut ctx, &mut target, &mut app);
        let at = mic(&ctx);
        assert_eq!((at.x0, at.y0), (initial.x0 - f64::from(i * 4), initial.y0 + f64::from(i * 8)));
    }
    ctx.input.command = true;
    for i in 1..=3 {
        ctx.input.scroll = -12.;
        next_frame(&mut ctx, &mut target, &mut app);
        let camera = app.node_graph().canvas.camera;
        assert!(camera.zoom > 1., "step {i}");
        assert!((mic(&ctx).width() - initial.width() * f64::from(camera.zoom)).abs() < 0.1);
        assert_eq!(shown_zoom(&ctx), camera.zoom_percent());
    }
    run.shutdown();
}

#[test]
fn a_pan_includes_motion_delivered_with_the_button_release() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let vp = app.node_graph().canvas.viewport;
    let start = (vp.x + 420., vp.y + 18.);
    app.node_graph_mut().canvas.camera = Camera { zoom: 1., pan_x: 40., pan_y: 60. };
    for middle in [false, true] {
        let before = app.node_graph().canvas.camera;
        ctx.input.pointer = Some(start);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        (ctx.input.pressed, ctx.input.down) = (!middle, !middle);
        (ctx.input.middle_pressed, ctx.input.middle_down) = (middle, middle);
        next_frame(&mut ctx, &mut target, &mut app);
        ctx.input.pointer = Some((start.0 + 8., start.1 + 4.));
        next_frame(&mut ctx, &mut target, &mut app);
        ctx.input.pointer = Some((start.0 + 26., start.1 + 15.));
        (ctx.input.down, ctx.input.released) = (false, !middle);
        (ctx.input.middle_down, ctx.input.middle_released) = (false, middle);
        next_frame(&mut ctx, &mut target, &mut app);
        let after = app.node_graph().canvas.camera;
        assert_eq!((after.pan_x - before.pan_x, after.pan_y - before.pan_y), (26., 15.));
    }
    run.shutdown();
}

#[test]
fn view_commands_and_other_ways_to_zoom_share_the_camera() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app_with_motion(false);
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let percent = |app: &SettingsApp| app.node_graph().canvas.camera.zoom_percent();
    let stop = |ctx: &Context| {
        let name = flow_text::STOP_ALL.to_string();
        ctx.accessibility().nodes.iter().find(|(_, n)| n.label() == Some(&name)).unwrap().1.bounds().unwrap()
    };
    let (places, stop_place) = (view_tool_bounds(&ctx), stop(&ctx));
    assert_eq!(shown_zoom(&ctx), percent(&app));
    let click = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, tool: usize| {
        let (x, y) = middle(view_tool_bounds(ctx)[tool]);
        click_at(ctx, target, app, x, y);
        assert_eq!(shown_zoom(ctx), app.node_graph().canvas.camera.zoom_percent());
        assert_eq!((view_tool_bounds(ctx), stop(ctx)), (places, stop_place), "a change of the digits moved a control");
    };

    // Reset must find the workflow even after the camera has moved far away.
    app.node_graph_mut().canvas.camera.pan_x = -20_000.;
    click(&mut ctx, &mut target, &mut app, 1);
    let canvas = &app.node_graph().canvas;
    assert_eq!(canvas.camera.zoom, 1.);
    let vp = canvas.viewport;
    let project = run.realtime.backend().core().default_project();
    assert!(project.graph.nodes.iter().any(|node| {
        let card = canvas.card(node);
        let (x, y) = canvas.camera.graph_to_local(card.x + card.w * 0.5, card.y + card.h * 0.5);
        (0.0..vp.w).contains(&x) && (0.0..vp.h).contains(&y)
    }), "reset left every node off screen");
    // Incremental zoom keeps the middle of the canvas in place.
    let center = app.node_graph().canvas.camera.local_to_graph(vp.w / 2., vp.h / 2.);
    click(&mut ctx, &mut target, &mut app, 0);
    assert_eq!(percent(&app), 110);
    // The step back lands on exactly 100% again.
    click(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(app.node_graph().canvas.camera.zoom, 1.);
    click(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(percent(&app), 91);
    let kept = app.node_graph().canvas.camera.local_to_graph(vp.w / 2., vp.h / 2.);
    assert!((kept.0 - center.0).abs() < 0.1 && (kept.1 - center.1).abs() < 0.1, "{center:?} -> {kept:?}");

    // A step from a zoom the wheel left close by lands on 100% too.
    app.node_graph_mut().canvas.camera.zoom = 0.904;
    click(&mut ctx, &mut target, &mut app, 0);
    assert_eq!(app.node_graph().canvas.camera.zoom, 1.);
    click(&mut ctx, &mut target, &mut app, 2);

    // The wheel, the keys and a restored view reach the same number.
    ctx.input.pointer = Some((vp.x + 330., vp.y + 230.));
    ctx.input.scroll = 30.;
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.scroll = 0.;
    ctx.input.pointer = None;
    step_frames(&mut ctx, &mut target, &mut app, 3);
    let wheel = percent(&app);
    assert_ne!(wheel, 91);
    assert_eq!(shown_zoom(&ctx), wheel);
    let stepped = (app.node_graph().canvas.camera.zoom * 110.).round() as i32;
    app.node_graph_mut().canvas.request_focus_node("in.mic".into());
    step_frames(&mut ctx, &mut target, &mut app, 2);
    ctx.input.text = "+".into();
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.text.clear();
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!((percent(&app), shown_zoom(&ctx)), (stepped, stepped));
    app.node_graph_mut().canvas.camera.zoom = 0.73;
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert_eq!(shown_zoom(&ctx), 73);
    save_offscreen_png(&target, "view-tools-73.png");

    // Fit glides until every node shows, with the number, and hands the keyboard to one, so the
    // arrow keys go on from there.
    let nodes = run.realtime.backend().core().default_project().graph.nodes;
    let fitted = app.node_graph().canvas.fitting(&nodes, fit_area(app.node_graph(), (vp.w, vp.h)));
    click(&mut ctx, &mut target, &mut app, 3);
    let gliding = percent(&app);
    assert!(gliding < 73 && gliding > fitted.zoom_percent(), "{gliding} {fitted:?}");
    // It asks for its frames itself, until it is there.
    let mut frames = 0;
    loop {
        ctx.input.time = ctx.input.time.map(|now| now + Duration::from_millis(16));
        if !ctx.frame(&mut target, &mut app).repaint {
            break;
        }
        frames += 1;
        assert!(frames < 60, "still moving");
    }
    assert_eq!(app.node_graph().canvas.camera, fitted);
    assert_eq!(shown_zoom(&ctx), fitted.zoom_percent());
    assert!(focused_label(&ctx).contains("マイク"), "{}", focused_label(&ctx));
    assert_all_cards_show(app.node_graph(), &nodes, (vp.w, vp.h), "at 100%");

    // The wheel takes over a glide where it is.
    click(&mut ctx, &mut target, &mut app, 1);
    click(&mut ctx, &mut target, &mut app, 3);
    let gliding = app.node_graph().canvas.camera.zoom;
    assert!(gliding > fitted.zoom);
    ctx.input.pointer = Some((vp.x + 330., vp.y + 230.));
    ctx.input.scroll = -24.;
    next_frame(&mut ctx, &mut target, &mut app);
    ctx.input.scroll = 0.;
    let taken = app.node_graph().canvas.camera;
    assert!(taken.zoom > gliding * 0.9, "{gliding} -> {taken:?}");
    step_frames(&mut ctx, &mut target, &mut app, 30);
    assert_eq!(app.node_graph().canvas.camera, taken);
    ctx.input.pointer = None;

    // The next start shows the view the commands left, also when the app closes during a glide or
    // when a press on the canvas stopped one.
    for (tool, press) in [(0, false), (3, false), (1, false), (3, true)] {
        click(&mut ctx, &mut target, &mut app, tool);
        if press {
            click_at(&mut ctx, &mut target, &mut app, vp.x + 8., vp.y + 8.);
            step_frames(&mut ctx, &mut target, &mut app, 30);
            assert!(percent(&app) > fitted.zoom_percent());
        }
        let left = if tool == 3 && !press { fitted.zoom_percent() } else { percent(&app) };
        let mut again = run.build_app();
        let mut ctx = Context::new(again.theme().to_cpui_theme());
        step_frames(&mut ctx, &mut target, &mut again, 4);
        assert_eq!((shown_zoom(&ctx), percent(&again)), (left, left));
    }
    run.shutdown();
}

#[test]
fn a_press_or_the_wheel_stops_a_glide_even_where_the_camera_stays() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    // Too wide for the smallest zoom of the user's: Fit goes under it, before and after.
    let mut wide = core.default_project().duplicate("広い".into());
    wide.graph.nodes.iter_mut().find(|n| n.id == "out.audio").unwrap().xy = [6000, 0];
    core.save_project(wide).unwrap();
    let mut app = run.build_app_with_motion(false);
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    click_access_node(&mut ctx, &mut target, &mut app, "2 / 2");
    step_frames(&mut ctx, &mut target, &mut app, 3);
    let node = core.saved_projects().remove(0).graph.nodes.into_iter().find(|n| n.id == "in.mic").unwrap();
    let vp = app.node_graph().canvas.viewport;
    let fitted = app.node_graph().canvas.camera;
    assert!(fitted.zoom_percent() < 22, "{fitted:?}");

    for press in [false, true] {
        // The switch of the first node is on screen, and stays there while the view glides.
        let start = Camera { pan_x: 200. - node.xy[0] as f32 * fitted.zoom, pan_y: 200. - node.xy[1] as f32 * fitted.zoom, ..fitted };
        app.node_graph_mut().canvas.camera = start;
        step_frames(&mut ctx, &mut target, &mut app, 2);
        let (x, y) = middle(view_tool_bounds(&ctx)[3]);
        click_at(&mut ctx, &mut target, &mut app, x, y);
        let gliding = app.node_graph().canvas.camera;
        assert!(gliding != start && gliding != fitted, "{gliding:?}");
        if press {
            let (x, y) = gliding.graph_to_local(node.xy[0] as f32 + 250., node.xy[1] as f32 + 26.);
            click_at(&mut ctx, &mut target, &mut app, vp.x + x, vp.y + y);
            assert_eq!(app.node_graph().selected_node_id(), None);
            assert!(can_save(&ctx), "the switch was pressed");
        } else {
            ctx.input.pointer = Some((vp.x + 330., vp.y + 330.));
            ctx.input.scroll = 24.;
            next_frame(&mut ctx, &mut target, &mut app);
            ctx.input.scroll = 0.;
            ctx.input.pointer = None;
        }
        let taken = app.node_graph().canvas.camera;
        assert!(taken != fitted, "{press}");
        step_frames(&mut ctx, &mut target, &mut app, 30);
        assert_eq!(app.node_graph().canvas.camera, taken, "{press}");
        // The view to come back to is this one, not the end of the glide.
        let mut again = run.build_app_with_motion(false);
        let mut ctx = Context::new(again.theme().to_cpui_theme());
        step_frames(&mut ctx, &mut target, &mut again, 4);
        let kept = again.node_graph().canvas.camera;
        assert!((kept.pan_x - taken.pan_x).abs() < 0.5 && (kept.pan_y - taken.pan_y).abs() < 0.5, "{press} {taken:?} {kept:?}");
    }
    run.shutdown();
}

/// The two choices in the menu of the view commands while it is open: the wheel and the flow.
fn view_options(ctx: &Context) -> Option<[cpui::accesskit::Node; 2]> {
    let tree = ctx.accessibility();
    let item = |names: &[astarot_i18n::Key]| {
        let names: Vec<_> = names.iter().map(|key| key.to_string()).collect();
        tree.nodes.iter().find(|(_, n)| n.toggled().is_some() && n.label().is_some_and(|label| names.iter().any(|name| label == name)))
            .map(|(_, n)| n.clone())
    };
    Some([item(&[ng::view::WHEEL_ZOOMS])?, item(&[ng::view::FLOW, ng::view::FLOW_STILL])?])
}

#[test]
fn the_wheel_and_the_flow_are_chosen_in_the_menu_of_the_view_and_are_kept() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app_with_motion(false);
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let (places, vp) = (view_tool_bounds(&ctx), app.node_graph().canvas.viewport);
    assert!(places.windows(2).all(|pair| pair[0].y1 <= pair[1].y0) && places[0].y0 > f64::from(vp.y));

    let wheel = |ctx: &mut Context, app: &mut SettingsApp| {
        let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
        let before = app.node_graph().canvas.camera;
        ctx.input.pointer = Some((vp.x + 330., vp.y + 230.));
        ctx.input.scroll = 24.;
        step_frames(ctx, &mut target, app, 1);
        ctx.input.scroll = 0.;
        step_frames(ctx, &mut target, app, 2);
        let after = app.node_graph().canvas.camera;
        (after.zoom != before.zoom, after.pan_y - before.pan_y)
    };
    let open = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp| {
        let (x, y) = middle(places[5]);
        click_at(ctx, target, app, x, y);
        step_frames(ctx, target, app, 2);
        view_options(ctx).expect("the menu is open")
    };
    let on = |items: &[cpui::accesskit::Node; 2]| items.each_ref().map(|item| item.toggled() == Some(cpui::accesskit::Toggled::True));
    assert!(wheel(&mut ctx, &mut app).0);
    assert_eq!(view_options(&ctx), None);
    // Each choice takes effect and is there again after a restart. The graph under the menu, which
    // reaches over the canvas, does not see the press.
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    for (at, now) in [(0, [false, true]), (1, [false, false])] {
        let items = open(&mut ctx, &mut target, &mut app);
        if at == 0 {
            save_offscreen_png(&target, "view-options.png");
        }
        let (x, y) = middle(items[at].bounds().unwrap());
        assert!(x > vp.x && x < vp.x + vp.w && y > vp.y && y < vp.y + vp.h);
        // Put a node under the item to press.
        let node = run.realtime.backend().core().default_project().graph.nodes.into_iter().find(|n| n.id == "in.mic").unwrap();
        let camera = &mut app.node_graph_mut().canvas.camera;
        camera.pan_x = x - vp.x - (node.xy[0] as f32 + 90.) * camera.zoom;
        camera.pan_y = y - vp.y - (node.xy[1] as f32 + 62.) * camera.zoom;
        let camera = *camera;
        step_frames(&mut ctx, &mut target, &mut app, 2);
        click_at(&mut ctx, &mut target, &mut app, x, y);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        assert_eq!(app.node_graph().canvas.camera, camera);
        assert_eq!((app.node_graph().selected_node_id(), &app.node_graph().drawer), (None, &DetailDrawer::Closed));
        assert_eq!(view_tool_bounds(&ctx), places);
        // The menu stays open for the other choice.
        assert_eq!(view_options(&ctx).as_ref().map(on), Some(now));
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 3);
        assert_eq!(view_options(&ctx), None);
        let mut again = run.build_app_with_motion(false);
        let mut ctx = Context::new(again.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        step_frames(&mut ctx, &mut target, &mut again, 4);
        assert_eq!(on(&open(&mut ctx, &mut target, &mut again)), now);
        assert_eq!(again.node_graph().canvas.animate_active_edges, now[1]);
    }
    let (zoomed, moved) = wheel(&mut ctx, &mut app);
    assert_eq!((zoomed, moved), (false, -24.));
    run.shutdown();
}

#[test]
fn view_commands_work_by_keyboard_and_say_why_they_stop_at_the_limits() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let mut order = Vec::new();
    for (at, limit, reason) in [(0, 180, ng::ZOOM_AT_MAX), (2, 22, ng::ZOOM_AT_MIN)] {
        let name = view_tools(&ctx)[at].label().unwrap().to_owned();
        for _ in 0..60 {
            ctx.input.push_key(Key::Tab);
            step_frames(&mut ctx, &mut target, &mut app, 2);
            order.push(focused_label(&ctx));
            if order.last() == Some(&name) {
                break;
            }
        }
        for _ in 0..26 {
            ctx.input.push_key(Key::Enter);
            step_frames(&mut ctx, &mut target, &mut app, 3);
        }
        assert_eq!(app.node_graph().canvas.camera.zoom_percent(), limit);
        assert_eq!(shown_zoom(&ctx), limit);
        // The keyboard stays on the command, which now gives the reason.
        assert_eq!(focused_label(&ctx), name);
        let tool = &view_tools(&ctx)[at];
        assert!(tool.is_disabled());
        assert_eq!(tool.description(), Some(reason.to_string().as_str()));
        step_frames(&mut ctx, &mut target, &mut app, 12);
        save_offscreen_png(&target, &format!("view-tools-limit-{limit}.png"));
    }
    // Tab goes down the column: the percentage stands between the two steps.
    let end = order.len();
    assert!(order[end - 2].ends_with(&format!("% · {}", ng::RESET_ZOOM)), "{order:?}");
    ctx.input.shift = true;
    ctx.input.push_key(Key::Tab);
    step_frames(&mut ctx, &mut target, &mut app, 2);
    ctx.input.shift = false;
    ctx.input.push_key(Key::Space);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    assert_eq!(shown_zoom(&ctx), 100);
    // Reduced motion shows the whole graph at once, without waiting for more input.
    for _ in 0..2 {
        ctx.input.push_key(Key::Tab);
        step_frames(&mut ctx, &mut target, &mut app, 2);
    }
    assert_eq!(focused_label(&ctx), ng::FIT_VIEW.to_string());
    ctx.input.push_key(Key::Enter);
    let _ = ctx.frame(&mut target, &mut app);
    let (nodes, vp) = (run.realtime.backend().core().default_project().graph.nodes, app.node_graph().canvas.viewport);
    let fitted = app.node_graph().canvas.fitting(&nodes, fit_area(app.node_graph(), (vp.w, vp.h)));
    assert_eq!(app.node_graph().canvas.camera, fitted);
    // So does its key on the canvas.
    step_frames(&mut ctx, &mut target, &mut app, 2);
    ctx.input.text = "+".into();
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.text.clear();
    step_frames(&mut ctx, &mut target, &mut app, 2);
    assert!(app.node_graph().canvas.camera.zoom > fitted.zoom);
    ctx.input.text = "0".into();
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.text.clear();
    assert_eq!(app.node_graph().canvas.camera, fitted);
    // Without a selection there is nothing to center, and the command says so.
    let tools = view_tools(&ctx);
    assert_eq!(tools.each_ref().map(|tool| tool.is_disabled()), [false, false, false, false, true, false]);
    assert_eq!(tools[4].description(), Some(ng::SELECT_FIRST.to_string().as_str()));
    // The reduced motion of this run keeps the flow still, and its item says why.
    let (x, y) = middle(tools[5].bounds().unwrap());
    click_at(&mut ctx, &mut target, &mut app, x, y);
    step_frames(&mut ctx, &mut target, &mut app, 2);
    let [wheel, flow] = view_options(&ctx).expect("the menu is open");
    assert!(!wheel.is_disabled() && flow.is_disabled());
    assert_eq!(flow.label(), Some(ng::view::FLOW_STILL.to_string().as_str()));
    run.shutdown();
}

#[test]
fn view_commands_stay_in_the_corner_at_every_scale_and_beside_an_open_panel() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let overlaps = |a: cpui::Rect, b: cpui::Rect| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
    let mut covered = 0;
    for (width, height) in [(1280., 720.), (960., 640.), (860., 640.), (640., 740.)] {
        for scale in [40, 100, 125, 150, 200] {
            let mut host = sidebar_host(&run);
            (host.width, host.height) = (width, height);
            host.theme = SegalTheme::lilac().with_ui_scaling(scale);
            let mut ctx = Context::new(host.theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = offscreen_with_jp_fonts(width, height, 1.);
            for zoom in [None, Some(0.22), Some(1.8)] {
                if let Some(zoom) = zoom {
                    host.view.canvas.camera.zoom = zoom;
                }
                for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
                let case = format!("{width}x{height} {scale} {zoom:?}");
                let vp = host.view.canvas.viewport;
                let strip = host.view.metrics.tools_rect.unwrap_or_else(|| panic!("no commands at {case}"));
                let margin = if width >= 960. { 14. } else { 12. };
                assert!((strip.x - vp.x - margin).abs() < 0.01, "{case} {vp:?} {strip:?}");
                assert!((vp.y + vp.h - strip.y - strip.h - margin).abs() < 0.01, "{case} {vp:?} {strip:?}");
                assert!(strip.y >= vp.y && strip.h > strip.w, "{case} {vp:?} {strip:?}");
                let tools = view_tool_bounds(&ctx);
                for tool in tools {
                    assert!(tool.width() >= 32. && tool.height() >= 32., "{case} {tool:?}");
                    assert_eq!((tool.x0, tool.x1), (tools[0].x0, tools[0].x1), "{case}");
                    assert!(tool.x0 as f32 >= strip.x && tool.x1 as f32 <= strip.x + strip.w, "{case} {tool:?} {strip:?}");
                    assert!(tool.y0 as f32 >= strip.y && tool.y1 as f32 <= strip.y + strip.h, "{case} {tool:?} {strip:?}");
                }
                assert!(tools.windows(2).all(|pair| pair[0].y1 <= pair[1].y0), "{case} {tools:?}");
            }
            // A panel at the right leaves the commands in place. One at the bottom lifts them, where
            // it leaves the canvas some room.
            let closed = host.view.metrics.tools_rect;
            host.view.selected_node = Some("out.audio".into());
            host.view.drawer = DetailDrawer::Node("out.audio".into());
            for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
            let panel = host.view.metrics.panel_rect.unwrap();
            let vp = host.view.canvas.viewport;
            if let Some(strip) = host.view.metrics.tools_rect {
                assert!(!overlaps(strip, panel), "{width}x{height} {scale} {strip:?} {panel:?}");
                assert!(width < 960. || Some(strip) == closed, "{width}x{height} {scale} {strip:?} {closed:?}");
                assert!(strip.x >= vp.x && strip.y >= vp.y, "{width}x{height} {scale} {strip:?} {vp:?}");
                let before = host.view.canvas.camera.zoom;
                let zoom_out = view_tool_bounds(&ctx)[2];
                click_graph_control(&mut ctx, &mut target, &mut host, zoom_out);
                assert!(host.view.canvas.camera.zoom < before);
                // Fit centers the graph in what the panel leaves.
                let fit = view_tool_bounds(&ctx)[3];
                click_graph_control(&mut ctx, &mut target, &mut host, fit);
                let after = std::time::Instant::now() + Duration::from_secs(1);
                for ms in [0, 400] {
                    ctx.input.time = Some(after + Duration::from_millis(ms));
                    let _ = ctx.frame(&mut target, &mut host);
                }
                ctx.input.time = None;
                let free = if width >= 960. { (panel.x - vp.x, vp.h) } else { (vp.w, panel.y - vp.y) };
                if free.0.min(free.1) >= 64. {
                    let nodes = &host.projects.default.graph.nodes;
                    assert_eq!(host.view.canvas.camera, host.view.canvas.fitting(nodes, fit_area(&host.view, free)), "{width}x{height} {scale}");
                    assert_all_cards_show(&host.view, nodes, free, &format!("{width}x{height} {scale}"));
                }
                assert_eq!(host.view.drawer, DetailDrawer::Node("out.audio".into()));
            } else {
                assert!(panel.w >= vp.w - 8. && panel.h >= vp.h - 8., "{width}x{height} {scale} {panel:?} {vp:?}");
                covered += 1;
                // The key for Fit then shows the graph in the middle of the canvas behind the panel.
                host.view.canvas.request_focus_node("out.audio".into());
                let _ = ctx.frame(&mut target, &mut host);
                ctx.input.text = "0".into();
                let _ = ctx.frame(&mut target, &mut host);
                ctx.input.text.clear();
                let start = Instant::now();
                for ms in [0, 400] {
                    ctx.input.time = Some(start + Duration::from_millis(ms));
                    let _ = ctx.frame(&mut target, &mut host);
                }
                let fitted = host.view.canvas.fitting(&host.projects.default.graph.nodes, fit_area(&host.view, (vp.w, vp.h)));
                assert_eq!(host.view.canvas.camera, fitted, "{width}x{height} {scale}");
            }
        }
    }
    assert!(covered > 0, "no panel covered the canvas");
    // A low window lays them in one row in the same corner. The list of a narrow window has no zoom.
    for (width, height, column) in [(700., 200., Some(false)), (621., 720., Some(true)), (620., 720., None), (600., 720., None)] {
        let mut host = sidebar_host(&run);
        (host.width, host.height) = (width, height);
        let mut ctx = Context::new(host.theme.to_cpui_theme());
        let mut target = offscreen_with_jp_fonts(width, height, 1.);
        for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
        let vp = host.view.canvas.viewport;
        let strip = host.view.metrics.tools_rect;
        assert_eq!(strip.map(|strip| strip.h > strip.w), column, "{width}x{height}");
        if let Some(strip) = strip.filter(|_| column == Some(false)) {
            assert!(strip.y >= vp.y && strip.y + strip.h <= vp.y + vp.h, "{strip:?} {vp:?}");
            let tools = view_tool_bounds(&ctx);
            assert!(tools.windows(2).all(|pair| pair[0].x1 <= pair[1].x0 && pair[0].y0 == pair[1].y0), "{tools:?}");
        }
    }
    run.shutdown();
}

#[test]
fn view_commands_over_a_node_never_touch_the_graph_under_them() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    core.save_project(core.default_project().duplicate("重なり".into())).unwrap();
    let mut app = run.build_app_with_motion(false);
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    click_access_node(&mut ctx, &mut target, &mut app, "2 / 2");
    let plan = app.node_graph().current_plan_id();
    assert_ne!(plan, 0);
    let project = core.saved_projects().remove(0);
    let node = project.graph.nodes.iter().find(|n| n.id == "in.mic").unwrap().clone();

    // Each part of a card in turn lies under a command: the switch, the port, the name and the body.
    let [plus, reset, minus, fit, center, options] = view_tool_bounds(&ctx).map(middle);
    let port = port_graph_position(&node, PortDirection::Out, "audio").unwrap();
    let card = (node.xy[0] as f32, node.xy[1] as f32);
    for part in [(card.0 + 250., card.1 + 26.), port, (card.0 + 90., card.1 + 26.), (card.0 + 90., card.1 + 62.)] {
        let vp = app.node_graph().canvas.viewport;
        let mut camera = app.node_graph().canvas.camera;
        camera.zoom = 1.;
        (camera.pan_x, camera.pan_y) = (plus.0 - vp.x - part.0, plus.1 - vp.y - part.1);
        app.node_graph_mut().canvas.camera = camera;
        step_frames(&mut ctx, &mut target, &mut app, 3);
        if part == port {
            save_offscreen_png(&target, "view-tools-over-a-node.png");
        }
        // Two presses in a row are two steps, not a double click on the canvas.
        click_at(&mut ctx, &mut target, &mut app, plus.0, plus.1);
        let once = app.node_graph().canvas.camera;
        click_at(&mut ctx, &mut target, &mut app, plus.0, plus.1);
        assert_eq!((once.zoom_percent(), app.node_graph().canvas.camera.zoom_percent()), (110, 121));
        // A press that slides off a step keeps to that step: no pan and no move of a node. The other
        // commands do nothing.
        for (from, after) in [(plus, once), (reset, camera), (fit, camera), (center, camera), (options, camera)] {
            app.node_graph_mut().canvas.camera = camera;
            step_frames(&mut ctx, &mut target, &mut app, 2);
            drag_between(&mut ctx, &mut target, &mut app, from, (from.0 + 220., from.1 - 90.));
            step_frames(&mut ctx, &mut target, &mut app, 30);
            assert_eq!(app.node_graph().canvas.camera, after, "from {from:?}");
        }
        assert_eq!(view_options(&ctx), None);
        // The wheel and a pinch over the strip zoom around the pointer, as they do beside it.
        let under = |camera: Camera| camera.local_to_graph(plus.0 - vp.x, plus.1 - vp.y);
        for pinch in [false, true] {
            app.node_graph_mut().canvas.camera = camera;
            ctx.input.pointer = Some(plus);
            step_frames(&mut ctx, &mut target, &mut app, 2);
            if pinch {
                ctx.input.pinch = Some(cpui::Pinch { factor: 1.25, center: plus });
            } else {
                ctx.input.scroll = -120. * 1.25_f32.ln() * 2.;
            }
            step_frames(&mut ctx, &mut target, &mut app, 1);
            (ctx.input.scroll, ctx.input.pinch) = (0., None);
            let zoomed = app.node_graph().canvas.camera;
            assert!((zoomed.zoom - 1.25).abs() < 1e-3, "{pinch} {zoomed:?}");
            let (kept, before) = (under(zoomed), under(camera));
            assert!((kept.0 - before.0).abs() < 0.1 && (kept.1 - before.1).abs() < 0.1, "{pinch} {before:?} -> {kept:?}");
        }
        app.node_graph_mut().canvas.camera = camera;
        // The middle button there does not take hold of the canvas.
        step_frames(&mut ctx, &mut target, &mut app, 1);
        (ctx.input.middle_pressed, ctx.input.middle_down) = (true, true);
        step_frames(&mut ctx, &mut target, &mut app, 1);
        ctx.input.middle_pressed = false;
        ctx.input.pointer = Some((plus.0 + 120., plus.1 - 60.));
        step_frames(&mut ctx, &mut target, &mut app, 2);
        (ctx.input.middle_down, ctx.input.middle_released) = (false, true);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        ctx.input.pointer = None;
        assert_eq!(app.node_graph().canvas.camera, camera);

        let view = app.node_graph();
        assert_eq!((view.selected_node_id(), &view.drawer), (None, &DetailDrawer::Closed));
        assert!(view.canvas.inline_rename.is_none() && !view.add_dialog.is_open());
        assert_eq!(view.current_plan_id(), plan);
        assert!(!can_save(&ctx), "the graph was edited");
    }

    // A pan that ends over the strip pans and does not press a command.
    let vp = app.node_graph().canvas.viewport;
    let camera = app.node_graph().canvas.camera;
    drag_between(&mut ctx, &mut target, &mut app, (minus.0 + 60., vp.y + 20.), minus);
    let panned = app.node_graph().canvas.camera;
    assert_eq!(panned.zoom, camera.zoom);
    assert!((panned.pan_x - camera.pan_x + 60.).abs() < 0.5, "{camera:?} -> {panned:?}");

    // A wire dropped there is let go: nothing is connected and no list of nodes opens.
    let from = (vp.x + 300., vp.y + 200.);
    let camera = &mut app.node_graph_mut().canvas.camera;
    (camera.pan_x, camera.pan_y) = (from.0 - vp.x - port.0, from.1 - vp.y - port.1);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    drag_between(&mut ctx, &mut target, &mut app, from, plus);
    assert!(!app.node_graph().add_dialog.is_open());
    // The same wire dropped on the free canvas does offer a node, so the drag above was a wire.
    drag_between(&mut ctx, &mut target, &mut app, from, (from.0 + 60., from.1 + 220.));
    assert!(app.node_graph().add_dialog.is_open());
    // The commands wait behind the dialog, for the pointer and for the keyboard.
    let camera = app.node_graph().canvas.camera;
    let names = view_tools(&ctx).map(|tool| tool.label().unwrap().to_owned());
    for (x, y) in [plus, fit, center, options] {
        click_at(&mut ctx, &mut target, &mut app, x, y);
    }
    for _ in 0..60 {
        ctx.input.push_key(Key::Tab);
        step_frames(&mut ctx, &mut target, &mut app, 2);
        let focused = focused_label(&ctx);
        if names.contains(&focused) {
            ctx.input.push_key(Key::Enter);
            step_frames(&mut ctx, &mut target, &mut app, 2);
            assert_eq!(focused_label(&ctx), focused);
        }
    }
    step_frames(&mut ctx, &mut target, &mut app, 30);
    assert_eq!(app.node_graph().canvas.camera, camera);
    assert_eq!(view_tools(&ctx).map(|tool| tool.label().unwrap().to_owned()), names);
    assert_eq!(view_options(&ctx), None);
    app.node_graph_mut().add_dialog.close();
    step_frames(&mut ctx, &mut target, &mut app, 3);

    // A port hidden under the strip does not draw in a wire dropped just beside it.
    let hidden = port_graph_position(&node, PortDirection::Out, "audio").unwrap();
    let strip = app.node_graph().metrics.tools_rect.unwrap();
    let edge = strip.x + strip.w;
    for (inside, opens) in [(6., true), (-6., false)] {
        let camera = &mut app.node_graph_mut().canvas.camera;
        (camera.zoom, camera.pan_x, camera.pan_y) = (1., edge - inside - vp.x - hidden.0, plus.1 - vp.y - hidden.1);
        step_frames(&mut ctx, &mut target, &mut app, 3);
        let from = port_screen_pos(&app, &project, "asr.mic", PortDirection::In, "audio");
        assert!(from.0 > edge + 20., "{from:?} {edge}");
        drag_between(&mut ctx, &mut target, &mut app, from, (edge + 3., plus.1));
        assert_eq!(app.node_graph().add_dialog.is_open(), opens, "{inside}");
        app.node_graph_mut().add_dialog.close();
        step_frames(&mut ctx, &mut target, &mut app, 3);
    }

    // While a node waits to be placed, the commands still zoom and do not place it.
    app.node_graph_mut().canvas.placing_kind = Some("core.mic".into());
    let zoom = app.node_graph().canvas.camera.zoom;
    click_at(&mut ctx, &mut target, &mut app, plus.0, plus.1);
    assert!((app.node_graph().canvas.camera.zoom / zoom - 1.1).abs() < 1e-3);
    assert_eq!(app.node_graph().canvas.placing_kind.as_deref(), Some("core.mic"));
    assert_eq!(core.saved_projects(), [project]);
    run.shutdown();
}

#[test]
fn workflow_rows_keep_their_place_and_accessible_state_during_changes() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    for (width, scale) in [(1280., 100), (1280., 200), (860., 100)] {
        let mut host = sidebar_host(&run);
        host.width = width;
        host.theme = SegalTheme::for_setting("graphite", "#261633", "#a47af5").with_ui_scaling(scale);
        let live = host.audience.clone();
        host.audience = LiveAudienceSummary::default();
        let mut ctx = Context::new(host.theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(width, host.height, 1.);
        open_sidebar(&mut ctx, &mut target, &mut host);
        let mut baseline: Option<Vec<cpui::accesskit::Rect>> = None;
        let mut now = Instant::now();
        for state in ["idle", "live", "exception", "move", "cancel"] {
            match state {
                "live" => host.audience = live.clone(),
                "exception" => {
                    host.audience = LiveAudienceSummary::default();
                    host.projects.saved[0].unresolved.push("external".into());
                }
                "move" => {
                    let first = baseline.as_ref().unwrap();
                    click_graph_control(&mut ctx, &mut target, &mut host, first[0]);
                    for key in [Key::Space, Key::Down, Key::Down] {
                        ctx.input.push_key(key);
                        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
                    }
                }
                "cancel" => ctx.input.push_key(Key::Escape),
                _ => {}
            }
            // Rows that a move passed have the time to slide into their places.
            for _ in 0..4 {
                now += Duration::from_millis(50);
                ctx.input.time = Some(now);
                let _ = ctx.frame(&mut target, &mut host);
            }
            save_offscreen_png(&target, &format!("rows-{width}-{scale}-{state}.png"));
            let tree = ctx.accessibility();
            let mut bounds = Vec::new();
            for index in 1..=4 {
                let prefix = format!("{index} / 101  ");
                let row = tree.nodes.iter().find_map(|(_, n)| {
                    n.label()?.starts_with(&prefix).then_some(n)
                }).unwrap();
                let label = row.label().unwrap();
                eprintln!("row {width} {scale} {state} {label} {:?} {:?}", row.value(), row.bounds());
                assert_eq!(row.value(), None);
                let selected = index == if state == "move" { 3 } else { 1 };
                assert_eq!(label.contains(&ng::sidebar::SELECTED.to_string()), selected);
                assert_eq!(label.contains(&ng::sidebar::MOVING.to_string()), selected && state == "move");
                if selected {
                    assert!(label.contains(&ng::sidebar::DEFAULT_NAME.to_string()));
                    assert_eq!(label.contains("オフ"), state != "live");
                }
                if index == if state == "move" { 1 } else { 2 } {
                    assert!(label.contains(&host.projects.saved[0].name));
                    assert_eq!(label.contains(&ng::STATE_READ_ONLY.to_string()), !host.projects.saved[0].unresolved.is_empty());
                }
                bounds.push(row.bounds().unwrap());
            }
            if state == "live" {
                ctx.input.pointer = Some((bounds[0].x0 as f32 + 15., bounds[0].y0 as f32 + 15.));
                for _ in 0..12 {
                    now += std::time::Duration::from_millis(60);
                    ctx.input.time = Some(now);
                    let _ = ctx.frame(&mut target, &mut host);
                }
                let tooltip = ctx.accessibility();
                assert!(tooltip.nodes.iter().any(|(_, n)| n.value().is_some_and(|v|
                    v.contains(&ng::sidebar::DEFAULT_NAME.to_string()) && v.contains("ノードが動作中"))));
                save_offscreen_png(&target, &format!("rows-{width}-{scale}-hint.png"));
                ctx.input.pointer = None;
            }
            assert_eq!(baseline.get_or_insert(bounds.clone()), &bounds);
        }
    }
    run.shutdown();
}

#[test]
fn the_tools_over_the_graph_name_a_clean_workflow_and_what_became_of_it() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    host.audience = LiveAudienceSummary::default();
    host.projects.saved.truncate(1);
    let project = &mut host.projects.saved[0];
    project.name = "字幕だけ".into();
    project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
    let name = project.name.clone();
    host.projects.active = Some(project.clone());
    host.view.restore_view_state(GraphViewState { last_plan_id: 1, ..Default::default() }, &host.projects);
    let mut ctx = Context::new(host.theme.to_cpui_theme());
    ctx.set_window_focused(true);
    for width in [1280., 640.] {
        host.width = width;
        let mut target = offscreen_with_jp_fonts(width, host.height, 1.);
        for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
        let tree = ctx.accessibility();
        assert_eq!(host.view.current_plan_id(), 1);
        let (left, top) = (f64::from(host.view.canvas.viewport.x), f64::from(host.view.canvas.viewport.y));
        for words in [name.as_str(), ng::bar::APPLIED.to_string().as_str()] {
            assert_eq!(tree.nodes.iter().filter(|(_, n)| [n.label(), n.value()].contains(&Some(words))
                && n.bounds().is_some_and(|b| b.x0 >= left && b.y1 <= top)).count(), 1, "{words} at {width}");
        }
        assert!(!can_save(&ctx));
        assert!(!tree.nodes.iter().any(|(_, n)| n.role() == Role::TextInput
            && n.label() == Some(&ng::sidebar::NAME.to_string())));
        save_offscreen_png(&target, &format!("clean-workflow-{width}.png"));
    }
    run.shutdown();
}

#[test]
fn setup_shortcut_says_what_to_do_and_keeps_the_reason_in_its_description() {
    use astarot_ui::setup_progress::ReadinessSource;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::isolated(false, |_| {});
    let core = run.realtime.backend().core();
    core.save_project(core.default_project().duplicate("配信用の字幕".into())).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 8);
    if app.first_run_mut().is_open() {
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 4);
    }
    let ready = json!({"ready": true});
    let blocked = |reason: &str| json!({"ready": false, "reason": reason});
    // What the core reports, the row's words, the reason it keeps, and the setting or the page it opens.
    let cases = [
        ("transcription_send", "asr_engine", "音声認識エンジンを選ぶ", "音声認識エンジンが未選択です。", Ok("transcription.engine")),
        ("transcription_send", "asr_models", "音声認識モデルを取得する", "音声認識モデルまたはVADモデルが未設定です。", Ok("transcription.downloads")),
        ("translation", "translation_model", "翻訳モデルを取得する", "翻訳モデルが未取得です。", Ok("translation.downloads")),
        ("translation", "translation_downloading", "翻訳モデルの取得状況を見る", "翻訳モデルを取得中です…", Ok("translation.downloads")),
        // No one setting settles these.
        ("transcription_send", "asr_external_server", "「音声認識（ASR）」を開く", "外部ASRサーバーのURLが正しくありません。", Err(PageId::Transcription)),
        ("translation", "translation_unavailable", "「翻訳」を開く", "選択中の翻訳モデルは取得できません。", Err(PageId::Translation)),
    ];
    for (feature, reason, label, why, opens) in cases {
        let mut readiness = json!({"transcription_send": ready, "transcription_receive": ready, "translation": ready});
        readiness[feature] = blocked(reason);
        app.open_graph_workspace();
        app.setup_monitor_mut().set_for_test(ReadinessSource::Loaded(readiness), None);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        setup_card::unfold(&mut ctx, &mut target, &mut app);
        save_offscreen_png(&target, &format!("setup-shortcut-{reason}.png"));
        let tree = ctx.accessibility();
        let row = tree.nodes.iter().find_map(|(_, n)| {
            (n.role() == Role::Button && n.label() == Some(label) && n.description().is_some_and(|told| told.starts_with(why))).then(|| n.bounds()).flatten()
        });
        let row = row.unwrap_or_else(|| panic!("{reason}: no row says {label} with {why}"));
        // The row fits the open sidebar with its arrow.
        let last = tree.nodes.iter().find_map(|(_, n)| {
            (n.label()? == ng::sidebar::FOLD_LIST.to_string()).then(|| n.bounds()).flatten()
        }).unwrap();
        assert!(row.x1 <= last.x1, "{reason}: {row:?} {last:?}");
        click_at(&mut ctx, &mut target, &mut app, ((row.x0 + row.x1) / 2.) as f32, ((row.y0 + row.y1) / 2.) as f32);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        let frame = app.settings_frame();
        assert_eq!(frame.revealed_setting().map(|entry| entry.id), opens.ok(), "{reason}");
        if let Err(page) = opens {
            assert_eq!(frame.page(), page, "{reason}");
        }
    }
    run.shutdown();
}

#[test]
fn setup_shortcut_leads_to_what_waits_for_the_user_before_a_model_on_its_way() {
    use astarot_core::config::keys;
    use astarot_ui::setup_progress::ReadinessSource;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::isolated(false, |_| {});
    let core = run.realtime.backend().core();
    core.config().write(keys::USAGE_PRESETS, vec!["all".to_string()]).unwrap();
    core.save_project(core.default_project().duplicate("配信用の字幕".into())).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 8);
    if app.first_run_mut().is_open() {
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 4);
    }
    let missing = json!({"ready": false, "reason": "ocr_models", "action": "ocr_models"});
    // The translation model is on its way throughout: first with chat reading's still to get, then
    // with nothing left to do but wait.
    for (chat_reading, opens, page) in [
        (missing, "「チャット読み取り（OCR）」を開く", PageId::Ocr),
        (json!({"ready": true}), "翻訳モデルの取得状況を見る", PageId::Translation),
    ] {
        let mut readiness = json!({"translation": {"ready": false, "reason": "translation_downloading", "action": null}, "ocr": chat_reading});
        for feature in ["transcription_send", "transcription_receive", "rvc", "tts"] {
            readiness[feature] = json!({"ready": true});
        }
        app.open_graph_workspace();
        app.setup_monitor_mut().set_for_test(ReadinessSource::Loaded(readiness), None);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        setup_card::unfold(&mut ctx, &mut target, &mut app);
        save_offscreen_png(&target, &format!("setup-shortcut-past-download-{page:?}.png"));
        let checklist = ng::sidebar::CHECKLIST.to_string();
        let shortcuts: Vec<_> = ctx.accessibility().nodes.iter().filter_map(|(_, n)| {
            let label = n.label().filter(|label| n.role() == Role::Button && [opens, "翻訳モデルの取得状況を見る", &checklist].contains(label))?;
            Some(label.to_owned())
        }).collect();
        assert_eq!(shortcuts, [opens, checklist.as_str()]);
        click_access_node(&mut ctx, &mut target, &mut app, opens);
        assert_eq!(app.settings_frame().page(), page);
    }
    run.shutdown();
}

#[test]
fn setup_shortcut_names_the_thing_alone_where_the_sidebar_has_no_room() {
    setup_shortcut_fits_the_sidebar("ja");
}

#[test]
fn setup_shortcut_names_the_thing_alone_where_the_sidebar_has_no_room_in_english() {
    setup_shortcut_fits_the_sidebar("en");
}

fn setup_shortcut_fits_the_sidebar(lang: &str) {
    use astarot_ui::setup_progress::ReadinessSource;
    // The rows, by the name each gives assistive technology. Of the translation model there are
    // two, which name it alike where there is no room.
    let reasons = || [
        ("transcription_send", "asr_engine", ng::SETUP_ENGINE.to_string()),
        ("transcription_send", "asr_models", ng::SETUP_ASR_MODELS.to_string()),
        ("translation", "translation_model", ng::SETUP_TRANSLATION_MODEL.to_string()),
        ("translation", "translation_downloading", ng::SETUP_TRANSLATION_DOWNLOAD.to_string()),
        ("transcription_send", "asr_external_server", tr!(ng::SETUP_OPEN_PAGE, page = PageId::Transcription.label().to_string()).to_string()),
    ];
    let ready = json!({"ready": true});
    let _lang = astarot_i18n::testing::use_language(lang);
    for scale in [100, 125, 150, 200] {
        let run = TestRealtime::isolated(false, |_| {});
        let core = run.realtime.backend().core();
        core.config().set("UI_SCALING", json!(scale)).unwrap();
        core.save_project(core.default_project().duplicate("配信用の字幕".into())).unwrap();
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        // Each row's width with the sidebar this wide, and whether the row ends inside its content.
        let mut rows = |width: f32, sidebar: i64| {
            core.config().set("WORKFLOW_SIDEBAR_WIDTH", json!(sidebar)).unwrap();
            let mut target = offscreen_with_jp_fonts(width, 720., 1.);
            step_frames(&mut ctx, &mut target, &mut app, 8);
            if app.first_run_mut().is_open() {
                ctx.input.push_key(Key::Escape);
                step_frames(&mut ctx, &mut target, &mut app, 4);
            }
            reasons().map(|(feature, reason, name)| {
                let mut readiness = json!({"transcription_send": ready, "transcription_receive": ready, "translation": ready});
                readiness[feature] = json!({"ready": false, "reason": reason});
                app.open_graph_workspace();
                app.setup_monitor_mut().set_for_test(ReadinessSource::Loaded(readiness), None);
                step_frames(&mut ctx, &mut target, &mut app, 4);
                setup_card::unfold(&mut ctx, &mut target, &mut app);
                save_offscreen_png(&target, &format!("setup-shortcut-room-{lang}-{width}-{sidebar}-{scale}-{reason}.png"));
                let tree = ctx.accessibility();
                let bounds = |label: String| tree.nodes.iter().find_map(|(_, n)| {
                    (n.role() == Role::Button && n.label()? == label).then(|| n.bounds()).flatten()
                });
                let row = bounds(name).unwrap_or_else(|| panic!("{lang} {width} {scale}%: no row for {reason}"));
                // The content ends 3 px after the button over the switches.
                (row.x1 - row.x0, row.x1 <= bounds(ng::sidebar::FOLD_LIST.to_string()).unwrap().x1 + 3.)
            })
        };
        // The width it has by itself, and the least the user can give it.
        let (wide, narrow) = (rows(1280., 274), rows(870., 100));
        let at = format!("{lang} {scale}%: {wide:?} {narrow:?}");
        eprintln!("{at}");
        assert!(wide.iter().all(|row| row.1), "{at}");
        // The narrow one says what to do where that ends inside the content, or shows the name
        // alone, which does.
        assert!(narrow.iter().take(4).all(|row| row.1), "{at}");
        assert!(wide.iter().zip(&narrow).all(|(wide, narrow)| narrow.0 <= wide.0), "{at}");
        assert!(wide.iter().zip(&narrow).any(|(wide, narrow)| narrow.0 < wide.0 - 0.5), "{at}");
        run.shutdown();
    }
}

// CPUI clips accessibility bounds at the scroll viewport. Both lists
// start at the top, so the first row gives the full height at this scale.
fn whole_workflow_rows(rows: &[cpui::accesskit::Rect], bottom: f64) -> usize {
    let Some(first) = rows.first() else { return 0 };
    rows.iter().filter(|r| r.height() > 0. && r.height() == first.height() && r.y0 >= 0. && r.y1 <= bottom).count()
}

#[test]
fn workflow_fold_stays_under_the_pointer_with_and_without_a_drawer() {
    let _lang = astarot_i18n::testing::use_language("ja");
    // Count whole rows, including the default. The 320 px window uses the automatic rail.
    for (height, scale, expected) in [(720., 100, 6), (720., 200, 3), (480., 100, 2), (320., 100, 0)] {
        let run = TestRealtime::start();
        let core = run.realtime.backend().core();
        core.config().set("UI_SCALING", json!(scale)).unwrap();
        core.config().set("WORKFLOW_SIDEBAR_WIDTH", json!(274)).unwrap();
        core.config().set("THEME", json!({"preset":"graphite","custom":{"base":"#261633","accent":"#a47af5"}})).unwrap();
        for i in 1..=16 {
            core.save_project(core.default_project().duplicate(format!("配信用の字幕 {i}"))).unwrap();
        }
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(1280., height, 1.);
        let mut baseline = None;
        let mut pointer = None;
        for state in ["open", "rail", "restored", "detail", "detail-rail", "detail-restored"] {
            if state == "detail" {
                app.node_graph_mut().drawer = DetailDrawer::Node("out.audio".into());
            } else if let Some(point) = pointer {
                // Do not move the pointer between press, release and the next press.
                ctx.input.pointer = Some(point);
                let _ = ctx.frame(&mut target, &mut app);
                (ctx.input.pressed, ctx.input.down) = (true, true);
                let _ = ctx.frame(&mut target, &mut app);
                (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
                let _ = ctx.frame(&mut target, &mut app);
                ctx.input.released = false;
            }
            step_frames(&mut ctx, &mut target, &mut app, 5);
            save_offscreen_png(&target, &format!("fold-{height}-{scale}-{state}.png"));
            let tree = ctx.accessibility();
            let button = |key: astarot_i18n::Key| tree.nodes.iter().find_map(|(_, n)| {
                (n.role() == Role::Button && n.label()? == key.to_string()).then(|| n.bounds()).flatten()
            }).unwrap_or_else(|| panic!("{height} {scale} {state} missing {key}"));
            let pages = [button(ng::sidebar::LOG), button(ng::sidebar::MODELS), button(ng::sidebar::SETTINGS), button(flow_text::STOP_ALL)];
            let rows = tree.nodes.iter().filter_map(|(_, n)| {
                n.label()?.contains(" / 17  ").then(|| n.bounds()).flatten()
            }).collect::<Vec<_>>();
            eprintln!("pages {height} {scale} {state} {pages:?} rows {rows:?}");
            let visible = whole_workflow_rows(&rows, pages[0].y0 - 4.);
            assert_eq!(visible, if state.ends_with("rail") { 0 } else { expected });
            assert_eq!(pages[3].x1, 1268.);
            if height == 320. { break; }
            assert_eq!(app.node_graph().metrics.panel_rect.is_some(), state.starts_with("detail"));
            let rail = state.ends_with("rail");
            let fold = button(if rail { ng::sidebar::EXPAND } else { ng::sidebar::COLLAPSE });
            eprintln!("fold {height} {scale} {state} {fold:?}");
            // The 12 px window margin is separate from the inset over the button, and its middle is
            // that of the rail, also with the list open.
            let (inset, side) = if scale == 200 { (16., 40.) } else { (12., 36.) };
            assert_eq!((fold.x0, fold.y0), (WINDOW_MARGIN + (RAIL_WIDTH - side) / 2., WINDOW_MARGIN + inset));
            assert_eq!((fold.width(), fold.height()), (side, side));
            pointer.get_or_insert(((fold.x0 + 12.) as f32, (fold.y0 + 12.) as f32));
            // Folding takes the names of the pages away and leaves their icons in place.
            assert!(pages[..3].iter().all(|page| page.x0 <= fold.x0 + 1. && if rail { page.x1 == fold.x1 } else { page.x1 > fold.x1 + 100. }), "{pages:?}");
            let kept = (fold, pages.map(|page| (page.y0, page.y1)));
            assert_eq!(baseline.get_or_insert(kept), &kept);
        }
        run.shutdown();
    }
}

#[test]
fn workflow_resources_link_matches_the_page_catalog_and_returns_to_graph() {
    use astarot_ui::settings_frame::PageId;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let link = ng::sidebar::RESOURCE_SETTINGS.to_string();
    for keyboard in [false, true] {
        open_resources(&mut ctx, &mut target, &mut app);
        let tree = ctx.accessibility();
        let present = tree.nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some(&link));
        assert_eq!(present, PageId::from_id("resources").is_some());
        let activate = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, name: &str| {
            if keyboard {
                for _ in 0..80 {
                    if focused_label(ctx) == name { break; }
                    ctx.input.push_key(Key::Tab);
                    step_frames(ctx, target, app, 2);
                }
                assert_eq!(focused_label(ctx), name);
                ctx.input.push_key(Key::Enter);
                step_frames(ctx, target, app, 5);
            } else if app.is_graph_workspace() {
                press_in_resources(ctx, target, app, name);
            } else {
                click_access_node(ctx, target, app, name);
            }
        };
        if present {
            save_offscreen_png(&target, "resources-from-graph.png");
            activate(&mut ctx, &mut target, &mut app, &link);
            assert!(!app.is_graph_workspace());
            assert_eq!(app.settings_frame().page().id(), "resources");
            save_offscreen_png(&target, "resources-settings.png");
        }
        dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
        let row = open_workflow_row(&ctx);
        activate(&mut ctx, &mut target, &mut app, &row);
        assert!(app.is_graph_workspace());
        assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&ng::SEARCH_LIST.to_string())));
        save_offscreen_png(&target, "resources-return.png");
    }
    run.shutdown();
}

#[test]
fn the_resources_dialog_keeps_measuring_over_common_settings() {
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    app.open_common_settings();
    app.settings_frame_mut().open_page(PageId::Appearance);
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    open_resources(&mut ctx, &mut target, &mut app);
    let measuring = astarot_i18n::keys::resource_usage::state::MEASURING.to_string();
    let end = Instant::now() + TIMEOUT;
    while ctx.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.value()].contains(&Some(measuring.as_str()))) {
        assert!(Instant::now() < end, "the settings page cancelled the measurement");
        step_frames(&mut ctx, &mut target, &mut app, 1);
    }
    dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
    assert!(!app.is_graph_workspace());
    assert_eq!(app.settings_frame().page(), PageId::Appearance);
    run.shutdown();
}

#[test]
fn the_resources_are_measured_beside_another_window_that_has_the_keyboard() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(false);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let measuring = astarot_i18n::keys::resource_usage::state::MEASURING.to_string();
    let waits = |ctx: &Context| ctx.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.value()].contains(&Some(measuring.as_str())));
    click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::RESOURCES.to_string());
    for view in ["graph dialog", "resources settings", "dialog over common settings"] {
        if view == "resources settings" {
            click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::RESOURCE_SETTINGS.to_string());
            assert_eq!(app.settings_frame().page().id(), "resources");
        } else if view == "dialog over common settings" {
            dismiss_sidebar_dialog(&mut ctx, &mut target, &mut app);
            app.open_common_settings();
            app.settings_frame_mut().open_page(PageId::Appearance);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            assert!(!app.is_graph_workspace());
            click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::RESOURCES.to_string());
            assert!(sidebar_dialog_open(&ctx, ng::sidebar::RESOURCES));
        }
        let deadline = Instant::now() + TIMEOUT;
        while waits(&ctx) {
            assert!(Instant::now() < deadline, "nothing was measured in {view}");
            std::thread::sleep(std::time::Duration::from_millis(20));
            step_frames(&mut ctx, &mut target, &mut app, 1);
        }
    }
    run.shutdown();
}

#[test]
fn graph_output_mute_dispatches_only_the_existing_request_and_waits_for_confirmation() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    let mut ctx = Context::new(host.theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
    let label = voice_ui::MUTE_ROW.to_string();
    for (phase, count) in [("open", 1), ("confirming", 1), ("faulted", 1), ("muted", 2)] {
        host.voice.apply_route(&json!({"phase": phase, "requested_muted": phase != "open"}));
        for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
        let tree = ctx.accessibility();
        let (id, mute) = tree.nodes.iter().find(|(_, n)| n.label() == Some(&label)).unwrap();
        if phase == "muted" {
            assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
                action: cpui::accesskit::Action::Click,
                target_tree: cpui::accesskit::TreeId::ROOT, target_node: *id, data: None,
            }));
            let _ = ctx.frame(&mut target, &mut host);
        } else {
            click_graph_control(&mut ctx, &mut target, &mut host, mute.bounds().unwrap());
        }
        assert_eq!(host.mute_requests, count, "{phase}");
        assert_eq!(host.stops, 0);
    }
    run.shutdown();
}

#[test]
fn setup_card_round_trips_without_a_realtime_controller() {
    use astarot_core::config::keys;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::isolated(false, |_| {});
    let config = run.realtime.config();
    for (width, linked) in [(1280., false), (640., true), (640., false)] {
        let mut app = SettingsApp::new(config.clone(), Platform::noop("0.10.0-test", true), jp_font_config())
            .with_graph_workspace(true)
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        if linked {
            app = app.with_core_link(run.realtime.link().clone());
        }
        assert!(app.realtime().is_none());
        assert_eq!(app.core_link().is_some(), linked);
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(width, 720., 1.);
        step_frames(&mut ctx, &mut target, &mut app, 12);
        if app.first_run_mut().is_open() {
            ctx.input.push_key(Key::Escape);
            step_frames(&mut ctx, &mut target, &mut app, 4);
        }
        let close = ng::sidebar::CLOSE_SETUP.to_string();
        let has_close = |ctx: &Context| ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.role() == Role::Button && n.label() == Some(&close)
        });
        // The rail has no card to unfold, and keeps the button in sight.
        assert_eq!(setup_card::arrow(&ctx).is_some(), width == 1280.);
        assert_eq!(has_close(&ctx), width != 1280.);
        setup_card::unfold(&mut ctx, &mut target, &mut app);
        assert!(has_close(&ctx), "no close button at {width}");
        save_offscreen_png(&target, &format!("setup-close-{width}.png"));
        if linked {
            for _ in 0..24 {
                if focused_label(&ctx) == close {
                    break;
                }
                ctx.input.push_key(Key::Tab);
                step_frames(&mut ctx, &mut target, &mut app, 1);
            }
            assert_eq!(focused_label(&ctx), close);
            ctx.input.push_key(Key::Enter);
            step_frames(&mut ctx, &mut target, &mut app, 4);
        } else {
            click_access_node(&mut ctx, &mut target, &mut app, &close);
        }
        assert!(config.read(keys::WORKFLOW_CARD_DISMISSED), "not saved at {width}, linked={linked}");
        assert!(!has_close(&ctx));
        click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::SETTINGS.to_string());
        let field = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
            (n.role() == Role::TextInput && n.label()?.contains("設定を検索")).then(|| n.bounds()).flatten()
        }).expect("settings search");
        click_at(&mut ctx, &mut target, &mut app, field.x0 as f32 + 14., field.y0 as f32 + 12.);
        ctx.input.text = "セットアップ".into();
        step_frames(&mut ctx, &mut target, &mut app, 1);
        ctx.input.text.clear();
        step_frames(&mut ctx, &mut target, &mut app, 3);
        let result = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
            (n.role() == Role::ListBoxOption && n.label()? == astarot_i18n::keys::first_run_setup::TITLE.to_string())
                .then(|| n.bounds()).flatten()
        }).expect("setup result");
        click_at(&mut ctx, &mut target, &mut app, result.x0 as f32 + 12., result.y0 as f32 + 12.);
        assert!(app.first_run_mut().is_open());
        assert!(config.read(keys::WORKFLOW_CARD_DISMISSED));
        click_access_node(&mut ctx, &mut target, &mut app, &ng::sidebar::SHOW_SETUP.to_string());
        assert!(!config.read(keys::WORKFLOW_CARD_DISMISSED));
        setup_card::unfold(&mut ctx, &mut target, &mut app);
        assert!(has_close(&ctx));
    }
    run.shutdown();
}

#[test]
fn keyboard_guidance_opens_the_template_and_applying_it_without_a_model_captures_nothing() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    app.first_run_mut().open_checklist();
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert_eq!(focused_label(&ctx), ng::sidebar::EMPTY.to_string());
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    assert!(app.node_graph().template_dialog.open);
    ctx.input.push_key(Key::Enter);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    click_access_node(&mut ctx, &mut target, &mut app, &flow_text::SAVE_PLAN.to_string());
    click_access_node(&mut ctx, &mut target, &mut app, &ng::APPLY_ROUTE.to_string());
    let deadline = Instant::now() + TIMEOUT;
    while app.poll_project_switch().is_some() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    step_frames(&mut ctx, &mut target, &mut app, 4);
    // Original captions need no translation setup, even with the translator on.
    assert!(core.active_project().unwrap().graph.node_is_enabled_in_graph("tpl.tx"));
    let progress = app.setup_progress();
    assert!(progress.original_captions);
    assert!(progress.feature(astarot_ui::feature_switches::Feature::Translation).is_none());
    assert_eq!(progress.total, 3);
    let tree = ctx.accessibility();
    let applied = ng::bar::APPLIED.to_string();
    assert!(tree.nodes.iter().any(|(_, n)| [n.label(), n.value()].contains(&Some(applied.as_str()))));
    assert!(!tree.nodes.iter().any(|(_, n)| n.role() == Role::TextInput && n.label() == Some(&ng::sidebar::NAME.to_string())));
    assert!(!core.active_features().contains(&true));
    run.shutdown();
}

#[test]
fn workflow_row_names_a_capture_outside_its_nodes_as_the_cards_do() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    host.projects.saved.truncate(1);
    let project = &mut host.projects.saved[0];
    project.name = "字幕だけ".into();
    project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
    host.projects.active = Some(project.clone());
    host.view.restore_view_state(GraphViewState { last_plan_id: 1, ..Default::default() }, &host.projects);
    let mut ctx = Context::new(host.theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
    let on_card = format!("{}  ", ng::OUTSIDE_CAPTURE);
    let capturing = LiveAudienceSummary { mic_live: true, mic_captions_live: true, ..Default::default() };
    // The speech recognition page can capture even with all workflow nodes off.
    for project in [&mut host.projects.saved[0], host.projects.active.as_mut().unwrap()] {
        for node in &mut project.graph.nodes {
            node.settings.insert("enabled".into(), false.into());
        }
    }
    let states = [
        ("mic-idle", LiveAudienceSummary { translation_live: true, ..Default::default() }, false, "マイクは収音していません  0/4 ノードが動作中".to_string()),
        ("outside", capturing.clone(), false, ng::sidebar::OUTSIDE_CAPTURE.to_string()),
        ("counted", capturing, true, "収音中  3/4 ノードが動作中".to_string()),
    ];
    for (state, audience, nodes_on, detail) in states {
        host.audience = audience;
        if nodes_on {
            for project in [&mut host.projects.saved[0], host.projects.active.as_mut().unwrap()] {
                for id in ["tpl.mic", "tpl.asr", "tpl.caption"] {
                    project.graph.set_node_enabled(id, true).unwrap();
                }
            }
        }
        for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
        save_offscreen_png(&target, &format!("capture-row-{state}.png"));
        let tree = ctx.accessibility();
        let texts = |n: &cpui::accesskit::Node| {
            [n.label(), n.description(), n.value()].into_iter().flatten().map(str::to_owned).collect::<Vec<_>>()
        };
        let row = tree.nodes.iter().find_map(|(_, n)| n.label().filter(|label| label.starts_with("2 / 2  ")))
            .expect("the applied workflow has a row");
        let rest = row.strip_prefix(&format!("2 / 2  字幕だけ  {detail}")).unwrap_or_else(|| panic!("{state}: {row}"));
        assert!(rest.starts_with("  ") || rest.starts_with('\n'), "{state}: {row}");
        assert_eq!(row.contains("ノードが動作中"), state != "outside", "{state}: {row}");
        // The microphone and speech recognition cards carry the same words before their summary.
        let cards = tree.nodes.iter()
            .filter(|(_, n)| !n.label().is_some_and(|label| label.starts_with("2 / 2  ")))
            .flat_map(|(_, n)| texts(n))
            .filter(|text| text.contains(&on_card))
            .count();
        eprintln!("capture row {state}: {row} / {cards} cards");
        assert_eq!(cards, if state == "outside" { 2 } else { 0 }, "{state}");
    }
    run.shutdown();
}

#[test]
fn workflow_switches_are_disabled_under_a_dialog_and_work_again_after_it_closes() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    host.projects.saved.truncate(2);
    let mut ctx = Context::new(host.theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    let names = [
        ng::sidebar::DEFAULT_NAME.to_string(),
        host.projects.saved[0].name.clone(),
        host.projects.saved[1].name.clone(),
    ];
    // Each row's switch as (disabled, bounds), and each row as (label, bounds), from the top.
    let list = |ctx: &Context| {
        let tree = ctx.accessibility();
        let mut switches: Vec<_> = tree.nodes.iter()
            .filter(|(_, n)| n.role() == Role::Switch && n.label().is_some_and(|label| names.iter().any(|name| name == label)))
            .map(|(_, n)| (n.is_disabled(), n.bounds().unwrap()))
            .collect();
        switches.sort_by(|a, b| a.1.y0.total_cmp(&b.1.y0));
        let rows: Vec<_> = (1..=3).map(|index| {
            let prefix = format!("{index} / 3  ");
            tree.nodes.iter().find_map(|(_, n)| {
                let label = n.label().filter(|label| label.starts_with(&prefix))?;
                Some((label.to_owned(), n.bounds().unwrap()))
            }).unwrap()
        }).collect();
        (switches, rows)
    };
    let (free, rows) = list(&ctx);
    assert_eq!(free.len(), 3);
    assert!(free.iter().all(|(disabled, _)| !disabled));
    save_offscreen_png(&target, "row-switches-free.png");

    let plus = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
        (n.role() == Role::Button && n.label() == Some(&ng::stage2::NEW_WORKFLOW.to_string())).then(|| n.bounds()).flatten()
    }).expect("the list offers a new workflow");
    click_graph_control(&mut ctx, &mut target, &mut host, plus);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert!(host.view.template_dialog.open);
    save_offscreen_png(&target, "row-switches-under-dialog.png");
    let (covered, covered_rows) = list(&ctx);
    assert!(covered.iter().all(|(disabled, _)| *disabled), "a switch that takes no press is drawn disabled: {covered:?}");
    // Only the switches change: the rows keep their lines and their place.
    assert_eq!(covered_rows, rows);
    assert_eq!(covered.iter().map(|s| s.1).collect::<Vec<_>>(), free.iter().map(|s| s.1).collect::<Vec<_>>());
    click_graph_control(&mut ctx, &mut target, &mut host, covered[0].1);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert_eq!(host.stops, 0);
    assert!(host.view.template_dialog.open);

    ctx.input.push_key(Key::Escape);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert!(!host.view.template_dialog.open);
    assert_eq!(list(&ctx), (free.clone(), rows));
    // The default workflow is running, so its switch stops it.
    click_graph_control(&mut ctx, &mut target, &mut host, free[0].1);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert_eq!(host.stops, 1);
    run.shutdown();
}

#[test]
fn bottom_bar_and_view_tools_are_disabled_under_a_dialog_while_stop_stays_enabled() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    host.projects.saved.truncate(2);
    let mut ctx = Context::new(host.theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }

    let notifications = ng::NOTIFICATIONS.to_string();
    let zoom_in = ng::ZOOM_IN.to_string();
    let reset_zoom = ng::RESET_ZOOM.to_string();
    let zoom_out = ng::ZOOM_OUT.to_string();
    let fit_view = ng::FIT_VIEW.to_string();
    let view_options = ng::view::OPTIONS.to_string();
    let stop_all = flow_text::STOP_ALL.to_string();
    let mute = voice_ui::MUTE_ROW.to_string();

    let state_of = |ctx: &Context, needle: &str| {
        ctx.accessibility().nodes.iter().find_map(|(_, n)| {
            let label = n.label()?;
            (n.role() == Role::Button && label.contains(needle))
                .then(|| (n.is_disabled(), n.bounds().unwrap()))
        }).unwrap_or_else(|| panic!("expected control matching {needle:?}"))
    };

    // Before opening a dialog: bottom bar and view tools are enabled.
    for label in [&notifications, &zoom_in, &reset_zoom, &zoom_out, &fit_view, &view_options, &mute, &stop_all] {
        assert!(!state_of(&ctx, label).0, "{label} should be enabled before dialog");
    }
    save_offscreen_png(&target, "2528-free.png");

    // Open the template dialog from the sidebar "+".
    let plus = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
        (n.role() == Role::Button && n.label() == Some(&ng::stage2::NEW_WORKFLOW.to_string())).then(|| n.bounds()).flatten()
    }).expect("the list offers a new workflow");
    click_graph_control(&mut ctx, &mut target, &mut host, plus);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert!(host.view.template_dialog.open);
    save_offscreen_png(&target, "2528-under-dialog.png");

    // Under the dialog: Stop stays enabled, while Notifications, Mute, and all view tools are disabled.
    assert!(!state_of(&ctx, &stop_all).0, "Stop must remain enabled under a dialog");
    for label in [&notifications, &zoom_in, &reset_zoom, &zoom_out, &fit_view, &view_options, &mute] {
        assert!(state_of(&ctx, label).0, "{label} must be drawn disabled under a dialog");
    }

    // Clicking Notifications or Fit View under the dialog does nothing.
    let bell_bounds = state_of(&ctx, &notifications).1;
    click_graph_control(&mut ctx, &mut target, &mut host, bell_bounds);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert!(host.view.template_dialog.open);
    assert!(ctx.accessibility().nodes.iter().all(|(_, n)| n.label() != Some(&ng::CLOSE_NOTIFICATIONS.to_string())));

    // Close the dialog with Escape: everything returns to enabled.
    ctx.input.push_key(Key::Escape);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert!(!host.view.template_dialog.open);
    for label in [&notifications, &zoom_in, &reset_zoom, &zoom_out, &fit_view, &view_options, &mute, &stop_all] {
        assert!(!state_of(&ctx, label).0, "{label} should be enabled again after dialog closes");
    }
    run.shutdown();
}

#[test]
fn controls_behind_a_dialog_are_disabled_and_return_when_it_closes() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    host.projects.saved.truncate(2);
    let mut ctx = Context::new(host.theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }

    let collapse = ng::sidebar::COLLAPSE.to_string();
    let find = ng::sidebar::FIND.to_string();
    let fold_list = ng::sidebar::FOLD_LIST.to_string();
    let new_wf = ng::stage2::NEW_WORKFLOW.to_string();
    let log_page = ng::sidebar::LOG.to_string();
    let resources_page = ng::sidebar::RESOURCES.to_string();
    let settings_page = ng::sidebar::SETTINGS.to_string();
    let edit_copy = ng::bar::EDIT_COPY.to_string();
    let add_node = ng::stage2::ADD_NODE.to_string();
    let search_nodes = ng::SEARCH_LIST.to_string();
    let stop_all = flow_text::STOP_ALL.to_string();

    let button_disabled = |ctx: &Context, exact_or_prefix: &str, exact: bool| -> bool {
        ctx.accessibility().nodes.iter().find_map(|(_, n)| {
            let label = n.label()?;
            let matches = if exact { label == exact_or_prefix } else { label.starts_with(exact_or_prefix) };
            (n.role() == Role::Button && matches).then(|| n.is_disabled())
        }).unwrap_or_else(|| panic!("expected button matching {exact_or_prefix:?}"))
    };

    // Before opening a dialog: sidebar, workflow rows, workflow island, and canvas toolbar are enabled.
    for (label, exact) in [
        (&collapse, true),
        (&find, true),
        (&fold_list, true),
        (&new_wf, true),
        (&log_page, true),
        (&resources_page, true),
        (&settings_page, true),
        (&edit_copy, true),
        (&add_node, true),
        (&search_nodes, true),
        (&stop_all, true),
    ] {
        assert!(!button_disabled(&ctx, label, exact), "{label} should be enabled before dialog");
    }
    assert!(!button_disabled(&ctx, "1 / 3  ", false), "first workflow row should be enabled before dialog");

    // Open the template dialog.
    let plus = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
        (n.role() == Role::Button && n.label() == Some(&new_wf)).then(|| n.bounds()).flatten()
    }).expect("the list offers a new workflow");
    click_graph_control(&mut ctx, &mut target, &mut host, plus);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert!(host.view.template_dialog.open);
    save_offscreen_png(&target, "2529-expanded-under-dialog.png");

    // Under the dialog: Stop stays enabled, while every control behind the dialog is disabled.
    assert!(!button_disabled(&ctx, &stop_all, true), "Stop must remain enabled under a dialog");
    for (label, exact) in [
        (&collapse, true),
        (&find, true),
        (&fold_list, true),
        (&new_wf, true),
        (&log_page, true),
        (&resources_page, true),
        (&settings_page, true),
        (&edit_copy, true),
        (&add_node, true),
        (&search_nodes, true),
    ] {
        assert!(button_disabled(&ctx, label, exact), "{label} must be disabled behind a dialog");
    }
    for prefix in ["1 / 3  ", "2 / 3  ", "3 / 3  "] {
        assert!(button_disabled(&ctx, prefix, false), "workflow row {prefix:?} must be disabled behind a dialog");
    }

    // Close the dialog with Escape: everything returns to enabled.
    ctx.input.push_key(Key::Escape);
    for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
    assert!(!host.view.template_dialog.open);
    for (label, exact) in [
        (&collapse, true),
        (&find, true),
        (&fold_list, true),
        (&new_wf, true),
        (&log_page, true),
        (&resources_page, true),
        (&settings_page, true),
        (&edit_copy, true),
        (&add_node, true),
        (&search_nodes, true),
        (&stop_all, true),
    ] {
        assert!(!button_disabled(&ctx, label, exact), "{label} should be enabled again after dialog closes");
    }
    assert!(!button_disabled(&ctx, "1 / 3  ", false), "first workflow row should be enabled again after dialog closes");

    // Also verify compact rail mode behind a dialog using the real app (which handles Collapse).
    let mut app = run.build_app();
    let mut app_ctx = Context::new(app.theme().to_cpui_theme());
    app_ctx.set_window_focused(true);
    let mut app_target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut app_ctx, &mut app_target, &mut app, 4);
    click_access_node(&mut app_ctx, &mut app_target, &mut app, &collapse);
    step_frames(&mut app_ctx, &mut app_target, &mut app, 4);
    app.node_graph_mut().template_dialog.open_dialog();
    step_frames(&mut app_ctx, &mut app_target, &mut app, 4);
    assert!(app.node_graph().template_dialog.open);
    save_offscreen_png(&app_target, "2529-compact-under-dialog.png");

    let expand = ng::sidebar::EXPAND.to_string();
    let workflows = ng::sidebar::WORKFLOWS.to_string();
    assert!(!button_disabled(&app_ctx, &stop_all, true), "Stop must remain enabled in compact mode");
    for label in [&expand, &workflows, &log_page, &resources_page, &settings_page] {
        assert!(button_disabled(&app_ctx, label, true), "compact rail {label} must be disabled behind a dialog");
    }
    run.shutdown();
}

#[test]
fn the_details_of_a_recognition_list_its_models_and_a_download_asks_first() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    app.node_graph_mut().drawer = DetailDrawer::Node("asr.mic".into());
    let named = |ctx: &Context, role: Role, name: &str| {
        let nodes = ctx.accessibility().nodes;
        nodes.into_iter().map(|(_, n)| n).find(|n| n.role() == role && [n.label(), n.value()].iter().flatten().any(|words| words.contains(name)))
    };
    let end = Instant::now() + TIMEOUT;
    while !ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::RadioButton) {
        assert!(Instant::now() < end, "the list of models did not come");
        step_frames(&mut ctx, &mut target, &mut app, 1);
    }
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "node-details-models.png");

    // The state and the commands stay while the settings between them scroll.
    let state = |ctx: &Context| named(ctx, Role::Status, &ng::stage2::STATUS_PREFIX_STOPPED.to_string()).and_then(|n| n.bounds()).expect("the state");
    let delete = |ctx: &Context| named(ctx, Role::Button, &ng::stage2::INSPECTOR_DELETE_NODE.to_string()).and_then(|n| n.bounds()).expect("Delete");
    let radio = |ctx: &Context| ctx.accessibility().nodes.iter().find(|(_, n)| n.role() == Role::RadioButton).and_then(|(_, n)| n.bounds()).expect("a model");
    let before = (state(&ctx), delete(&ctx), radio(&ctx));
    ctx.input.pointer = Some(middle(before.2));
    ctx.input.scroll = 120.;
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.scroll = 0.;
    step_frames(&mut ctx, &mut target, &mut app, 30);
    assert_eq!((state(&ctx), delete(&ctx)), (before.0, before.1));
    assert!(radio(&ctx).y0 < before.2.y0 - 40., "the list did not scroll");
    ctx.input.scroll = -400.;
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.scroll = 0.;
    ctx.input.pointer = None;
    step_frames(&mut ctx, &mut target, &mut app, 30);

    // Nothing is on this PC. A press on the row does nothing, and one on its button asks first.
    let (x, y) = middle(radio(&ctx));
    click_at(&mut ctx, &mut target, &mut app, x, y);
    assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog));
    let first = ctx.accessibility().nodes.into_iter().map(|(_, n)| n).find(|n| n.role() == Role::RadioButton);
    let first = first.and_then(|n| n.label().map(str::to_owned)).expect("the name of the first model");
    let get = named(&ctx, Role::Button, &astarot_i18n::tr!(astarot_i18n::keys::model_catalog::REVIEW_NAMED, name = &first).to_string());
    let (x, y) = middle(get.and_then(|n| n.bounds()).expect("the way to get the first model"));
    click_at(&mut ctx, &mut target, &mut app, x, y);
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog), "the review with the license and the size");
    save_offscreen_png(&target, "node-details-review.png");
    assert!(!app.downloads_mut().is_busy(), "a download started without consent");

    // Escape leaves the review alone, and the panel only with the next press.
    for open in [true, false] {
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Dialog));
        assert_eq!(matches!(app.node_graph().drawer, DetailDrawer::Node(_)), open);
    }
    assert!(!app.downloads_mut().is_busy());
    run.shutdown();
}

#[test]
fn tab_stays_in_a_graph_dialog_and_on_stop_all() {
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 720., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let stop = flow_text::STOP_ALL.to_string();
    let close = ng::INSPECTOR_CLOSE.to_string();
    let mut template = vec![ng::stage2::TEMPLATE_NAME_LABEL.to_string()];
    template.extend(WorkflowTemplate::ALL.map(template_name));
    template.push(ng::stage2::TEMPLATE_CREATE_BUTTON.to_string());
    let mut add = [
        ng::stage2::ADD_NODE_TITLE, ng::stage2::PALETTE_ALL_PORTS, ng::PORT_AUDIO, ng::PORT_TEXT,
        ng::stage2::PALETTE_EVENT, ng::PORT_IMAGE, ng::stage2::PALETTE_ALL,
        ng::stage2::PALETTE_RECENT, ng::stage2::PALETTE_FAVORITES,
    ].map(|label| label.to_string()).to_vec();
    add.extend(NodeCategory::ALL.map(astarot_ui::node_graph::catalog::category_label));
    for category in NodeCategory::ALL {
        // The recognition services have no nodes here: they run on Windows alone.
        let kinds = ADDABLE_NODE_KINDS.iter().filter(|kind| !is_recognition(kind) || **kind == "core.asr.speechcpp");
        for kind in kinds.filter(|kind| category_for_kind(kind) == category) {
            let name = display_kind_name(kind);
            add.push(if requires_consent_kind(kind) { format!("{name} ({})", ng::stage2::STATUS_CONFIRM_ARIA) } else { name });
        }
    }
    add.push(ng::stage2::PALETTE_FAVORITE.to_string());
    for (opener, mut round) in [(ng::stage2::NEW_WORKFLOW, template), (ng::stage2::ADD_NODE, add)] {
        round.extend([stop.clone(), close.clone()]);
        click_access_node(&mut ctx, &mut target, &mut app, &opener.to_string());
        let mut press = |ctx: &mut Context, key: Key, shift: bool| {
            ctx.input.shift = shift;
            ctx.input.push_key(key);
            step_frames(ctx, &mut target, &mut app, 1);
            ctx.input.shift = false;
            focused_label(ctx)
        };
        // Twice round, so that Tab also goes on from the last control to the first.
        let forward: Vec<_> = (0..round.len() * 2).map(|_| press(&mut ctx, Key::Tab, false)).collect();
        let expected: Vec<_> = round.iter().cycle().skip(1).take(forward.len()).cloned().collect();
        assert_eq!(forward, expected);
        let back: Vec<_> = (0..round.len()).map(|_| press(&mut ctx, Key::Tab, true)).collect();
        let expected: Vec<_> = round.iter().rev().cloned().collect();
        assert_eq!(back, expected);

        // Stop answers the keyboard over the dialog, arming inline confirmation in place without
        // opening a nested modal; Escape disarms it and returns focus to Stop while keeping the
        // underlying dialog open.
        assert_eq!(press(&mut ctx, Key::Tab, true), close);
        assert_eq!(press(&mut ctx, Key::Tab, true), stop);
        assert_eq!(press(&mut ctx, Key::Enter, false), flow_text::CONFIRM_STOP_ALL.to_string());
        assert!(stop_question(&ctx).is_some());
        press(&mut ctx, Key::Escape, false);
        step_frames(&mut ctx, &mut target, &mut app, 3);
        assert_eq!(stop_question(&ctx), None);
        assert_eq!(focused_label(&ctx), stop);
        assert!(app.node_graph().template_dialog.open || app.node_graph().add_dialog.is_open());

        // Create takes no press without a name, and Tab goes on past it.
        if app.node_graph().template_dialog.open {
            app.node_graph_mut().template_dialog.name.clear();
            round.retain(|label| *label != ng::stage2::TEMPLATE_CREATE_BUTTON.to_string());
            for label in round.iter().cycle().skip(round.len() - 1).take(round.len()) {
                ctx.input.push_key(Key::Tab);
                step_frames(&mut ctx, &mut target, &mut app, 1);
                assert_eq!(focused_label(&ctx), *label);
            }
        }
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 3);
        assert!(!app.node_graph().template_dialog.open && !app.node_graph().add_dialog.is_open());
    }
    run.shutdown();
}

#[test]
fn tab_stays_in_the_consent_dialog_and_on_stop_all() {
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let mut app = run.build_app();
    let stop = flow_text::STOP_ALL.to_string();
    let talk_ai = [ng::stage2::CONSENT_TALK_AI_C1, ng::stage2::CONSENT_TALK_AI_C2, ng::stage2::CONSENT_TALK_AI_C3];
    let chatbox = [ng::stage2::CONSENT_CHATBOX_C1, ng::stage2::CONSENT_CHATBOX_C2, ng::stage2::CONSENT_CHATBOX_C3];
    let plugin = [ng::stage2::PLUGIN_DATA, ng::stage2::PLUGIN_RIGHTS, ng::stage2::PLUGIN_BOTH_SIDES, ng::stage2::PLUGIN_ONCE];
    // In the low window the dialog is taller than the window and scrolls.
    for (kind, checks, (width, height)) in [
        ("core.talk_ai", talk_ai.as_slice(), (1280., 720.)),
        ("core.chatbox", chatbox.as_slice(), (1280., 720.)),
        ("core.talk_ai", talk_ai.as_slice(), (480., 240.)),
        ("core.plugin", plugin.as_slice(), (1280., 720.)),
        ("core.plugin", plugin.as_slice(), (480., 240.)),
    ] {
        let asked = (kind == "core.plugin").then(|| PluginConsent::Register { program: Candidate::example(), replace: None });
        let (cancel, confirm) = if asked.is_some() {
            (ng::stage2::PLUGIN_DENY.to_string(), ng::stage2::PLUGIN_ALLOW.to_string())
        } else {
            (ng::stage2::CONSENT_CANCEL.to_string(), ng::stage2::CONSENT_CONFIRM.to_string())
        };
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(width, height, 1.);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        app.node_graph_mut().pending_consent = Some(PendingConsent {
            plugin: asked,
            route: None,
            node_id: "asked".into(),
            node_kind: kind.into(),
            node_name: "Asked".into(),
            plan_name: "Stream".into(),
            checks: Vec::new(),
        });
        step_frames(&mut ctx, &mut target, &mut app, 4);
        let mut press = |ctx: &mut Context, key: Key, shift: bool| {
            ctx.input.shift = shift;
            ctx.input.push_key(key);
            step_frames(ctx, &mut target, &mut app, 1);
            ctx.input.shift = false;
            step_frames(ctx, &mut target, &mut app, 1);
            let nodes = ctx.accessibility();
            let seen = nodes.nodes.iter().find(|(id, _)| *id == nodes.focus).and_then(|(_, n)| n.bounds()).expect("the control with the keyboard");
            assert!(seen.y0 >= -0.5 && seen.y1 <= f64::from(height) + 0.5, "{kind} at {height}: {} is out of view at {seen:?}", focused_label(ctx));
            focused_label(ctx)
        };

        // Turning it on takes no press before every check has its mark, and Tab goes past it.
        let mut round: Vec<_> = checks.iter().map(ToString::to_string).chain([cancel.clone(), stop.clone()]).collect();
        let forward: Vec<_> = (0..round.len() * 2).map(|_| press(&mut ctx, Key::Tab, false)).collect();
        let expected: Vec<_> = round.iter().cycle().take(forward.len()).cloned().collect();
        assert_eq!(forward, expected, "{kind} at {height}");
        let back: Vec<_> = (0..round.len()).map(|_| press(&mut ctx, Key::Tab, true)).collect();
        let expected: Vec<_> = round.iter().rev().cycle().skip(1).take(round.len()).cloned().collect();
        assert_eq!(back, expected, "{kind} at {height}");

        // Stop answers the keyboard over the consent dialog, arming inline confirmation in place
        // without opening a nested modal; Escape disarms it and keeps the consent dialog open.
        assert_eq!(press(&mut ctx, Key::Enter, false), flow_text::CONFIRM_STOP_ALL.to_string());
        assert!(stop_question(&ctx).is_some());
        press(&mut ctx, Key::Escape, false);
        assert_eq!(stop_question(&ctx), None);
        assert_eq!(focused_label(&ctx), stop);

        for check in checks {
            assert_eq!(press(&mut ctx, Key::Tab, false), check.to_string());
            let nodes = ctx.accessibility();
            let (_, turn_on) = nodes.nodes.iter().find(|(_, n)| n.label() == Some(&confirm)).expect("the button that turns it on");
            assert!(turn_on.is_disabled(), "{kind} at {height}: before \"{check}\" has its mark");
            press(&mut ctx, Key::Space, false);
        }
        round.insert(checks.len() + 1, confirm.clone());
        for label in round.iter().cycle().skip(checks.len()).take(round.len()) {
            assert_eq!(press(&mut ctx, Key::Tab, false), *label, "{kind} at {height}");
        }
        // Going round neither approved the node nor changed a check.
        let pending = app.node_graph().pending_consent.as_ref().expect("the question is still open");
        assert_eq!(pending.checks, vec![true; checks.len()]);
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 3);
        assert!(app.node_graph().pending_consent.is_none());
    }
    run.shutdown();
}

/// A plugin that failed stays stopped until its workflow is applied again, so the workflow on
/// screen can be applied although nothing in it changed.
#[cfg(unix)]
#[test]
fn a_workflow_can_be_applied_again_after_its_plugin_failed() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core().clone();
    let folder = tempfile::tempdir().unwrap();
    let manifest = json!({"id":"broken","version":"1","license":"MIT","os":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"program":"child","protocol":1,"kind":"text.final"});
    std::fs::write(folder.path().join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::write(folder.path().join("child"), "#!/bin/sh\n/bin/cat >/dev/null\nexit 9\n").unwrap();
    let mut p = core.default_project().duplicate("Broken".into());
    p.graph = Default::default();
    let ids = [("core.chat", 0), ("core.plugin", 300), ("core.file.srt", 600)].map(|(kind, x)| p.graph.add_node(kind, [x, 0]).unwrap());
    p.graph.connect_ports(&ids[0], "text", &ids[1], "text").unwrap();
    p.graph.connect_ports(&ids[1], "text", &ids[2], "text").unwrap();
    let program = Candidate::read(folder.path()).unwrap();
    core.install_plugin(&program, None).unwrap().entry.bind(&mut p, &ids[1]).unwrap();
    core.enable_plugin(&mut p, &ids[1]).unwrap();
    let p = core.save_project(p).unwrap();
    assert!(core.select_project(p.clone(), core.delivery_epoch()));
    core.start_files(&p, run._dir.path(), core.delivery_epoch()).unwrap();
    let mut view = GraphViewState::default();
    view.last_plan_id = p.id;
    view.save(&core.config().environment().state_dir).unwrap();

    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let apply = ng::APPLY_ROUTE.to_string();
    let takes_press = |ctx: &Context| {
        let tree = ctx.accessibility();
        let (_, button) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(&apply)).expect("the apply command");
        !button.is_disabled()
    };
    assert!(!takes_press(&ctx), "it is applied");

    core.process_message(&astarot_core::controller::messages::CHAT, "synthetic", None, None, None, None);
    let deadline = Instant::now() + TIMEOUT;
    while core.plugin_fault(p.id, &ids[1]).is_none() {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    click_access_node(&mut ctx, &mut target, &mut app, "文の変換（broken）");
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "plugin-failed.png");
    let advice = tr!(ng::stage2::PLUGIN_RESTART, apply = ng::APPLY_ROUTE.to_string()).to_string();
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(&advice) || n.label() == Some(&advice)));
    assert!(takes_press(&ctx));
    click_access_node(&mut ctx, &mut target, &mut app, &apply);
    let deadline = Instant::now() + TIMEOUT;
    while core.plugin_fault(p.id, &ids[1]).is_some() {
        assert!(Instant::now() < deadline, "applying it again left the plugin stopped");
        step_frames(&mut ctx, &mut target, &mut app, 1);
    }
    assert_eq!(core.active_project(), Some(p));
    run.shutdown();
}

/// One program where text is received and where it is sent to VRChat: the panel of each node says
/// so for as long as it is the case, in a narrow window and at double size too.
#[test]
fn a_plugin_on_both_sides_says_so_in_the_panel_of_each_node() {
    for (lang, width, scale) in [("ja", 1280.0, 100), ("en", 480.0, 100), ("ja", 1280.0, 200)] {
        let _lang = astarot_i18n::testing::use_language(lang);
        let run = TestRealtime::start();
        let core = run.realtime.backend().core().clone();
        core.config().set("UI_SCALING", json!(scale)).unwrap();
        let entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let mut p = core.default_project().duplicate("Both".into());
        p.graph = Default::default();
        let mut plugins = Vec::new();
        for (y, from, to) in [(0, "core.ocr", "core.file.srt"), (240, "core.chat", "core.chatbox")] {
            let ids = [(from, 0), ("core.plugin", 340), (to, 680)].map(|(kind, x)| p.graph.add_node(kind, [x, y]).unwrap());
            p.graph.connect_ports(&ids[0], "text", &ids[1], "text").unwrap();
            p.graph.connect_ports(&ids[1], "text", &ids[2], "text").unwrap();
            if to == "core.chatbox" {
                p.graph.nodes.iter_mut().find(|n| n.id == ids[2]).unwrap().confirm_consent();
                p.graph.set_node_enabled(&ids[2], true).unwrap();
            }
            entry.bind(&mut p, &ids[1]).unwrap();
            plugins.push(ids[1].clone());
        }
        for id in &plugins {
            core.enable_plugin(&mut p, id).unwrap();
        }
        let p = core.save_project(p).unwrap();
        let mut view = GraphViewState::default();
        view.last_plan_id = p.id;
        view.save(&core.config().environment().state_dir).unwrap();
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(width, 720.0, 1.0);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        save_offscreen_png(&target, &format!("plugin-both-{lang}-{width}-{scale}-graph.png"));
        let told = ng::stage2::PLUGIN_CROSSING.to_string();
        for id in &plugins {
            app.node_graph_mut().canvas.request_focus_node(id.clone());
            step_frames(&mut ctx, &mut target, &mut app, 2);
            ctx.input.push_key(Key::Enter);
            step_frames(&mut ctx, &mut target, &mut app, 4);
            save_offscreen_png(&target, &format!("plugin-both-{lang}-{width}-{scale}-panel.png"));
            let tree = ctx.accessibility();
            let shown = tree.nodes.iter().find(|(_, n)| n.label() == Some(&told) || n.value() == Some(&told));
            let bounds = shown.unwrap_or_else(|| panic!("{lang} {width} {scale}: no warning for {id}")).1.bounds().unwrap();
            // At double size the panel scrolls to its last lines.
            let bottom = if scale == 100 { bounds.y1 } else { bounds.y0 + 100.0 };
            assert!(bounds.x0 >= 0.0 && bounds.x1 <= f64::from(width) && bottom <= 660.0, "{lang} {width} {scale}: {bounds:?}");
            ctx.input.push_key(Key::Escape);
            step_frames(&mut ctx, &mut target, &mut app, 3);
        }
        run.shutdown();
    }
}

#[test]
fn language_assignments_live_in_the_speech_drawer() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let config = run.realtime.config();
    config.update("VOICE_SETTINGS", |saved| {
        let mut value = saved.clone();
        value["language_voices"] = json!({"ja":{"model":"multilingual","voice":"hana"}});
        value
    });
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.0, 900.0, 1.0);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let routing_model = astarot_i18n::keys::voice::ROUTING_MODEL.to_string();
    let routing_language = astarot_i18n::keys::voice::ROUTING_LANGUAGE.to_string();
    let fields = |ctx: &Context| ctx.accessibility().nodes.iter()
        .filter(|(_, n)| n.role() == Role::ComboBox && matches!(n.label(), Some(label) if label == routing_model || label == routing_language)).count();
    assert_eq!(fields(&ctx), 0);
    app.node_graph_mut().drawer = DetailDrawer::Node("tts.self".into());
    step_frames(&mut ctx, &mut target, &mut app, 12);
    ctx.input.pointer = Some((1070., 520.));
    ctx.input.scroll = 850.;
    step_frames(&mut ctx, &mut target, &mut app, 1);
    ctx.input.scroll = 0.;
    step_frames(&mut ctx, &mut target, &mut app, 10);
    save_offscreen_png(&target, "tts-language.png");
    assert_eq!(fields(&ctx), 2);
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::TextInput && n.value() == Some("hana")));
    run.shutdown();
}

#[test]
fn sidebar_stop_confirms_where_the_switch_was() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core().clone();
    let folder = tempfile::tempdir().unwrap();
    let saved = record_files(&core, folder.path());
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1480., 1010., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 6);
    let switch = ctx.accessibility().nodes.iter().find_map(|(_, n)| {
        (n.role() == Role::Switch && n.label() == Some(&saved.name)).then(|| n.bounds()).flatten()
    }).unwrap();
    let (x, y) = middle(switch);
    click_at(&mut ctx, &mut target, &mut app, x, y);
    step_frames(&mut ctx, &mut target, &mut app, 3);
    save_offscreen_png(&target, "sidebar.png");
    let label = flow_text::CONFIRM_STOP_ALL.to_string();
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some(&label)
        && n.bounds().is_some_and(|b| b.x0 <= x as f64 && b.x1 >= x as f64 && b.y0 <= y as f64 && b.y1 >= y as f64)));
    assert!(core.saving_files());
    click_at(&mut ctx, &mut target, &mut app, x, y);
    assert!(core.saving_files(), "the second click came too early");
    advance_time(&mut ctx, Duration::from_millis(500));
    step_frames(&mut ctx, &mut target, &mut app, 2);
    click_at(&mut ctx, &mut target, &mut app, x, y);
    assert!(!core.saving_files());
    run.shutdown();
}

#[test]
fn custom_background_follows_the_graph_and_falls_back_when_the_file_is_missing() {
    use astarot_core::config::{ThemeBackground, keys};
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let config = run.realtime.config();
    config.write(keys::UI_LANGUAGE, "ja".to_owned()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("夕暮れ.png");
    // A wide scene makes stretching and cropping easy to distinguish.
    image::RgbImage::from_fn(1200, 600, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let ridge = |a: f32| 310. + a * 65. + (x / 105. + a * 1.8).sin() * 62. + (x / 37. + a).cos() * 14.;
        let t = (y / 340.).min(1.);
        image::Rgb(if y > ridge(3.) { [18, 30, 57] }
            else if y > ridge(2.) { [50, 67, 112] }
            else if y > ridge(1.) { [103, 92, 146] }
            else if y > ridge(0.) { [177, 113, 143] }
            else if (x - 815.).hypot(y - 195.) < 61. { [255, 248, 195] }
            else { [(62. + 190. * t) as u8, (85. + 86. * t) as u8, (167. - 39. * t) as u8] })
    }).save(&path).unwrap();
    let mut saved = config.read(keys::THEME);
    saved.preset = "custom".into();
    config.write(keys::THEME, saved.clone()).unwrap();
    use astarot_platform::{DialogKey, DialogService, QueuedDialogs};
    use astarot_i18n::keys::config_page::appearance::theme as words;
    let dialogs = Arc::new(QueuedDialogs::new());
    let mut platform = Platform::noop("0.10.0-test", true);
    platform.dialogs = dialogs.clone();
    let mut app = SettingsApp::new(config.clone(), platform, jp_font_config())
        .with_graph_workspace(true)
        .with_realtime(Arc::clone(&run.realtime))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 800., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 6);
    let canvas = app.node_graph().canvas.viewport;
    let sample = |target: &Offscreen| {
        let shot = target.snapshot();
        shot.pixels[(canvas.y as usize + 90) * shot.width as usize + canvas.x as usize + 100]
    };
    let plain = sample(&target);
    saved.custom.background = Some(ThemeBackground { path: path.to_str().unwrap().into(), opacity: 55 });
    config.write(keys::THEME, saved.clone()).unwrap();
    let end = Instant::now() + TIMEOUT;
    while sample(&target) == plain {
        assert!(Instant::now() < end, "the graph never displayed the background");
        step_frames(&mut ctx, &mut target, &mut app, 2);
    }
    let strong = sample(&target);
    save_offscreen_png(&target, "background-55.png");
    saved.custom.background.as_mut().unwrap().opacity = 0;
    config.write(keys::THEME, saved.clone()).unwrap();
    step_frames(&mut ctx, &mut target, &mut app, 6);
    assert_eq!(sample(&target), plain);
    saved.custom.background.as_mut().unwrap().opacity = 25;
    config.write(keys::THEME, saved.clone()).unwrap();
    step_frames(&mut ctx, &mut target, &mut app, 6);
    assert_ne!(sample(&target), plain);
    assert_ne!(sample(&target), strong);
    save_offscreen_png(&target, "background-25.png");
    app.open_common_settings();
    app.settings_frame_mut().open_page(PageId::Appearance);
    step_frames(&mut ctx, &mut target, &mut app, 6);
    ctx.input.pointer = Some((760., 520.));
    ctx.input.scroll = 680.;
    step_frames(&mut ctx, &mut target, &mut app, 10);
    save_offscreen_png(&target, "background-settings.png");
    let mut tall = offscreen_with_jp_fonts(1280., 1900., 1.);
    step_frames(&mut ctx, &mut tall, &mut app, 6);
    click_access_node(&mut ctx, &mut tall, &mut app, &words::REMOVE_IMAGE.to_string());
    let end = Instant::now() + TIMEOUT;
    while config.read(keys::THEME).custom.background.is_some() {
        assert!(Instant::now() < end, "remove the reference");
        step_frames(&mut ctx, &mut tall, &mut app, 2);
    }
    assert!(path.is_file());
    step_frames(&mut ctx, &mut tall, &mut app, 6);
    let (picker, _) = click_access_node_frame(&mut ctx, &mut tall, &mut app, &words::CHOOSE_IMAGE.to_string())
        .file_dialog.expect("open the image picker");
    let key = DialogKey::new("theme-background");
    assert!(dialogs.is_pending(&key));
    ctx.input.file_dialog = Some((picker, vec![path.clone()]));
    let end = Instant::now() + TIMEOUT;
    while config.read(keys::THEME).custom.background.is_none() {
        assert!(Instant::now() < end, "save the original path");
        step_frames(&mut ctx, &mut tall, &mut app, 2);
    }
    assert_eq!(config.read(keys::THEME), saved);
    app.open_graph_workspace();
    let missing = dir.path().join("missing.png");
    saved.custom.background.as_mut().unwrap().path = missing.to_str().unwrap().into();
    config.write(keys::THEME, saved).unwrap();
    step_frames(&mut ctx, &mut target, &mut app, 6);
    assert_eq!(sample(&target), plain);
    app.open_common_settings();
    app.settings_frame_mut().open_page(PageId::Appearance);
    let end = Instant::now() + TIMEOUT;
    let error = words::IMAGE_ERROR.to_string();
    while !ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(&error)) {
        assert!(Instant::now() < end, "show the failed image load");
        step_frames(&mut ctx, &mut tall, &mut app, 2);
    }
    std::fs::copy(&path, &missing).unwrap();
    let (picker, _) = click_access_node_frame(&mut ctx, &mut tall, &mut app, &words::CHOOSE_IMAGE.to_string())
        .file_dialog.expect("open the image picker");
    assert!(dialogs.is_pending(&key));
    ctx.input.file_dialog = Some((picker, vec![missing]));
    step_frames(&mut ctx, &mut tall, &mut app, 4);
    app.open_graph_workspace();
    step_frames(&mut ctx, &mut target, &mut app, 6);
    let end = Instant::now() + TIMEOUT;
    while sample(&target) == plain {
        assert!(Instant::now() < end, "reload the restored image at the same path");
        step_frames(&mut ctx, &mut target, &mut app, 2);
    }
    assert!(path.exists());
    run.shutdown();
}

#[test]
fn light_presets_follow_the_window_between_settings_and_graph() {
    use astarot_core::config::keys;
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    run.realtime.config().write(keys::UI_LANGUAGE, "ja".to_owned()).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., 900., 1.);
    step_frames(&mut ctx, &mut target, &mut app, 5);
    assert!(app.theme().to_cpui_theme().is_dark());
    for id in ["diurnal", "tabloid", "papyrus", "graphite"] {
        let mut saved = run.realtime.config().read(keys::THEME);
        saved.preset = id.into();
        run.realtime.config().write(keys::THEME, saved).unwrap();
        step_frames(&mut ctx, &mut target, &mut app, 6);
        let expected = SegalTheme::for_setting(id, "#261633", "#a47af5").palette;
        assert_eq!(app.theme().palette, expected);
        assert_eq!(app.theme().to_cpui_theme().is_dark(), id == "graphite");
        save_offscreen_png(&target, &format!("{id}-graph.png"));
        app.open_common_settings();
        app.settings_frame_mut().open_page(PageId::Appearance);
        step_frames(&mut ctx, &mut target, &mut app, 6);
        let name = segal_cpui::PRESETS
            .iter()
            .find(|p| astarot_core::config::Theme::preset_id(p.id) == id)
            .unwrap()
            .name();
        ctx.input.pointer = None;
        step_frames(&mut ctx, &mut target, &mut app, 8);
        save_offscreen_png(&target, &format!("{id}-settings.png"));
        if id == "diurnal" {
            let mut small = offscreen_with_jp_fonts(870., 654., 1.);
            step_frames(&mut ctx, &mut small, &mut app, 6);
            save_offscreen_png(&small, "diurnal-870.png");
            ctx.input.pointer = Some((750., 520.));
            ctx.input.scroll = 410.;
            step_frames(&mut ctx, &mut small, &mut app, 1);
            ctx.input.scroll = 0.;
            ctx.input.pointer = None;
            step_frames(&mut ctx, &mut small, &mut app, 6);
            save_offscreen_png(&small, "diurnal-870-light.png");
            step_frames(&mut ctx, &mut target, &mut app, 6);
        }
        assert_eq!(app.theme().palette, expected);
        assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some(name) && n.toggled() == Some(cpui::accesskit::Toggled::True)));
        app.open_graph_workspace();
        step_frames(&mut ctx, &mut target, &mut app, 4);
    }
    run.shutdown();
}

// The canvas behind the dialog can contain the same words.
fn palette_press(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, label: &str) {
    let bounds = ctx.accessibility().nodes.iter().rev().find_map(|(_, n)| {
        (n.role() == Role::Button && n.label() == Some(label)).then(|| n.bounds()).flatten()
    }).unwrap_or_else(|| panic!("palette button {label}"));
    let (x, y) = middle(bounds);
    click_at(ctx, target, app, x, y);
}

#[test]
fn palette_browses_categories_and_searches_across_them() {
    let _language = astarot_i18n::testing::use_language("ja");
    for (w, h, scale) in [(1280.,720.,100),(870.,654.,100),(640.,740.,100),(1280.,720.,150),(870.,654.,200)] {
        let run = TestRealtime::start();
        run.realtime.backend().core().config().set("UI_SCALING", json!(scale)).unwrap();
        let mut app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(w,h,1.);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        app.node_graph_mut().add_dialog.open(AddDialogMode::Palette);
        step_frames(&mut ctx, &mut target, &mut app, 5);
        save_offscreen_png(&target, &format!("palette-{w}-{scale}.png"));
        let glossary = ng::stage2::KIND_GLOSSARY.to_string();
        let has = |ctx: &Context| ctx.accessibility().nodes.iter().any(|(_,n)| n.role() == Role::Button && n.label() == Some(&glossary));
        assert!(has(&ctx));
        palette_press(&mut ctx,&mut target,&mut app,&ng::stage2::CAT_UTILITY.to_string());
        save_offscreen_png(&target, &format!("utility-{w}-{scale}.png"));
        assert!(!has(&ctx), "{w} {scale}");
        ctx.input.text = "glossary".into();
        step_frames(&mut ctx,&mut target,&mut app,1);
        ctx.input.text.clear();
        step_frames(&mut ctx,&mut target,&mut app,3);
        assert_eq!(app.node_graph().add_dialog.query,"glossary");
        assert!(has(&ctx));
        ctx.input.push_key(Key::Enter);
        step_frames(&mut ctx,&mut target,&mut app,2);
        assert_eq!(app.node_graph().canvas.placing_kind.as_deref(),Some("core.glossary"));
        run.shutdown();
    }
}

#[test]
fn palette_keeps_the_selected_kind_across_filters_and_reopens_on_all() {
    use astarot_core::config::keys;
    use ng::stage2 as words;
    let _language = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let mut saved = run.realtime.config().read(keys::THEME);
    saved.preset = "diurnal".into();
    run.realtime.config().write(keys::THEME, saved).unwrap();
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280.,720.,1.);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    app.node_graph_mut().add_dialog.open(AddDialogMode::Palette);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    let has = |ctx: &Context, name: &str| ctx.accessibility().nodes.iter().any(|(_,n)| n.role() == Role::Button && n.label() == Some(name));
    let mic = display_kind_name("core.mic");
    let speaker = display_kind_name("core.speaker");
    let glossary = display_kind_name("core.glossary");
    let key = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, k| {
        ctx.input.push_key(k);
        step_frames(ctx,target,app,3);
    };
    save_offscreen_png(&target,"palette-light.png");
    key(&mut ctx,&mut target,&mut app,Key::Right);
    assert!(has(&ctx,&mic) && !has(&ctx,&glossary));
    key(&mut ctx,&mut target,&mut app,Key::Down);
    palette_press(&mut ctx,&mut target,&mut app,&words::PALETTE_FAVORITE.to_string());
    palette_press(&mut ctx,&mut target,&mut app,&words::PALETTE_FAVORITES.to_string());
    assert!(has(&ctx,&speaker) && !has(&ctx,&mic));
    palette_press(&mut ctx, &mut target, &mut app, &speaker);
    assert_eq!(app.node_graph().canvas.placing_kind.as_deref(),Some("core.speaker"));
    key(&mut ctx,&mut target,&mut app,Key::Escape);
    app.node_graph_mut().add_dialog.open(AddDialogMode::Palette);
    step_frames(&mut ctx,&mut target,&mut app,4);
    assert!(has(&ctx,&mic) && has(&ctx,&glossary));
    palette_press(&mut ctx,&mut target,&mut app,&words::PALETTE_RECENT.to_string());
    assert!(has(&ctx,&speaker) && !has(&ctx,&mic));
    palette_press(&mut ctx,&mut target,&mut app,&ng::PORT_IMAGE.to_string());
    assert!(!has(&ctx,&speaker));
    assert!(app.node_graph().add_dialog.is_open());
    run.shutdown();
}
