//! The app's pages inside VR, headless: a stand-in SteamVR with a head, two controllers and
//! their buttons. The overlay thread runs in real time, so each step waits for its effect.

use astarot_vr_overlay::engine::{Options, Overlay, Surface, WindowSettings};
use astarot_vr_overlay::math::{self, Mat4, Vec3};
use astarot_vr_overlay::panes::{Pane, PaneEvent, PaneInput, PaneView, PanelView, Picture, launcher_pose};
use astarot_vr_overlay::pose;
use astarot_vr_overlay::runtime::fake::FakeVr;
use astarot_vr_overlay::runtime::{ControllerState, Device, GRIP_MASK, HMD, TRIGGER_MASK};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LEFT: Device = 1;
const RIGHT: Device = 2;
const LAUNCHER: &str = "ASTAROT_launcher";
const PANEL: &str = "ASTAROT_panel";
/// The pages' pictures in the tests (px).
const LAUNCHER_PX: (u32, u32) = (200, 50);
const PANEL_PX: (u32, u32) = (100, 80);

struct Rig {
    vr: FakeVr,
    overlay: Overlay,
    log: Arc<Mutex<Vec<String>>>,
    events: RefCell<Vec<PaneEvent>>,
    view: RefCell<PaneView>,
}

fn picture((width, height): (u32, u32)) -> Picture {
    Picture { rgba: vec![255; width as usize * height as usize * 4], width, height }
}

fn log(position: [f64; 6]) -> WindowSettings {
    WindowSettings { position, tracker: "HMD".into(), display_duration: 5.0, fadeout_duration: 0.0, opacity: 1.0, ui_scaling: 1.0 }
}

/// Where a controller is whose laser meets `target` from 40 cm along `normal`. The laser leaves
/// it 12 degrees up.
fn aimed_at(target: Vec3, normal: Vec3) -> Mat4 {
    let from = math::add(target, math::scale(normal, 0.4));
    let ray = pose::pose_facing(from, math::add(from, normal), None);
    math::mul(&ray, &math::inverse(&pose::laser_tilt(pose::LASER_PITCH_UP_DEG)).unwrap())
}

impl Rig {
    /// SteamVR with the head 1.6 m up looking down -Z, both logs out of the way, and the left
    /// wrist held so that the launcher is 35 cm before the eyes and faces them.
    fn start(on: bool) -> Self {
        Self::start_asking_every(on, Duration::from_millis(20))
    }

    fn start_asking_every(on: bool, steamvr_poll: Duration) -> Self {
        let vr = FakeVr::running();
        let far = log([0.0, 10.0, 1.0, 0.0, 0.0, 0.0]);
        let lines = Arc::new(Mutex::new(Vec::new()));
        let told = Arc::clone(&lines);
        let overlay = Overlay::new(Options {
            vr: Arc::new(vr.clone()),
            settings: [far.clone(), far],
            events: Arc::new(|_| {}),
            log: Arc::new(move |line| told.lock().unwrap().push(line.to_string())),
            steamvr_poll,
        });
        let mut head = math::IDENTITY;
        math::set_axis(&mut head, 3, [0.0, 1.6, 0.0]);
        vr.set_pose(HMD, Some(head));
        vr.set_pose(RIGHT, None);
        for hand in [LEFT, RIGHT] {
            vr.set_controller(hand, Some(ControllerState::default()));
        }
        overlay.set_panes(on);
        let rig = Self { vr, overlay, log: lines, events: RefCell::default(), view: RefCell::default() };
        rig.look_at_the_wrist(true);
        rig.overlay.start();
        rig.wait("connected", || rig.overlay.initialized());
        if on {
            rig.overlay.show_pane(Pane::Launcher, picture(LAUNCHER_PX));
            rig.wait("the launcher shows", || rig.visible(LAUNCHER) && rig.alpha(LAUNCHER) == 1.0);
        }
        rig
    }

    fn look_at_the_wrist(&self, look: bool) {
        let at = pose::pose_facing([0.0, 1.55, -0.35], [0.0, 1.6, if look { 0.0 } else { -9.0 }], None);
        let wrist = math::mul(&at, &math::inverse(&math::to_homogeneous(&launcher_pose())).unwrap());
        self.vr.set_pose(LEFT, Some(wrist));
    }

