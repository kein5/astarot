//! The controllers on the subtitle logs, headless: a stand-in SteamVR with controller poses and
//! buttons. The overlay thread runs in real time, so each step waits for its effect.

use astarot_vr_overlay::engine::{Event, Options, Overlay, Surface, WindowSettings};
use astarot_vr_overlay::math::{self, Mat4, Tracker};
use astarot_vr_overlay::pose;
use astarot_vr_overlay::runtime::fake::FakeVr;
use astarot_vr_overlay::runtime::{ControllerState, Device, GRIP_MASK, TRIGGER_MASK};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RIGHT: Device = 2;
const SMALL: &str = "ASTAROT0";
const LARGE: &str = "ASTAROT1";
const LARGE_WIDTH_M: f64 = 0.4;
/// 1 m straight ahead of the eyes (a position on the head is measured from 1 m ahead, 40 cm down).
const AHEAD: [f64; 6] = [0.0, 0.4, 0.0, 0.0, 0.0, 0.0];
/// The large log's picture in the tests (px).
const PICTURE: (u32, u32) = (90, 70);

struct Rig {
    vr: FakeVr,
    overlay: Overlay,
    events: Arc<Mutex<Vec<Event>>>,
}

fn window(tracker: &str, position: [f64; 6], ui_scaling: f64) -> WindowSettings {
    WindowSettings { position, tracker: tracker.into(), display_duration: 5.0, fadeout_duration: 0.0, opacity: 1.0, ui_scaling }
}

impl Rig {
    /// SteamVR with the headset at the origin looking down -Z, the large log 1 m in front of it
    /// with an opaque picture, the small log out of the way, and the right controller connected
    /// but not tracked, with nothing pressed.
    fn start() -> Self {
        let vr = FakeVr::running();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let overlay = Overlay::new(Options {
            vr: Arc::new(vr.clone()),
            settings: [window("HMD", [0.0, 10.0, 1.0, 0.0, 0.0, 0.0], 1.0), window("HMD", AHEAD, LARGE_WIDTH_M)],
            events: Arc::new(move |e| sink.lock().unwrap().push(e)),
            log: Arc::new(|_| {}),
            steamvr_poll: Duration::from_millis(20),
        });
        vr.set_pose(RIGHT, None);
        vr.set_controller(RIGHT, Some(ControllerState::default()));
        let rig = Self { vr, overlay, events };
        rig.overlay.start();
        rig.wait("the overlays are made", || rig.overlay.initialized());
        rig.show(Surface::Large, |_| true);
        rig
    }

    /// Gives a log a picture with ink in the columns `ink` says.
    fn show(&self, surface: Surface, ink: impl Fn(u32) -> bool) {
        let (width, height) = PICTURE;
        let rgba: Vec<u8> = (0..height).flat_map(|_| 0..width).flat_map(|x| [255, 255, 255, if ink(x) { 255 } else { 0 }]).collect();
        let token = self.overlay.publication_token(surface);
        assert_eq!(self.overlay.update_image(surface, &rgba, width, height, token, &|| true), Ok(true));
    }

