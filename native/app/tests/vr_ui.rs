//! The launcher and the panel inside VR, from the controller to the core and back: a stand-in
//! SteamVR with a head and two controllers, the overlay's own thread, the app's thread for the
//! pages and a real core.
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_app::vr_ui::VrUiThread;
use astarot_core::backend::Options;
use astarot_core::config::{Environment, Platform, secrets::MemoryStore};
use astarot_core::vr_overlay::math::{self, Mat4};
use astarot_core::vr_overlay::panes::{Pane, launcher_pose};
use astarot_core::vr_overlay::pose;
use astarot_core::vr_overlay::runtime::fake::FakeVr;
use astarot_core::vr_overlay::runtime::{ControllerState, Device, HMD, TRIGGER_MASK};
use astarot_overlay::OverlayError;
use astarot_ui::RealtimeController;
use astarot_ui::io_flow::{IoFlow, ProjectAction};
use segal_cpui::FontConfig;
use serde_json::json;

const LEFT: Device = 1;
const RIGHT: Device = 2;
const TIMEOUT: Duration = Duration::from_secs(20);
/// Where the first row of the panel is, how far the next one is below it, and where the button
/// that closes the panel is, in the px of its page.
const FIRST_ROW: f64 = 82.;
const ROW_STEP: f64 = 56.;
const CLOSE: (f64, f64) = (450., 28.);
const PANEL_WIDTH: f64 = 480.;
/// The middle of a button of the launcher, in the px of its page: the workflows, and the captions.
const WORKFLOWS: (f64, f64) = (29., 125.);
const CAPTIONS: (f64, f64) = (313., 173.);
const LAUNCHER_WIDTH: f64 = 342.;

struct Headset {
    vr: FakeVr,
    controller: Arc<RealtimeController>,
    pages: Option<VrUiThread>,
    _dir: tempfile::TempDir,
}