    /// Waits for `ok`, and takes what happened on the pages meanwhile.
    fn wait(&self, what: &str, ok: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}: {:?}", self.events.borrow());
            let (view, events) = self.overlay.pane_events(Duration::from_millis(5));
            *self.view.borrow_mut() = view;
            self.events.borrow_mut().extend(events);
        }
    }

    fn visible(&self, key: &str) -> bool {
        self.vr.handle(key).is_some_and(|handle| self.vr.with(|s| s.visible.contains(&handle)))
    }

    fn alpha(&self, key: &str) -> f64 {
        self.vr.handle(key).and_then(|handle| self.vr.with(|s| s.alphas.get(&handle).copied())).unwrap_or(1.0)
    }

    fn world(&self, key: &str) -> Mat4 {
        let handle = self.vr.handle(key).expect("made");
        self.vr.with(|s| s.world(handle)).expect("placed")
    }

    /// Holds the right controller so that its laser meets the page at this share of its size.
    fn aim(&self, key: &str, place: (f64, f64)) {
        self.aim_with(RIGHT, key, place);
    }

    fn aim_with(&self, hand: Device, key: &str, (x, y): (f64, f64)) {
        let (width_m, (w, h)) = if key == PANEL { (Pane::Panel.width_m(), PANEL_PX) } else { (Pane::Launcher.width_m(), LAUNCHER_PX) };
        let world = self.world(key);
        let height_m = width_m * f64::from(h) / f64::from(w);
        let target = math::transform_point(&world, [(x - 0.5) * width_m, (0.5 - y) * height_m, 0.0]);
        self.vr.set_pose(hand, Some(aimed_at(target, math::axis(&world, 2))));
    }

    fn hold(&self, pressed: u64, axis: (f64, f64)) {
        self.vr.set_controller(RIGHT, Some(ControllerState { pressed, axis }));
    }

    fn any(&self, what: impl Fn(&PaneEvent) -> bool) -> bool {
        self.events.borrow().iter().any(what)
    }

    /// Whether the laser was at this place of a page, or did something else there.
    fn at(&self, pane: Pane, place: (f64, f64), what: fn(&PaneInput) -> bool) -> bool {
        self.any(|event| {
            let (PaneInput::Move { x, y } | PaneInput::Down { x, y } | PaneInput::Up { x, y } | PaneInput::Scroll { x, y, .. }) = event.input else { return false };
            event.pane == pane && near((x, y), place) && what(&event.input)
        })
    }

    /// What SteamVR shows on a page (px).
    fn shown(&self, key: &str) -> Option<(u32, u32)> {
        let handle = self.vr.handle(key)?;
        self.vr.with(|s| s.raw.get(&handle).copied())
    }

    /// Lets the loop see the buttons as they are now.
    fn ticks(&self) {
        let before = self.vr.with(|s| s.controller_reads);
        self.wait("the loop goes on", || self.vr.with(|s| s.controller_reads) > before + 6);
    }

    fn press(&self) {
        self.hold(TRIGGER_MASK, (0.0, 0.0));
    }

    fn open(&self) {
        self.overlay.open_panel();
        self.overlay.show_pane(Pane::Panel, picture(PANEL_PX));
        self.wait("the panel shows", || self.visible(PANEL));
    }
}