    fn wait(&self, what: &str, ok: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn handle(&self, key: &str) -> u64 {
        self.vr.handle(key).expect("made")
    }

    fn world(&self, key: &str) -> Mat4 {
        let handle = self.handle(key);
        self.vr.with(|s| s.world(handle)).expect("placed")
    }

    fn width(&self, key: &str) -> f64 {
        let handle = self.handle(key);
        self.vr.with(|s| s.widths[&handle])
    }

    /// Holds the right controller 60 cm in front of the large log's point (x, y) (m from its
    /// centre), its laser (12 degrees up from the tip) on that point.
    fn aim(&self, x: f64, y: f64) {
        let mut offset = math::IDENTITY;
        offset[0][3] = x;
        offset[1][3] = y;
        offset[2][3] = 0.6;
        let ray = math::mul(&self.world(LARGE), &offset);
        let untilt = math::inverse(&pose::laser_tilt(pose::LASER_PITCH_UP_DEG)).unwrap();
        self.vr.set_pose(RIGHT, Some(math::mul(&ray, &untilt)));
    }

    /// Sets the right controller's buttons and waits until the overlay's loop has read them a
    /// few times, so the next step does not race the loop on a loaded machine.
    fn press(&self, buttons: u64) {
        self.vr.set_controller(RIGHT, Some(ControllerState { pressed: buttons, axis: (0.0, 0.0) }));
        let start = self.vr.with(|s| s.controller_reads);
        self.wait("the loop read the buttons", || self.vr.with(|s| s.controller_reads) >= start + 4);
    }

    /// Points at the large log's centre and grabs it.
    fn grab(&self) {
        self.aim(0.0, 0.0);
        self.wait("pointing", || self.pointing());
        self.press(GRIP_MASK);
        self.wait("held (tinted)", || self.tinted(LARGE));
    }

    /// Whether the pointer shows where the laser hits.
    fn pointing(&self) -> bool {
        self.visible("ASTAROT_pointer_dot")
    }

    fn visible(&self, key: &str) -> bool {
        let handle = self.handle(key);
        self.vr.with(|s| s.visible.contains(&handle))
    }

    fn alpha(&self, key: &str) -> f64 {
        let handle = self.handle(key);
        self.vr.with(|s| s.alphas[&handle])
    }

    /// Whether a log has the colour of a held window.
    fn tinted(&self, key: &str) -> bool {
        let handle = self.handle(key);
        self.vr.with(|s| s.colors[&handle] != [1.0, 1.0, 1.0])
    }

    /// The positions told so far, with the log each is of.
    fn positions(&self) -> Vec<(Surface, Value)> {
        self.events.lock().unwrap().iter().filter_map(|e| if let Event::Position(s, value) = e { Some((*s, value.clone())) } else { None }).collect()
    }

    fn stop(self) {
        self.overlay.shutdown();
        assert_eq!(self.vr.with(|s| s.sessions_open), 0);
    }
}

#[test]
fn a_log_takes_its_opacity() {
    let rig = Rig::start();
    let mut small = window("HMD", [0.0, 10.0, 1.0, 0.0, 0.0, 0.0], 1.0);
    small.opacity = 0.4;
    rig.overlay.set_window(Surface::Small, small);
    rig.wait("the small log takes its opacity", || (rig.alpha(SMALL) - 0.4).abs() < 1e-6);
    assert_eq!(rig.alpha(LARGE), 1.0);
    rig.stop();
}

#[test]
fn the_laser_points_at_a_log_only_where_it_has_ink() {
    let rig = Rig::start();
    rig.show(Surface::Large, |x| x < PICTURE.0 / 2);
    rig.aim(-0.1, 0.0);
    rig.wait("on the ink", || rig.pointing());
    rig.aim(0.15, 0.0);
    rig.wait("past the ink", || !rig.pointing());
    rig.press(GRIP_MASK);
    assert!(!rig.tinted(LARGE), "nothing to grab there");
    rig.stop();
}

#[test]
fn a_log_on_the_pointing_hand_does_not_block_the_log_behind_it() {
    let rig = Rig::start();
    let mut in_front_of_hand = math::IDENTITY;
    in_front_of_hand[2][3] = -0.15;
    let relative = math::mul(&pose::laser_tilt(pose::LASER_PITCH_UP_DEG), &in_front_of_hand);
    let position = math::matrix_to_position(&Tracker::RightHand.base(), &math::to_mat34(&relative)).unwrap();
    rig.overlay.set_window(Surface::Small, window("RightHand", position, 0.3));
    rig.show(Surface::Small, |_| true);
    rig.grab();
    assert!(!rig.tinted(SMALL));
    rig.press(0);
    rig.wait("let go", || !rig.positions().is_empty());
    assert_eq!(rig.positions()[0].0, Surface::Large);
    rig.stop();
}

#[test]
fn a_grabbed_log_follows_the_hand_and_its_place_is_saved() {
    let rig = Rig::start();
    rig.grab();
    // The hand moves up 20 cm.
    let mut moved = rig.vr.with(|s| s.poses[RIGHT as usize]).unwrap();
    moved[1][3] += 0.2;
    rig.vr.set_pose(RIGHT, Some(moved));
    rig.wait("the log follows", || math::translation(&rig.world(LARGE))[1] > 0.1);
    assert!(rig.positions().is_empty(), "saved only when let go");
    rig.press(0);
    rig.wait("let go", || !rig.positions().is_empty());
    let (surface, saved) = rig.positions().remove(0);
    assert_eq!((surface, &saved["tracker"]), (Surface::Large, &Value::from("HMD")));
    assert!(saved["y_pos"].as_f64().unwrap() > AHEAD[1] + 0.1, "moved up: {saved}");
    assert!(!rig.tinted(LARGE), "the tint is gone");
    rig.stop();
}

#[test]
fn the_trigger_with_the_grip_scales_within_its_limits() {
    let rig = Rig::start();
    rig.grab();
    // A few ticks held with the grip alone first (scaling starts from where it was last shown).
    rig.press(GRIP_MASK);
    rig.press(GRIP_MASK | TRIGGER_MASK);
    // Pushed 15 cm forward: twice as wide; the plus mark shows.
    let start = rig.vr.with(|s| s.poses[RIGHT as usize]).unwrap();
    let forward = math::neg(math::axis(&math::mul(&start, &pose::laser_tilt(pose::LASER_PITCH_UP_DEG)), 2));
    let mut pushed = start;
    let push = |pushed: &mut Mat4, metres: f64| {
        math::set_axis(pushed, 3, math::add(math::translation(&start), math::scale(forward, metres)));
        rig.vr.set_pose(RIGHT, Some(*pushed));
    };
    push(&mut pushed, 0.15);
    rig.wait("twice as wide", || (rig.width(LARGE) - 2.0 * LARGE_WIDTH_M).abs() < 1e-6);
    rig.wait("the plus mark", || rig.visible("ASTAROT_pointer_plus") && !rig.pointing());
    // Far beyond: no wider than 3 m.
    push(&mut pushed, 2.0);
    rig.wait("at the limit", || (rig.width(LARGE) - 3.0).abs() < 1e-6);
    // Letting go of the grip saves it.
    rig.press(TRIGGER_MASK);
    rig.wait("saved", || !rig.positions().is_empty());
    assert_eq!(rig.positions()[0].1["ui_scaling"], 3.0);
    rig.stop();
}

#[test]
fn a_lost_controller_lets_go_where_the_log_was_last_shown() {
    let rig = Rig::start();
    rig.grab();
    let mut moved = rig.vr.with(|s| s.poses[RIGHT as usize]).unwrap();
    moved[0][3] += 0.1;
    rig.vr.set_pose(RIGHT, Some(moved));
    rig.wait("the log follows", || math::translation(&rig.world(LARGE))[0] > 0.06);
    rig.vr.set_pose(RIGHT, None);
    rig.wait("let go", || !rig.positions().is_empty());
    assert!(rig.positions()[0].1["x_pos"].as_f64().unwrap() > 0.05);
    assert!(!rig.tinted(LARGE));
    rig.stop();
}

#[test]
fn hidden_captions_are_out_of_sight_and_of_reach_until_they_are_shown_again() {
    let rig = Rig::start();
    rig.aim(0.0, 0.0);
    rig.wait("pointing", || rig.pointing());
    rig.overlay.hide_captions(true);
    assert_eq!((rig.alpha(SMALL), rig.alpha(LARGE)), (0.0, 0.0), "at once");
    rig.wait("nothing to point at", || !rig.pointing());
    rig.press(GRIP_MASK);
    assert!(!rig.tinted(LARGE), "nothing to grab");
    rig.press(0);
    // A new caption and a new look stay out of sight too.
    rig.show(Surface::Large, |_| true);
    let mut look = window("HMD", AHEAD, LARGE_WIDTH_M);
    look.opacity = 0.6;
    rig.overlay.set_window(Surface::Large, look);
    rig.press(0);
    assert_eq!(rig.alpha(LARGE), 0.0);
    rig.overlay.hide_captions(false);
    assert!((rig.alpha(LARGE) - 0.6).abs() < 1e-6 && rig.alpha(SMALL) == 1.0, "with their own opacity");
    rig.wait("pointing", || rig.pointing());
    rig.stop();
}

#[test]
fn captions_hidden_before_there_is_a_headset_show_in_it() {
    let vr = FakeVr::running();
    let overlay = Overlay::new(Options {
        vr: Arc::new(vr.clone()),
        settings: [window("HMD", AHEAD, 1.0), window("HMD", AHEAD, LARGE_WIDTH_M)],
        events: Arc::new(|_| {}),
        log: Arc::new(|_| {}),
        steamvr_poll: Duration::from_millis(20),
    });
    let rig = Rig { vr, overlay, events: Arc::default() };
    rig.overlay.hide_captions(true);
    assert!(!rig.overlay.pane_events(Duration::ZERO).0.captions_hidden);
    rig.overlay.start();
    rig.wait("the overlays are made", || rig.overlay.initialized());
    rig.show(Surface::Large, |_| true);
    assert_eq!(rig.alpha(LARGE), 1.0);
    rig.stop();
}

#[test]
fn a_log_in_the_hand_is_not_hidden_from_under_it() {
    let rig = Rig::start();
    rig.grab();
    rig.overlay.hide_captions(true);
    assert_eq!(rig.alpha(LARGE), 1.0);
    rig.press(0);
    rig.wait("let go", || !rig.positions().is_empty());
    rig.overlay.hide_captions(true);
    assert_eq!(rig.alpha(LARGE), 0.0);
    rig.stop();
}