fn wait(what: &str, ok: impl Fn() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Headset {
    /// The app with the launcher on and the workflows `names` saved, in a headset whose wearer
    /// looks at the left wrist.
    fn put_on(names: &[&str]) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let settings = json!({ "OSC_QUERY": false, "CHECK_SOFTWARE_UPDATES": false, "SEND_MESSAGE_TO_VRC": false, "VR_LAUNCHER": true });
        std::fs::write(dir.path().join("config.json"), settings.to_string()).expect("settings");
        let vr = FakeVr::running();
        vr.with(|s| s.pictures = Some(Default::default()));
        let mut head = math::IDENTITY;
        math::set_axis(&mut head, 3, [0., 1.6, 0.]);
        vr.set_pose(HMD, Some(head));
        vr.set_pose(RIGHT, None);
        for hand in [LEFT, RIGHT] {
            vr.set_controller(hand, Some(ControllerState::default()));
        }
        let face = pose::pose_facing([0., 1.55, -0.35], [0., 1.6, 0.], None);
        let wrist = math::mul(&face, &math::inverse(&math::to_homogeneous(&launcher_pose())).expect("a pose"));
        vr.set_pose(LEFT, Some(wrist));

        let mut options = Options::new(Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().into(),
            app_dir: dir.path().into(),
            data_dir: dir.path().into(),
            platform: Platform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        options.services.secret_store = Arc::new(|_| MemoryStore::new());
        options.services.ops.telemetry_forced_off = Arc::new(|| true);
        options.services.vr.runtime = Arc::new(vr.clone());
        options.services.vr.steamvr_poll = Duration::from_millis(20);
        options.services.vr.steamvr_install = None;
        options.services.gpu_memory = Arc::new(|| Ok(Vec::new()));
        options.services.machine_memory = Arc::new(Default::default);
        let controller = RealtimeController::start(options, Err(OverlayError::Unsupported("headless test")));
        assert!(controller.wait_ready(TIMEOUT), "the core starts");
        let core = controller.backend().core();
        for name in names {
            // The core may be saving its settings, and a save waits only half a second for that.
            wait("the workflow is saved", || match core.save_project(core.default_project().duplicate((*name).into())) {
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => false,
                saved => saved.map(|_| true).expect("save"),
            });
        }
        let pages = Some(VrUiThread::start(&controller, FontConfig::default()));
        let headset = Self { vr, controller, pages, _dir: dir };
        wait("the launcher shows on the wrist", || headset.shows(Pane::Launcher) && headset.picture(Pane::Launcher).is_some());
        headset
    }

    fn shows(&self, pane: Pane) -> bool {
        self.vr.handle(pane.overlay_key()).is_some_and(|handle| self.vr.with(|s| s.visible.contains(&handle)))
    }

    /// What a page shows, and its size in px.
    fn picture(&self, pane: Pane) -> Option<(Vec<u8>, (u32, u32))> {
        let handle = self.vr.handle(pane.overlay_key())?;
        self.vr.with(|s| Some((s.pictures.as_ref()?.get(&handle)?.clone(), *s.raw.get(&handle)?)))
    }

    /// Holds the right controller so that its laser meets the page at this share of its size.
    fn aim(&self, pane: Pane, (x, y): (f64, f64)) {
        let handle = self.vr.handle(pane.overlay_key()).expect("made");
        let world: Mat4 = self.vr.with(|s| s.world(handle)).expect("placed");
        let (_, (width, height)) = self.picture(pane).expect("shown");
        let (width_m, height_m) = (pane.width_m(), pane.width_m() * f64::from(height) / f64::from(width));
        let target = math::transform_point(&world, [(x - 0.5) * width_m, (0.5 - y) * height_m, 0.]);
        let normal = math::axis(&world, 2);
        let from = math::add(target, math::scale(normal, 0.4));
        let ray = pose::pose_facing(from, math::add(from, normal), None);
        self.vr.set_pose(RIGHT, Some(math::mul(&ray, &math::inverse(&pose::laser_tilt(pose::LASER_PITCH_UP_DEG)).expect("a tilt"))));
    }

    /// Lets the overlay's thread see the controllers as they are now.
    fn ticks(&self) {
        let before = self.vr.with(|s| s.controller_reads);
        wait("the overlay goes on", || self.vr.with(|s| s.controller_reads) > before + 6);
    }

    /// Pulls the trigger at a place until `done`: the launcher takes no press just after it came.
    fn press_until(&self, pane: Pane, place: (f64, f64), what: &str, done: impl Fn() -> bool) {
        self.aim(pane, place);
        self.ticks();
        let deadline = Instant::now() + TIMEOUT;
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            self.vr.set_controller(RIGHT, Some(ControllerState { pressed: TRIGGER_MASK, ..ControllerState::default() }));
            self.ticks();
            self.vr.set_controller(RIGHT, Some(ControllerState::default()));
            self.ticks();
            let settled = Instant::now() + Duration::from_millis(600);
            while !done() && Instant::now() < settled {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// A place of a page given in the px of it.
    fn on(&self, pane: Pane, (x, y): (f64, f64)) -> (f64, f64) {
        let (_, (width, height)) = self.picture(pane).expect("shown");
        let page = if pane == Pane::Panel { PANEL_WIDTH } else { LAUNCHER_WIDTH };
        (x / page, y / (page * f64::from(height) / f64::from(width)))
    }

    fn row(&self, index: usize) -> (f64, f64) {
        self.on(Pane::Panel, (200., FIRST_ROW + ROW_STEP * index as f64))
    }

    fn open_panel(&self) {
        self.press_until(Pane::Launcher, self.on(Pane::Launcher, WORKFLOWS), "the panel opens", || self.shows(Pane::Panel));
    }

    fn running(&self) -> Option<String> {
        self.controller.backend().core().running_workflow().map(|project| project.name)
    }
}

impl Drop for Headset {
    fn drop(&mut self) {
        if let Some(pages) = self.pages.take() {
            pages.stop();
        }
        self.controller.shutdown();
    }
}

/// How many pixels of a picture are light: its words, on the dark theme.
fn light(picture: &[u8]) -> usize {
    picture.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] == 255 && pixel[..3].iter().all(|channel| *channel > 160)).count()
}

// CT-24 (docs/spec/contracts.md): the launcher opens the panel, whose switches turn workflows on
// and off, and both follow the desktop.
#[test]
fn a_workflow_is_turned_on_and_off_from_inside_vr_and_the_desktop_is_followed() {
    let _language = astarot_i18n::testing::use_language("ja");
    let headset = Headset::put_on(&["字幕だけ", "配信用"]);
    let (picture, size) = headset.picture(Pane::Launcher).expect("shown");
    assert!(light(&picture) > 100, "the launcher has icons: {} of {size:?}", light(&picture));
    assert!(!headset.shows(Pane::Panel));

    headset.open_panel();
    let off = headset.picture(Pane::Panel).expect("shown").0;
    assert!(light(&off) > 1000, "the panel has words: {}", light(&off));

    // From inside VR to the core. The default stands first.
    headset.press_until(Pane::Panel, headset.row(2), "the workflow runs", || headset.running().is_some());
    assert_eq!(headset.running().as_deref(), Some("配信用"));

    // From the desktop to the panel: another flow, as its windows have.
    let shows_on = headset.picture(Pane::Panel).expect("shown").0;
    let mut desktop = IoFlow::new();
    desktop.switch(&headset.controller, ProjectAction::StopAll);
    let deadline = Instant::now() + TIMEOUT;
    while desktop.finish_switch(&headset.controller) {
        assert!(Instant::now() < deadline, "the desktop stops everything");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(headset.running(), None);
    wait("the panel follows", || headset.picture(Pane::Panel).is_some_and(|(now, _)| now != shows_on));

    headset.press_until(Pane::Panel, headset.on(Pane::Panel, CLOSE), "the panel closes", || !headset.shows(Pane::Panel));
    headset.open_panel();
    headset.press_until(Pane::Launcher, headset.on(Pane::Launcher, WORKFLOWS), "the launcher closes it too", || !headset.shows(Pane::Panel));
}

#[test]
fn turning_the_launcher_off_takes_both_pages_away() {
    use astarot_core::dispatch::{CoreCommand, CoreSwitch};
    let headset = Headset::put_on(&[]);
    headset.open_panel();
    headset.controller.send_command(CoreCommand::SetSwitch { switch: CoreSwitch::VrLauncher, enabled: false });
    wait("both are gone", || !headset.shows(Pane::Launcher) && !headset.shows(Pane::Panel));
    headset.controller.send_command(CoreCommand::SetSwitch { switch: CoreSwitch::VrLauncher, enabled: true });
    wait("the launcher is back", || headset.shows(Pane::Launcher) && headset.picture(Pane::Launcher).is_some());
    assert!(!headset.shows(Pane::Panel));
}

#[test]
fn the_captions_are_hidden_and_shown_from_the_wrist() {
    use astarot_core::dispatch::{CoreCommand, CoreSwitch};
    let headset = Headset::put_on(&[]);
    let alpha = |key: &str| {
        let handle = headset.vr.handle(key).expect("made");
        headset.vr.with(|s| s.alphas.get(&handle).copied()).unwrap_or(1.0)
    };
    headset.controller.send_command(CoreCommand::SetSwitch { switch: CoreSwitch::OverlaySmallLog, enabled: true });
    wait("the captions are on", || headset.controller.config().read(astarot_core::config::keys::OVERLAY_SMALL_LOG));
    let captions = headset.on(Pane::Launcher, CAPTIONS);
    headset.press_until(Pane::Launcher, captions, "they are out of sight", || alpha("ASTAROT0") == 0.0);
    headset.press_until(Pane::Launcher, captions, "they are back", || alpha("ASTAROT0") > 0.0);
    assert!(headset.controller.config().read(astarot_core::config::keys::OVERLAY_SMALL_LOG), "the setting is as it was");
    assert!(!headset.shows(Pane::Panel));
}