fn is_down(input: &PaneInput) -> bool {
    matches!(input, PaneInput::Down { .. })
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

#[test]
fn the_pages_have_overlays_only_while_they_are_on() {
    let rig = Rig::start(false);
    rig.ticks();
    assert_eq!(rig.vr.handle(LAUNCHER), None);
    assert!(!rig.overlay.pane_events(Duration::ZERO).0.connected);
    // Turned on while SteamVR runs, and off again.
    rig.overlay.set_panes(true);
    let made = rig.vr.handle(LAUNCHER).expect("made at once");
    rig.wait("told", || rig.view.borrow().connected);
    rig.overlay.show_pane(Pane::Launcher, picture(LAUNCHER_PX));
    rig.wait("the launcher shows", || rig.visible(LAUNCHER));
    rig.overlay.set_panes(false);
    assert!(rig.vr.with(|s| s.destroyed.contains(&made)));
    rig.wait("told", || !rig.view.borrow().connected);
    // The logs went on all along.
    assert!(rig.visible("ASTAROT0") && rig.overlay.initialized());
    rig.overlay.shutdown();
}

#[test]
fn the_app_is_told_that_the_pages_were_gone_also_when_they_are_back_by_then() {
    let rig = Rig::start(true);
    rig.ticks();
    // Off and on between two looks of the app: the launcher has lost its picture, and what the app
    // knows of a press has no end.
    rig.overlay.set_panes(false);
    rig.overlay.set_panes(true);
    let long = Duration::from_secs(60);
    let start = Instant::now();
    assert!(!rig.overlay.pane_events(long).0.connected, "so that it draws anew and gives the press up");
    assert!(rig.overlay.pane_events(long).0.connected);
    rig.overlay.show_pane(Pane::Launcher, picture(LAUNCHER_PX));
    rig.wait("the launcher shows", || rig.visible(LAUNCHER));
    assert!(start.elapsed() < long, "neither waited for the time to run out");
    // Pages the app never saw have nothing to give up.
    rig.overlay.set_panes(false);
    assert!(!rig.overlay.pane_events(long).0.connected);
    rig.overlay.set_panes(true);
    rig.overlay.set_panes(false);
    rig.overlay.set_panes(true);
    assert!(rig.overlay.pane_events(long).0.connected);
    rig.overlay.shutdown();
}

#[test]
fn a_page_has_its_width_and_lies_over_the_captions_and_under_the_pointer() {
    let rig = Rig::start(true);
    let order = |key: &str| -> u32 {
        let start = format!("sort {} ", rig.vr.handle(key).unwrap());
        // SteamVR gives an overlay 0 until it is told.
        rig.vr.with(|s| s.calls.iter().rev().find_map(|call| call.strip_prefix(&start)?.parse().ok())).unwrap_or(0)
    };
    assert!(order("ASTAROT0").max(order("ASTAROT1")) < order(PANEL));
    assert!(order(PANEL) < order(LAUNCHER) && order(LAUNCHER) < order("ASTAROT_pointer_dot"));
    // In metres: a strip on the wrist, and a page before the eyes that is read at a glance.
    let width = |key: &str| {
        let handle = rig.vr.handle(key).unwrap();
        rig.vr.with(|s| s.widths[&handle])
    };
    assert!((width(LAUNCHER) - 0.18).abs() < 1e-6 && (width(PANEL) - 0.5).abs() < 1e-6);
    rig.overlay.shutdown();
}

#[test]
fn the_launcher_comes_with_a_look_at_the_wrist_and_goes_with_it() {
    let rig = Rig::start(true);
    let handle = rig.vr.handle(LAUNCHER).unwrap();
    assert_eq!(rig.vr.with(|s| s.placed[&handle].0), Some(LEFT), "it hangs on the wrist");
    rig.look_at_the_wrist(false);
    rig.wait("it goes", || !rig.visible(LAUNCHER) && !rig.view.borrow().launcher);
    rig.look_at_the_wrist(true);
    rig.wait("it comes back", || rig.visible(LAUNCHER) && rig.view.borrow().launcher);
    rig.overlay.shutdown();
}

// CT-24 (docs/spec/contracts.md): the trigger presses the page inside VR where the laser meets it.
#[test]
fn a_trigger_presses_where_the_laser_is() {
    let rig = Rig::start(true);
    rig.ticks();
    rig.aim(LAUNCHER, (0.25, 0.3));
    rig.wait("pointed at", || rig.at(Pane::Launcher, (0.25, 0.3), |input| matches!(input, PaneInput::Move { .. })));
    assert!(!rig.any(|e| is_down(&e.input)));
    assert!(rig.visible("ASTAROT_pointer_dot"), "the laser's mark shows there");
    // Fresh on screen the launcher takes no press, so the finger tries again until it does.
    let pressed = || rig.at(Pane::Launcher, (0.25, 0.3), is_down);
    for _ in 0..100 {
        rig.press();
        rig.ticks();
        if pressed() {
            break;
        }
        rig.hold(0, (0.0, 0.0));
        rig.ticks();
    }
    assert!(pressed(), "{:?}", rig.events.borrow());
    rig.hold(0, (0.0, 0.0));
    rig.wait("let go", || rig.any(|e| matches!(e.input, PaneInput::Up { .. })));
    rig.vr.set_pose(RIGHT, None);
    rig.wait("left", || rig.any(|e| e.input == PaneInput::Leave));
    let presses = rig.events.borrow().iter().filter(|e| is_down(&e.input)).count();
    assert_eq!(presses, 1);
    rig.overlay.shutdown();
}

#[test]
fn the_hand_that_wears_the_launcher_cannot_press_it() {
    let rig = Rig::start(true);
    rig.vr.set_controller(LEFT, Some(ControllerState { pressed: TRIGGER_MASK, axis: (0.0, 0.0) }));
    // A laser that leaves its controller 10 cm before the launcher and meets its middle.
    let handle = rig.vr.handle(LAUNCHER).unwrap();
    let mut before = math::IDENTITY;
    math::set_axis(&mut before, 3, [0.0, 0.0, 0.1]);
    let level = math::inverse(&pose::laser_tilt(pose::LASER_PITCH_UP_DEG)).unwrap();
    let tip = math::mul(&math::mul(&math::to_homogeneous(&launcher_pose()), &before), &level);
    rig.vr.with(|s| s.tips.insert(LEFT, tip));
    rig.ticks();
    assert_eq!(*rig.events.borrow(), []);
    assert!(rig.vr.with(|s| s.visible.contains(&handle)));
    // The other controller with the same laser does press there.
    let hand = rig.vr.with(|s| s.poses[LEFT as usize]);
    rig.vr.with(|s| s.tips.insert(RIGHT, tip));
    rig.vr.set_pose(RIGHT, hand);
    rig.wait("pointed at", || rig.at(Pane::Launcher, (0.5, 0.5), |_| true));
    rig.overlay.shutdown();
}

#[test]
fn a_trigger_held_before_and_a_laser_that_slips_off_are_no_click() {
    let rig = Rig::start(true);
    rig.open();
    rig.press();
    rig.ticks();
    rig.aim(PANEL, (0.5, 0.5));
    rig.wait("pointed at", || rig.any(|e| e.pane == Pane::Panel));
    rig.ticks();
    assert!(!rig.any(|e| is_down(&e.input)), "it was pressed on something else");
    rig.hold(0, (0.0, 0.0));
    rig.ticks();
    rig.press();
    rig.wait("pressed", || rig.any(|e| is_down(&e.input)));
    rig.vr.set_pose(RIGHT, Some(aimed_at([5.0, 5.0, -0.7], [0.0, 0.0, 1.0])));
    rig.wait("given up", || rig.any(|e| e.input == PaneInput::Leave));
    rig.aim(PANEL, (0.5, 0.5));
    rig.hold(0, (0.0, 0.0));
    rig.ticks();
    assert!(!rig.any(|e| matches!(e.input, PaneInput::Up { .. })), "let go of outside");
    rig.overlay.shutdown();
}

#[test]
fn a_press_is_given_up_when_the_buttons_can_no_longer_be_read() {
    let rig = Rig::start(true);
    rig.open();
    rig.aim(PANEL, (0.5, 0.5));
    rig.ticks();
    rig.press();
    rig.wait("pressed", || rig.any(|e| is_down(&e.input)));
    rig.vr.set_controller(RIGHT, None);
    rig.wait("given up", || rig.any(|e| e.input == PaneInput::Leave));
    // Answering again with the trigger still held, and then let go: neither is a press.
    rig.events.borrow_mut().clear();
    rig.press();
    rig.wait("pointed at", || rig.any(|e| e.pane == Pane::Panel));
    rig.hold(0, (0.0, 0.0));
    rig.ticks();
    assert!(rig.events.borrow().iter().all(|e| matches!(e.input, PaneInput::Move { .. })), "{:?}", rig.events.borrow());
    rig.press();
    rig.wait("a new press counts", || rig.any(|e| is_down(&e.input)));
    rig.hold(0, (0.0, 0.0));
    rig.wait("let go", || rig.any(|e| matches!(e.input, PaneInput::Up { .. })));
    rig.overlay.shutdown();
}

#[test]
fn the_panel_opens_before_the_eyes_stays_there_and_is_told_out_of_sight() {
    let rig = Rig::start(true);
    assert!(!rig.visible(PANEL));
    rig.overlay.open_panel();
    rig.wait("told", || rig.view.borrow().panel == PanelView::Open { in_sight: true });
    rig.ticks();
    assert!(!rig.visible(PANEL), "nothing is drawn yet");
    rig.overlay.show_pane(Pane::Panel, picture(PANEL_PX));
    rig.wait("the panel shows", || rig.visible(PANEL));
    rig.ticks();
    assert_eq!(rig.view.borrow().panel, PanelView::Open { in_sight: true });
    let first = rig.world(PANEL);
    let at = math::translation(&first);
    assert!(at[0].abs() < 1e-6 && (at[2] + pose::OPEN_DISTANCE_M).abs() < 1e-6 && at[1] < 1.6, "{at:?}");
    // Turned round, the user has it behind the back, and it did not follow.
    let mut head = math::IDENTITY;
    math::set_axis(&mut head, 0, [-1.0, 0.0, 0.0]);
    math::set_axis(&mut head, 2, [0.0, 0.0, -1.0]);
    math::set_axis(&mut head, 3, [0.0, 1.6, 0.0]);
    rig.vr.set_pose(HMD, Some(head));
    rig.wait("told", || rig.view.borrow().panel == PanelView::Open { in_sight: false });
    assert_eq!(rig.world(PANEL), first);
    // Opened again, it comes before the eyes.
    rig.overlay.open_panel();
    rig.wait("it moved", || rig.world(PANEL) != first);
    assert!(math::translation(&rig.world(PANEL))[2] > 0.5);
    rig.overlay.close_panel();
    assert!(!rig.visible(PANEL), "it is gone at once");
    rig.wait("told", || rig.view.borrow().panel == PanelView::Closed);
    rig.overlay.shutdown();
}

#[test]
fn the_stick_scrolls_the_page_it_points_at() {
    let rig = Rig::start(true);
    rig.open();
    rig.aim(PANEL, (0.5, 0.5));
    let scrolled = || -> f64 {
        rig.events.borrow().iter().filter_map(|e| if let PaneInput::Scroll { by, .. } = e.input { Some(by) } else { None }).sum()
    };
    rig.hold(0, (0.9, 0.5));
    rig.ticks();
    assert_eq!(scrolled(), 0.0, "a turn in the game");
    let start = Instant::now();
    rig.hold(0, (0.0, -1.0));
    rig.wait("down", || scrolled() > 0.4);
    // 1.2 heights in a second at full tilt, however often the loop runs.
    let most = 1.2 * (start.elapsed().as_secs_f64() + 0.1);
    assert!(scrolled() < most, "{} in {:?}", scrolled(), start.elapsed());
    rig.overlay.shutdown();
}

#[test]
fn the_hand_that_holds_its_trigger_keeps_the_page_from_the_other() {
    let rig = Rig::start(true);
    rig.open();
    let left = |pressed| rig.vr.set_controller(LEFT, Some(ControllerState { pressed, axis: (0.0, 0.0) }));
    rig.aim(PANEL, (0.3, 0.4));
    rig.aim_with(LEFT, PANEL, (0.7, 0.6));
    rig.ticks();
    rig.press();
    rig.wait("the right hand presses", || rig.at(Pane::Panel, (0.3, 0.4), is_down));
    rig.events.borrow_mut().clear();
    left(TRIGGER_MASK);
    rig.ticks();
    left(0);
    rig.ticks();
    assert!(rig.events.borrow().iter().all(|e| matches!(e.input, PaneInput::Move { x, .. } if x < 0.5)), "{:?}", rig.events.borrow());
    rig.hold(0, (0.0, 0.0));
    rig.wait("let go", || rig.at(Pane::Panel, (0.3, 0.4), |input| matches!(input, PaneInput::Up { .. })));
    // Now it is free: the hand that presses next has it.
    left(TRIGGER_MASK);
    rig.wait("the left hand presses", || rig.at(Pane::Panel, (0.7, 0.6), is_down));
    rig.overlay.shutdown();
}

#[test]
fn the_launcher_stays_while_the_laser_is_on_it_and_the_panel_takes_a_press_without_it() {
    let rig = Rig::start(true);
    rig.open();
    rig.aim(LAUNCHER, (0.5, 0.5));
    rig.wait("pointed at", || rig.any(|e| e.pane == Pane::Launcher));
    // The head turns up and away; the wrist and the laser stay.
    let mut head = pose::laser_tilt(60.0);
    math::set_axis(&mut head, 3, [0.0, 1.6, 0.0]);
    rig.vr.set_pose(HMD, Some(head));
    let until = Instant::now() + Duration::from_millis(600);
    while Instant::now() < until {
        rig.ticks();
    }
    assert!(rig.visible(LAUNCHER) && rig.view.borrow().launcher);
    // From one page onto the other: the first is left, and then the launcher goes.
    rig.events.borrow_mut().clear();
    rig.aim(PANEL, (0.5, 0.5));
    rig.wait("left", || rig.events.borrow().contains(&PaneEvent { pane: Pane::Launcher, input: PaneInput::Leave }));
    rig.wait("it goes", || !rig.visible(LAUNCHER));
    rig.press();
    rig.wait("pressed", || rig.at(Pane::Panel, (0.5, 0.5), is_down));
    rig.overlay.shutdown();
}

#[test]
fn a_panel_that_closes_or_moves_under_the_laser_gives_the_press_up() {
    let rig = Rig::start(true);
    let leave = PaneEvent { pane: Pane::Panel, input: PaneInput::Leave };
    for close in [false, true] {
        rig.open();
        rig.aim(PANEL, (0.5, 0.5));
        rig.ticks();
        rig.press();
        rig.wait("pressed", || rig.any(|e| is_down(&e.input)));
        rig.events.borrow_mut().clear();
        if close {
            rig.overlay.close_panel();
        } else {
            rig.overlay.open_panel();
        }
        rig.wait("given up", || rig.events.borrow().contains(&leave));
        rig.hold(0, (0.0, 0.0));
        rig.ticks();
        assert!(!rig.any(|e| matches!(e.input, PaneInput::Up { .. })));
    }
    // A laser on the launcher is not the panel's.
    rig.open();
    rig.aim(LAUNCHER, (0.5, 0.5));
    rig.wait("pointed at", || rig.any(|e| e.pane == Pane::Launcher));
    rig.events.borrow_mut().clear();
    rig.overlay.open_panel();
    rig.overlay.close_panel();
    rig.ticks();
    assert!(!rig.any(|e| e.input == PaneInput::Leave));
    rig.overlay.shutdown();
}

#[test]
fn what_changes_is_told_at_once_and_what_does_not_is_waited_for() {
    let rig = Rig::start(true);
    rig.ticks();
    let long = Duration::from_secs(60);
    let start = Instant::now();
    assert_eq!(rig.overlay.pane_events(Duration::from_millis(80)).1, []);
    assert!(start.elapsed() >= Duration::from_millis(80));
    rig.look_at_the_wrist(false);
    assert!(!rig.overlay.pane_events(long).0.launcher);
    rig.overlay.open_panel();
    assert_eq!(rig.overlay.pane_events(long).0.panel, PanelView::Open { in_sight: true });
    rig.overlay.close_panel();
    assert_eq!(rig.overlay.pane_events(long).0.panel, PanelView::Closed);
    rig.overlay.set_panes(false);
    assert!(!rig.overlay.pane_events(long).0.connected);
    assert!(start.elapsed() < long, "none of them waited for the time to run out");
    rig.overlay.shutdown();
}

#[test]
fn a_picture_shows_at_once_and_a_broken_one_not_at_all() {
    let rig = Rig::start(true);
    assert_eq!(rig.shown(LAUNCHER), Some(LAUNCHER_PX));
    rig.overlay.show_pane(Pane::Launcher, picture((64, 16)));
    assert_eq!(rig.shown(LAUNCHER), Some((64, 16)));
    for (width, height, bytes) in [(0, 0, 0), (0, 16, 0), (64, 16, 64 * 16 * 4 - 1)] {
        rig.overlay.show_pane(Pane::Launcher, Picture { rgba: vec![255; bytes], width, height });
    }
    assert_eq!(rig.shown(LAUNCHER), Some((64, 16)));
    // While they are off a picture is not kept either.
    rig.overlay.set_panes(false);
    rig.overlay.show_pane(Pane::Launcher, picture(LAUNCHER_PX));
    rig.overlay.set_panes(true);
    rig.ticks();
    assert!(!rig.visible(LAUNCHER) && rig.shown(LAUNCHER).is_none());
    rig.overlay.shutdown();
}

#[test]
fn a_page_steamvr_refuses_is_logged_once_and_its_overlay_is_gone_once() {
    let rig = Rig::start(true);
    let first = rig.vr.handle(LAUNCHER).unwrap();
    rig.vr.with(|s| s.fail_raw = true);
    for _ in 0..3 {
        rig.overlay.show_pane(Pane::Launcher, picture((64, 16)));
    }
    assert_eq!(rig.log.lock().unwrap().iter().filter(|line| line.contains("a page inside VR failed")).count(), 1);
    rig.vr.with(|s| s.fail_raw = false);
    // The app has nothing new to show, so the picture it gave is the one that is tried again.
    rig.wait("the last picture shows", || rig.visible(LAUNCHER) && rig.shown(LAUNCHER) == Some((64, 16)));
    rig.overlay.shutdown();
    let gone = rig.vr.with(|s| s.destroyed.clone());
    assert_eq!(gone.iter().filter(|handle| **handle == first).count(), 1);
    let logs = ["ASTAROT0", "ASTAROT1"].map(|key| rig.vr.handle(key).unwrap());
    assert!(logs.iter().all(|log| gone.contains(log)), "the captions' own go with SteamVR");
}

#[test]
fn a_panel_on_a_new_overlay_hangs_where_it_was() {
    let rig = Rig::start(true);
    rig.open();
    let (first, place) = (rig.vr.handle(PANEL).unwrap(), rig.world(PANEL));
    // The user went on: it does not follow the head.
    let mut head = math::IDENTITY;
    math::set_axis(&mut head, 3, [0.3, 1.6, 0.2]);
    rig.vr.set_pose(HMD, Some(head));
    rig.ticks();
    rig.vr.with(|s| s.fail_raw_once = true);
    rig.overlay.show_pane(Pane::Panel, picture((64, 16)));
    rig.wait("it is on a new one", || rig.vr.handle(PANEL).is_some_and(|handle| handle != first) && rig.visible(PANEL));
    assert_eq!((rig.world(PANEL), rig.shown(PANEL)), (place, Some((64, 16))));
    rig.overlay.shutdown();
}

#[test]
fn pages_steamvr_has_no_overlay_for_are_asked_for_again() {
    let rig = Rig::start(false);
    let refuse = |refuse| rig.vr.with(|s| s.refuse_overlays = refuse);
    let refused = || rig.log.lock().unwrap().iter().filter(|line| line.contains("a page inside VR failed")).count();
    // From the start.
    refuse(true);
    rig.overlay.set_panes(true);
    rig.overlay.show_pane(Pane::Launcher, picture(LAUNCHER_PX));
    let until = Instant::now() + Duration::from_millis(200);
    while Instant::now() < until {
        rig.ticks();
    }
    assert!(!rig.view.borrow().connected && rig.vr.handle(LAUNCHER).is_none());
    assert_eq!(refused(), 1, "it is said once");
    assert!(rig.overlay.initialized() && rig.visible("ASTAROT0"), "the logs go on");
    refuse(false);
    rig.wait("the launcher shows", || rig.view.borrow().connected && rig.visible(LAUNCHER));

    // And when one is lost later: neither is of use alone.
    rig.open();
    let lost = [LAUNCHER, PANEL].map(|key| rig.vr.handle(key).unwrap());
    refuse(true);
    rig.vr.with(|s| s.fail_raw = true);
    rig.overlay.show_pane(Pane::Panel, picture((64, 16)));
    assert!(rig.vr.with(|s| lost.iter().all(|handle| s.destroyed.contains(handle))), "both at once");
    rig.wait("told", || !rig.view.borrow().connected && rig.view.borrow().panel == PanelView::Closed);
    refuse(false);
    rig.vr.with(|s| s.fail_raw = false);
    rig.wait("the launcher is back", || rig.view.borrow().connected && rig.visible(LAUNCHER) && rig.vr.handle(LAUNCHER) != Some(lost[0]));
    assert_eq!(rig.shown(LAUNCHER), Some(LAUNCHER_PX), "with the picture it had");
    rig.open();
    rig.overlay.shutdown();
}

#[test]
fn a_refused_page_waits_before_it_is_asked_for_again() {
    let every = Duration::from_millis(500);
    let rig = Rig::start_asking_every(false, every);
    rig.vr.with(|s| s.refuse_overlays = true);
    let asked = Instant::now();
    rig.overlay.set_panes(true);
    rig.overlay.show_pane(Pane::Launcher, picture(LAUNCHER_PX));
    rig.wait("refused", || rig.log.lock().unwrap().iter().any(|line| line.contains("a page inside VR failed")));
    rig.vr.with(|s| s.refuse_overlays = false);
    rig.wait("the launcher shows", || rig.visible(LAUNCHER));
    assert!(asked.elapsed() >= every, "{:?}: SteamVR is not asked in every tick", asked.elapsed());
    rig.overlay.shutdown();
}

#[test]
fn a_page_covers_the_log_behind_it_and_a_held_log_keeps_the_trigger() {
    let rig = Rig::start(true);
    rig.open();
    // A log right behind the panel, as large.
    let behind = WindowSettings { ui_scaling: 1.0, ..log([0.0, 0.25, 0.4, 0.0, 0.0, 0.0]) };
    rig.overlay.set_window(Surface::Large, behind);
    let token = rig.overlay.publication_token(Surface::Large);
    assert_eq!(rig.overlay.update_image(Surface::Large, &[255; 40_000], 100, 100, token, &|| true), Ok(true));
    let placed = rig.world("ASTAROT1");
    rig.aim(PANEL, (0.5, 0.5));
    rig.wait("the page has the laser", || rig.any(|e| e.pane == Pane::Panel));
    rig.hold(GRIP_MASK, (0.0, 0.0));
    rig.ticks();
    assert_eq!(rig.world("ASTAROT1"), placed, "the grip does not reach through the page");
    rig.overlay.close_panel();
    rig.hold(0, (0.0, 0.0));
    rig.ticks();
    rig.hold(GRIP_MASK, (0.0, 0.0));
    let log = rig.vr.handle("ASTAROT1").unwrap();
    rig.wait("the log is held", || rig.vr.with(|s| s.colors[&log]) != [1.0, 1.0, 1.0]);
    rig.events.borrow_mut().clear();
    // Scaling uses the trigger; let go of the grip, it is still held on the page that opens.
    rig.hold(GRIP_MASK | TRIGGER_MASK, (0.0, 0.0));
    rig.ticks();
    rig.open();
    rig.press();
    rig.wait("the page has the laser", || rig.any(|e| e.pane == Pane::Panel));
    rig.ticks();
    assert!(!rig.any(|e| is_down(&e.input)));
    rig.overlay.shutdown();
}

#[test]
fn steamvr_coming_back_shows_the_launcher_again_with_the_panel_closed() {
    let rig = Rig::start(true);
    rig.open();
    let first = rig.vr.handle(LAUNCHER);
    rig.vr.with(|s| s.quit = true);
    rig.wait("a new launcher with its picture", || rig.vr.handle(LAUNCHER) != first && rig.visible(LAUNCHER));
    rig.wait("told", || rig.view.borrow().panel == PanelView::Closed);
    assert!(!rig.visible(PANEL));
    assert_eq!(rig.shown(PANEL), None, "it waits for a new picture, not one from before");
    rig.overlay.shutdown();
}

#[test]
fn the_app_is_told_when_the_captions_are_hidden_and_when_they_are_back() {
    let rig = Rig::start(true);
    rig.overlay.pane_events(Duration::ZERO);
    let started = Instant::now();
    rig.overlay.hide_captions(true);
    let (view, _) = rig.overlay.pane_events(Duration::from_secs(30));
    assert!(view.captions_hidden && started.elapsed() < Duration::from_secs(10), "at once, not with the next event");
    rig.overlay.hide_captions(false);
    rig.wait("told", || !rig.view.borrow().captions_hidden);
    // Hidden for this connection alone.
    rig.overlay.hide_captions(true);
    rig.wait("told", || rig.view.borrow().captions_hidden);
    let first = rig.vr.handle(LAUNCHER);
    rig.vr.with(|s| s.quit = true);
    rig.wait("connected anew", || rig.vr.handle(LAUNCHER) != first && rig.overlay.initialized());
    rig.wait("told", || !rig.view.borrow().captions_hidden);
    rig.wait("the captions show", || rig.alpha("ASTAROT0") == 1.0 && rig.alpha("ASTAROT1") == 1.0);
    rig.overlay.shutdown();
}

/// The large caption is two centimetres in front of the workflow list on the left wrist.
fn overlap_launcher(rig: &Rig) -> WindowSettings {
    let front = math::transform_matrix(&launcher_pose(), [0.0, 0.0, 0.02], [0.0; 3]);
    let position = math::matrix_to_position(&math::Tracker::LeftHand.base(), &front).unwrap();
    let settings = WindowSettings { tracker: "LeftHand".into(), ..log(position) };
    rig.overlay.set_window(Surface::Large, settings.clone());
    let token = rig.overlay.publication_token(Surface::Large);
    assert_eq!(rig.overlay.update_image(Surface::Large, &[255; 40_000], 100, 100, token, &|| true), Ok(true));
    rig.aim(LAUNCHER, (0.085, 0.49));
    rig.ticks();
    settings
}

#[test]
fn the_trigger_reaches_the_launcher_under_a_visible_caption_but_the_grip_moves_the_caption() {
    let rig = Rig::start(true);
    overlap_launcher(&rig);
    rig.press();
    rig.ticks();
    assert!(rig.at(Pane::Launcher, (0.085, 0.49), is_down));
    rig.hold(0, (0.0, 0.0));
    rig.ticks();
    rig.hold(GRIP_MASK, (0.0, 0.0));
    let handle = rig.vr.handle("ASTAROT1").unwrap();
    rig.wait("the grip takes the visible caption", || rig.vr.with(|s| s.colors[&handle]) != [1.0; 3]);
    rig.overlay.shutdown();
}

#[test]
fn a_faded_caption_neither_blocks_the_launcher_nor_wakes_on_grip() {
    let rig = Rig::start(true);
    let settings = overlap_launcher(&rig);
    rig.overlay.set_window(Surface::Large, WindowSettings { display_duration: 0.0, fadeout_duration: 0.1, ..settings });
    rig.wait("the caption fades without being hidden", || rig.alpha("ASTAROT1") == 0.0);
    rig.press();
    rig.ticks();
    assert!(rig.at(Pane::Launcher, (0.085, 0.49), is_down));
    rig.hold(GRIP_MASK, (0.0, 0.0));
    rig.ticks();
    assert_eq!(rig.alpha("ASTAROT1"), 0.0);
    rig.overlay.shutdown();
}
