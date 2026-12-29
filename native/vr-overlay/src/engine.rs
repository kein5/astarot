//! The overlay thread ([`overlay.py`]'s `Overlay`).
//!
//! [`Overlay::start`] starts a thread that waits for SteamVR (checking every 10 seconds),
//! connects, makes the overlays and runs a loop 16 times a second: subtitles fade out after
//! their display time, and windows that follow a hand wait until the hand is tracked. When
//! SteamVR quits, the thread waits for it again. [`Overlay::shutdown`] stops the thread and closes
//! the connection.
//!
//! The controllers ([`input`]) point with a laser and grab, move and scale the subtitles. They
//! press what is on the app's pages inside VR ([`panes`]), which have overlays only while they are on.
//!
//! [`overlay.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py

mod input;
mod panes;

use crate::layout;
use crate::math::{self, Mat34, Mat4, Tracker};
use crate::runtime::{Device, HMD, Hand, Handle, INVALID_DEVICE, Session, Vr, VrError};
use crate::timing;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const REINIT_WAIT: Duration = Duration::from_secs(5);
const SHUTDOWN_JOIN: Duration = Duration::from_secs(5);

/// The overlays, in the order Python made them (`ASTAROT0` and `ASTAROT1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Small,
    Large,
}

impl Surface {
    pub const ALL: [Surface; 2] = [Surface::Small, Surface::Large];

    pub fn key(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Large => "large",
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).expect("listed")
    }
}

/// A window's stored settings (`OVERLAY_*_SETTINGS`).
#[derive(Clone, Debug, PartialEq)]
pub struct WindowSettings {
    pub position: [f64; 6],
    pub tracker: String,
    pub display_duration: f64,
    pub fadeout_duration: f64,
    pub opacity: f64,
    /// The overlay's width in metres (the large log's stored value times 0.25).
    pub ui_scaling: f64,
}

impl WindowSettings {
    /// Reads stored settings; missing numbers are 0 and a missing tracker follows the head.
    pub fn from_json(value: &Value) -> Self {
        let number = |key: &str| value.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        Self {
            position: [number("x_pos"), number("y_pos"), number("z_pos"), number("x_rotation"), number("y_rotation"), number("z_rotation")],
            tracker: value.get("tracker").and_then(Value::as_str).unwrap_or("HMD").to_string(),
            display_duration: number("display_duration"),
            fadeout_duration: number("fadeout_duration"),
            opacity: value.get("opacity").and_then(Value::as_f64).unwrap_or(1.0),
            ui_scaling: value.get("ui_scaling").and_then(Value::as_f64).unwrap_or(1.0),
        }
    }

    /// What the position callback hands on: the position, `ui_scaling` and the tracker
    /// (`notifyPosition`).
    fn position_json(&self) -> Value {
        let [x, y, z, rx, ry, rz] = self.position;
        json!({
            "x_pos": x, "y_pos": y, "z_pos": z, "x_rotation": rx, "y_rotation": ry, "z_rotation": rz,
            "ui_scaling": self.ui_scaling, "tracker": self.tracker,
        })
    }
}

/// What the overlay tells its owner. Sent from the overlay's thread, never under its lock.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The overlay stopped ("runtime") (`failure_callback`).
    Failure(&'static str),
    /// A window's position was settled in VR (`position_changed_callback`).
    Position(Surface, Value),
}

pub type Events = Arc<dyn Fn(Event) + Send + Sync>;
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// How the overlay is made.
pub struct Options {
    pub vr: Arc<dyn Vr>,
    /// The settings of each surface, in [`Surface::ALL`] order.
    pub settings: [WindowSettings; 2],
    pub events: Events,
    /// Fixed log lines (no user text).
    pub log: Log,
    /// How often SteamVR is looked for (10 seconds; shorter in tests).
    pub steamvr_poll: Duration,
}

/// A publication's version: a later shutdown or clear makes it stale (`publicationToken`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token(u64, u64);

struct State {
    session: Option<Box<dyn Session>>,
    handles: HashMap<Surface, Handle>,
    owned: Vec<Handle>,
    submitted: HashMap<Handle, HashMap<&'static str, String>>,
    settings: [WindowSettings; 2],
    last_update: [Instant; 2],
    fade: [f64; 2],
    /// The captions are out of sight for now ([`Overlay::hide_captions`]).
    captions_hidden: bool,
    initialized: bool,
    constructing: bool,
    start_cancelled: bool,
    failure: Option<&'static str>,
    publication_generation: u64,
    run_generation: u64,
    output_generations: [u64; 2],
    run_stop: bool,
    reconnect_requested: bool,
    connect_failed: bool,
    connect_failure_logged: bool,
    thread_running: bool,
    position_pending: HashSet<Surface>,
    events: Vec<Event>,
    /// The controllers: pointing and grabbing.
    input: input::Interaction,
    /// The app's pages inside VR.
    panes: panes::Panes,
}

struct Shared {
    options: Options,
    state: Mutex<State>,
    wake: Condvar,
    /// Something happened on the app's pages, or they came or went.
    panes_changed: Condvar,
    thread: Mutex<Option<(u64, JoinHandle<()>)>>,
    epoch_start: Instant,
}

/// The overlays. Cheap to clone; every clone is the same overlay.
#[derive(Clone)]
pub struct Overlay {
    shared: Arc<Shared>,
}

impl Overlay {
    pub fn new(options: Options) -> Self {
        let now = Instant::now();
        let state = State {
            session: None,
            handles: HashMap::new(),
            owned: Vec::new(),
            submitted: HashMap::new(),
            settings: options.settings.clone(),
            last_update: [now; 2],
            fade: [1.0; 2],
            captions_hidden: false,
            initialized: false,
            constructing: false,
            start_cancelled: false,
            failure: None,
            publication_generation: 0,
            run_generation: 0,
            output_generations: [0; 2],
            run_stop: false,
            reconnect_requested: false,
            connect_failed: false,
            connect_failure_logged: false,
            thread_running: false,
            position_pending: HashSet::new(),
            events: Vec::new(),
            input: input::Interaction::default(),
            panes: panes::Panes::default(),
        };
        let (wake, panes_changed) = (Condvar::new(), Condvar::new());
        Self { shared: Arc::new(Shared { options, state: Mutex::new(state), wake, panes_changed, thread: Mutex::new(None), epoch_start: now }) }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn log(&self, text: &str) {
        (self.shared.options.log)(text);
    }

    /// Sends the events gathered under the lock, after letting it go.
    fn flush(&self, mut state: MutexGuard<'_, State>) {
        let events = std::mem::take(&mut state.events);
        let failed_run = events.iter().any(|event| matches!(event, Event::Failure(_))).then_some(state.run_generation);
        drop(state);
        if let Some(run) = failed_run {
            self.join_run(run);
        }
        for event in events {
            (self.shared.options.events)(event);
        }
    }

    fn seconds(&self, at: Instant) -> f64 {
        at.duration_since(self.shared.epoch_start).as_secs_f64()
    }

    // ---- lifecycle -------------------------------------------------------------------

    /// Starts the overlay thread, or keeps the running one (`startOverlay`). If a previous
    /// thread is stopping or failed, waits for it to finish and starts a fresh one; returns false
    /// only if the stopping thread does not exit in time or spawning fails.
    pub fn start(&self) -> bool {
        let mut waited = false;
        loop {
            let stopping = {
                let mut thread = self.shared.thread.lock().unwrap();
                let mut state = self.lock();
                if state.thread_running {
                    if state.failure.is_none() && !state.start_cancelled {
                        return true;
                    }
                    if waited {
                        return false;
                    }
                    let run = state.run_generation;
                    match thread.as_ref() {
                        Some((active, handle)) if *active == run && handle.thread().id() == std::thread::current().id() => return false,
                        Some((active, _)) if *active == run => (run, thread.take()),
                        _ => (run, None),
                    }
                } else {
                    state.start_cancelled = false;
                    state.failure = None;
                    state.publication_generation += 1;
                    state.run_generation += 1;
                    state.run_stop = false;
                    state.thread_running = true;
                    let run = state.run_generation;
                    drop(state);
                    let me = self.clone();
                    let spawned = std::thread::Builder::new().name("vr_overlay".into()).spawn(move || me.main()).ok();
                    if let Some(handle) = spawned {
                        *thread = Some((run, handle));
                        return true;
                    }
                    self.lock().thread_running = false;
                    return false;
                }
            };
            waited = true;
            let stopped = match stopping {
                (_, Some((run, worker))) => self.wait_for_worker(run, worker),
                (run, None) => self.wait_until_stopped(run),
            };
            if !stopped {
                return false;
            }
        }
    }

    /// Stops the thread and waits for it, at most 5 seconds (`shutdownOverlay`).
    pub fn shutdown(&self) {
        let (run, running, worker) = {
            let mut thread = self.shared.thread.lock().unwrap();
            let mut state = self.lock();
            state.start_cancelled = true;
            state.publication_generation += 1;
            state.initialized = false;
            state.run_stop = true;
            self.shared.wake.notify_all();
            let run = state.run_generation;
            let running = state.thread_running;
            let worker = match thread.as_ref() {
                Some((_, handle)) if handle.thread().id() == std::thread::current().id() => return,
                Some(_) => thread.take(),
                None => None,
            };
            (run, running, worker)
        };
        if let Some((run, worker)) = worker {
            self.wait_for_worker(run, worker);
        } else if running {
            self.wait_until_stopped(run);
        }
    }

    fn wait_for_worker(&self, run: u64, worker: JoinHandle<()>) -> bool {
        let deadline = Instant::now() + SHUTDOWN_JOIN;
        while !worker.is_finished() && Instant::now() < deadline {
            let left = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(10));
            let state = self.lock();
            if state.thread_running && state.run_generation == run {
                let _ = self.shared.wake.wait_timeout(state, left);
            } else {
                drop(state);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        if worker.is_finished() {
            let _ = worker.join();
            true
        } else {
            self.log("overlay: shutdown timed out; the thread stops on its own");
            let mut thread = self.shared.thread.lock().unwrap();
            if thread.is_none() {
                *thread = Some((run, worker));
            }
            false
        }
    }

    fn wait_until_stopped(&self, run: u64) -> bool {
        let deadline = Instant::now() + SHUTDOWN_JOIN;
        let mut state = self.lock();
        while state.thread_running && state.run_generation == run {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self.shared.wake.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    /// Waits for a failed run's worker thread to finish before delivering `Event::Failure` from
    /// another thread. No-op on the worker thread itself (where `finish_thread` already ran) or
    /// when a newer run already replaced it.
    fn join_run(&self, run: u64) {
        let worker = {
            let mut thread = self.shared.thread.lock().unwrap();
            match thread.as_ref() {
                Some((active, handle)) if *active == run && handle.thread().id() == std::thread::current().id() => return,
                Some((active, _)) if *active == run => thread.take(),
                _ => None,
            }
        };
        if let Some((run, worker)) = worker {
            self.wait_for_worker(run, worker);
        } else {
            self.wait_until_stopped(run);
        }
    }

    /// Whether the overlays are made and connected (`initialized`).
    pub fn initialized(&self) -> bool {
        self.lock().initialized
    }

    /// Whether the thread runs (waiting for SteamVR or connected).
    pub fn running(&self) -> bool {
        self.lock().thread_running
    }

    fn wait_unless_cancelled(&self, seconds: Duration) -> bool {
        let deadline = Instant::now() + seconds;
        let mut state = self.lock();
        loop {
            if state.start_cancelled {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            state = self.shared.wake.wait_timeout(state, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn main(&self) {
        self.log("overlay: checking whether SteamVR runs");
        let poll = self.shared.options.steamvr_poll;
        loop {
            while !self.shared.options.vr.runtime_running() {
                if self.wait_unless_cancelled(poll) {
                    return self.ended();
                }
            }
            if self.wait_unless_cancelled(Duration::ZERO) {
                return self.ended();
            }
            {
                let mut state = self.lock();
                state.run_stop = false;
                state.reconnect_requested = false;
            }
            match self.shared.options.vr.connect() {
                Err(error) => {
                    let missing = error.0 == "openvr_api_not_found";
                    let mut state = self.lock();
                    state.connect_failed = true;
                    if !state.connect_failure_logged {
                        state.connect_failure_logged = true;
                        drop(state);
                        self.log(if missing {
                            "overlay: the OpenVR library was not found"
                        } else {
                            "overlay: cannot connect to SteamVR; trying again until it connects"
                        });
                    } else {
                        drop(state);
                    }
                    if missing {
                        let mut state = self.lock();
                        self.report_failure(&mut state, "runtime");
                        self.finish_thread(&mut state);
                        self.flush(state);
                        return;
                    }
                }
                Ok(session) => {
                    {
                        let mut state = self.lock();
                        state.connect_failed = false;
                        state.connect_failure_logged = false;
                        state.session = Some(session);
                    }
                    let ok = self.init();
                    if ok && !self.lock().start_cancelled {
                        self.mainloop();
                    }
                    self.teardown();
                    if !ok {
                        let mut state = self.lock();
                        self.report_failure(&mut state, "runtime");
                        self.finish_thread(&mut state);
                        self.flush(state);
                        return;
                    }
                }
            }
            if self.lock().start_cancelled {
                return self.ended();
            }
            let reconnect = self.lock().reconnect_requested;
            if !reconnect && self.wait_unless_cancelled(poll) {
                return self.ended();
            }
        }
    }

    fn ended(&self) {
        let mut state = self.lock();
        self.finish_thread(&mut state);
        self.flush(state);
    }

    fn finish_thread(&self, state: &mut State) {
        state.initialized = false;
        state.thread_running = false;
        state.run_stop = true;
        self.shared.wake.notify_all();
    }

    fn report_failure(&self, state: &mut State, reason: &'static str) {
        state.failure = Some(reason);
        state.start_cancelled = true;
        state.publication_generation += 1;
        state.initialized = false;
        state.run_stop = true;
        self.shared.wake.notify_all();
        state.events.push(Event::Failure(reason));
    }

    /// Makes the overlays (`init`). False when SteamVR refused.
    fn init(&self) -> bool {
        let mut state = self.lock();
        let result = self.build(&mut state);
        state.constructing = false;
        match result {
            Ok(()) => {
                state.initialized = !state.start_cancelled;
                drop(state);
                self.log("overlay: started");
                true
            }
            Err(error) => {
                drop(state);
                self.log(&format!("overlay: making the overlays failed: {error}"));
                false
            }
        }
    }

    fn build(&self, state: &mut State) -> Result<(), VrError> {
        state.submitted.clear();
        state.handles.clear();
        state.constructing = true;
        state.input = input::Interaction::default();
        // The overlay keys: ASTAROT0 and ASTAROT1 for the windows, ASTAROT_<part> for the rest
        // (VRCT up to 0.5.x; SteamVR keeps nothing under them, ADR-014 2.2).
        for (i, surface) in Surface::ALL.into_iter().enumerate() {
            let handle = self.create(state, &format!("ASTAROT{i}"))?;
            state.handles.insert(surface, handle);
            self.submit(state, handle, "visibility", "show".into(), |s| s.show(handle))?;
        }
        self.make_pointers(state)?;
        for surface in Surface::ALL {
            let handle = state.handles[&surface];
            let session = state.session.as_mut().expect("connected");
            session.set_caption(handle, &[0; 4], 1, 1)?;
            session.set_color(handle, [1.0, 1.0, 1.0])?;
            input::remember_image(state, surface, &[0, 0, 0, 0], 1, 1);
            let opacity = state.settings[surface.index()].opacity;
            self.set_alpha(state, surface, opacity)?;
            self.apply_width(state, surface)?;
            self.update_position(state, surface)?;
        }
        self.make_panes(state);
        Ok(())
    }

    fn create(&self, state: &mut State, key: &str) -> Result<Handle, VrError> {
        let handle = state.session.as_mut().expect("connected").create_overlay(key, key)?;
        state.owned.push(handle);
        state.submitted.remove(&handle);
        Ok(handle)
    }

    /// A call whose value is remembered; the same value is not sent again (`submitOverlay`).
    fn submit(
        &self,
        state: &mut State,
        handle: Handle,
        key: &'static str,
        value: String,
        call: impl FnOnce(&mut dyn Session) -> Result<(), VrError>,
    ) -> Result<(), VrError> {
        if state.submitted.get(&handle).and_then(|m| m.get(key)) == Some(&value) {
            return Ok(());
        }
        let Some(session) = state.session.as_mut() else { return Ok(()) };
        match call(session.as_mut()) {
            Ok(()) => {
                state.submitted.entry(handle).or_default().insert(key, value);
                Ok(())
            }
            Err(error) => {
                state.submitted.remove(&handle);
                Err(error)
            }
        }
    }

    fn connected(state: &State) -> bool {
        state.session.is_some() && (state.initialized || state.constructing)
    }

    fn set_alpha(&self, state: &mut State, surface: Surface, alpha: f64) -> Result<(), VrError> {
        if !Self::connected(state) {
            return Ok(());
        }
        let handle = state.handles[&surface];
        let alpha = if state.captions_hidden { 0.0 } else { alpha };
        self.submit(state, handle, "alpha", format!("{alpha}"), |s| s.set_alpha(handle, alpha as f32))
    }

    fn apply_width(&self, state: &mut State, surface: Surface) -> Result<(), VrError> {
        if !Self::connected(state) {
            return Ok(());
        }
        let handle = state.handles[&surface];
        let width = state.settings[surface.index()].ui_scaling;
        self.submit(state, handle, "width", format!("{width}"), |s| s.set_width(handle, width as f32))
    }

    fn tracker(state: &mut State, name: &str) -> (Tracker, Option<Device>) {
        let tracker = Tracker::from_setting(name);
        let device = match tracker {
            Tracker::Playspace => None,
            Tracker::Hmd => Some(HMD),
            Tracker::LeftHand => Some(state.session.as_mut().map_or(INVALID_DEVICE, |s| s.hand(Hand::Left))),
            Tracker::RightHand => Some(state.session.as_mut().map_or(INVALID_DEVICE, |s| s.hand(Hand::Right))),
        };
        (tracker, device)
    }

    fn relative(state: &State, surface: Surface) -> Mat34 {
        let settings = &state.settings[surface.index()];
        math::relative_pose(Tracker::from_setting(&settings.tracker), settings.position)
    }

    fn set_transform(&self, state: &mut State, handle: Handle, device: Option<Device>, pose: &Mat34) -> Result<(), VrError> {
        let value = format!("{device:?} {pose:?}");
        let pose = *pose;
        match device {
            None => self.submit(state, handle, "transform", value, |s| s.set_transform_absolute(handle, &pose)),
            Some(device) => self.submit(state, handle, "transform", value, |s| s.set_transform_relative(handle, device, &pose)),
        }
    }

    /// Places a window at its stored position (`updatePosition`); a window on a hand that is
    /// not tracked yet waits.
    fn update_position(&self, state: &mut State, surface: Surface) -> Result<(), VrError> {
        if !Self::connected(state) {
            return Ok(());
        }
        let name = state.settings[surface.index()].tracker.clone();
        let (_, device) = Self::tracker(state, &name);
        let available = match device {
            None => true,
            Some(device) => state.session.as_mut().is_some_and(|s| s.connected(device)),
        };
        if available {
            let relative = Self::relative(state, surface);
            let handle = state.handles[&surface];
            self.set_transform(state, handle, device, &relative)?;
            state.position_pending.remove(&surface);
        } else {
            state.position_pending.insert(surface);
        }
        Ok(())
    }

    fn mainloop(&self) {
        loop {
            let started = Instant::now();
            let mut state = self.lock();
            if state.run_stop || state.start_cancelled || !state.initialized {
                break;
            }
            if state.session.as_mut().is_none_or(|s| s.quit_requested()) {
                drop(state);
                self.log("overlay: SteamVR quit");
                break;
            }
            if let Err(error) = self.tick(&mut state) {
                self.log(&format!("overlay: {error}"));
            }
            // Quicker while a window is held or a page is pointed at.
            let quick = state.input.grabbing.is_some() || state.panes.wants_quick_ticks();
            let interval = Duration::from_secs_f64(timing::loop_interval(quick));
            self.flush(state);
            let mut state = self.lock();
            let deadline = started + interval;
            while !state.run_stop && !state.start_cancelled {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                state = self.shared.wake.wait_timeout(state, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
    }

    fn tick(&self, state: &mut State) -> Result<(), VrError> {
        let now = Instant::now();
        for surface in Surface::ALL {
            self.update_alpha(state, surface, now)?;
        }
        for surface in state.position_pending.clone() {
            self.update_position(state, surface)?;
        }
        let poses = state.session.as_mut().map(|s| s.poses()).unwrap_or_default();
        let pose_of = |device: Option<Device>| -> Option<Mat4> {
            match device {
                None => Some(math::IDENTITY),
                Some(device) => poses.get(device as usize).copied().flatten(),
            }
        };
        let seconds = self.seconds(now);
        self.update_panes(state, &pose_of, seconds);
        if let Err(error) = self.update_input(state, &pose_of, seconds) {
            self.on_input_error(state, &error);
        }
        Ok(())
    }

    /// The fade-out after the display time, or the stored opacity (`update`).
    fn update_alpha(&self, state: &mut State, surface: Surface, now: Instant) -> Result<(), VrError> {
        let settings = &state.settings[surface.index()];
        let (opacity, fadeout, display) = (settings.opacity, settings.fadeout_duration, settings.display_duration);
        let alpha = if fadeout != 0.0 {
            let elapsed = (now.duration_since(state.last_update[surface.index()]).as_secs_f64() - display).max(0.0);
            let ratio = (1.0 - elapsed / fadeout).max(0.0);
            state.fade[surface.index()] = ratio;
            ratio * opacity
        } else {
            opacity
        };
        self.set_alpha(state, surface, alpha)
    }

    fn teardown(&self) {
        let mut state = self.lock();
        state.initialized = false;
        let handles = std::mem::take(&mut state.owned);
        if let Some(session) = state.session.as_mut() {
            for handle in handles {
                let _ = session.destroy_overlay(handle);
            }
        }
        state.handles.clear();
        state.submitted.clear();
        state.position_pending.clear();
        state.captions_hidden = false;
        state.input = input::Interaction::default();
        state.panes.disconnected();
        self.shared.panes_changed.notify_all();
        state.session = None;
        self.flush(state);
        self.log("overlay: stopped");
    }

    // ---- publication -----------------------------------------------------------------

    pub fn publication_token(&self, surface: Surface) -> Token {
        let state = self.lock();
        Token(state.publication_generation, state.output_generations[surface.index()])
    }

    /// Whether a publication begun with `token` may still show (`publicationCurrent`).
    pub fn publication_current(&self, surface: Surface, token: Token) -> bool {
        let state = self.lock();
        !state.start_cancelled && token == Token(state.publication_generation, state.output_generations[surface.index()])
    }

    /// Shows an RGBA picture on a subtitle overlay (`updateImage`). `Ok(false)` when it was
    /// cancelled (turned off, cleared, not connected); a failed upload reconnects once and tries
    /// again, then gives the error.
    pub fn update_image(&self, surface: Surface, rgba: &[u8], width: u32, height: u32, token: Token, current: &dyn Fn() -> bool)
    -> Result<bool, VrError> {
        Ok(self.upload_image(surface, rgba, width, height, token, current)?.unwrap_or(false))
    }

    /// Keep the settings sample above the panel, below the launcher and pointer.
    pub fn show_sample(&self, surface: Surface, picture: &crate::canvas::Canvas, token: Token, current: &dyn Fn() -> bool)
    -> Result<bool, VrError> {
        let order = crate::panes::Pane::Panel.sort_order() + 1;
        Ok(self.upload_at_order(surface, &picture.pixels, (picture.width, picture.height), token, current, order)?.unwrap_or(false))
    }

    /// None if cancelled before upload. Some records that SteamVR received the
    /// picture and whether it was still current when the upload finished.
    pub fn upload_image(&self, surface: Surface, rgba: &[u8], width: u32, height: u32, token: Token, current: &dyn Fn() -> bool)
    -> Result<Option<bool>, VrError> {
        self.upload_at_order(surface, rgba, (width, height), token, current, 0)
    }

    fn upload_at_order(&self, surface: Surface, rgba: &[u8], (width, height): (u32, u32), token: Token,
        current: &dyn Fn() -> bool, order: u32) -> Result<Option<bool>, VrError> {
        let valid = |state: &State| {
            !state.start_cancelled
                && Token(state.publication_generation, state.output_generations[surface.index()]) == token
                && current()
        };
        for attempt in 0..2 {
            {
                let mut state = self.lock();
                if !valid(&state) || !state.initialized {
                    return Ok(None);
                }
                let handle = state.handles[&surface];
                // The order belongs to this picture. A stale sample must not raise a newer caption.
                let result = self.submit(&mut state, handle, "sort", order.to_string(), |s| s.set_sort_order(handle, order))
                    .and_then(|()| state.session.as_mut().expect("initialized").set_caption(handle, rgba, width, height));
                match result {
                    Ok(()) => {
                        input::remember_image(&mut state, surface, rgba, width, height);
                        let index = surface.index();
                        state.last_update[index] = Instant::now();
                        state.fade[index] = 1.0;
                        let (opacity, fadeout) = (state.settings[index].opacity, state.settings[index].fadeout_duration);
                        let _ = if fadeout != 0.0 { self.update_alpha(&mut state, surface, Instant::now()) } else { self.set_alpha(&mut state, surface, opacity) };
                        let still_current = valid(&state);
                        if !still_current && surface == Surface::Small {
                            // Small logs have no history. Blank this upload before
                            // another publisher can replace it under the same lock.
                            let result = self.blank_image(&mut state, surface);
                            self.flush(state);
                            result?;
                        }
                        return Ok(Some(still_current));
                    }
                    Err(error) => {
                        self.log(&format!("overlay: uploading {} subtitle {width}x{height} failed: {error}", surface.key()));
                        if !valid(&state) {
                            return Ok(None);
                        }
                        if attempt == 1 {
                            return Err(error);
                        }
                        // The owner tears down and reconnects (`reStartOverlay`).
                        state.initialized = false;
                        state.reconnect_requested = true;
                        state.run_stop = true;
                        self.shared.wake.notify_all();
                    }
                }
            }
            let deadline = Instant::now() + REINIT_WAIT;
            let mut state = self.lock();
            while !state.initialized && valid(&state) && Instant::now() < deadline {
                state = self.shared.wake.wait_timeout(state, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
            }
            if !valid(&state) {
                return Ok(None);
            }
            if !state.initialized {
                return Err(VrError("overlay reinitialization timed out".into()));
            }
        }
        Ok(None)
    }

    /// Clears a subtitle overlay and makes pictures on their way stale (`clearImage`).
    pub fn clear_image(&self, surface: Surface) {
        let mut state = self.lock();
        state.output_generations[surface.index()] += 1;
        let _ = self.blank_image(&mut state, surface);
        self.flush(state);
    }

    /// Takes the captions out of sight for now, or shows them again. They go on being drawn, and
    /// nothing is saved: the next connection to SteamVR shows them. While one is held, it stays.
    pub fn hide_captions(&self, hidden: bool) {
        let mut state = self.lock();
        if !state.initialized || state.captions_hidden == hidden || state.input.grabbing.is_some() {
            return;
        }
        state.captions_hidden = hidden;
        for surface in Surface::ALL {
            if hidden {
                let _ = self.set_alpha(&mut state, surface, 0.0);
            } else {
                // The last caption has its whole time once more.
                self.wake(&mut state, surface);
            }
        }
        self.shared.panes_changed.notify_all();
        self.flush(state);
    }

    fn blank_image(&self, state: &mut State, surface: Surface) -> Result<(), VrError> {
        input::forget_image(state, surface);
        if state.initialized {
            let handle = state.handles[&surface];
            if let Err(error) = state.session.as_mut().expect("initialized").set_caption(handle, &[0; 4], 1, 1) {
                self.log(&format!("overlay: clearing {} subtitle failed: {error}", surface.key()));
                self.report_failure(state, "runtime");
                return Err(error);
            }
        }
        Ok(())
    }

    // ---- settings --------------------------------------------------------------------

    /// New settings for a window: position, times, opacity and width
    /// (`updateOverlaySmallLogSettings`).
    pub fn set_window(&self, surface: Surface, settings: WindowSettings) {
        let mut state = self.lock();
        state.settings[surface.index()] = settings;
        let result = (|| -> Result<(), VrError> {
            self.update_position(&mut state, surface)?;
            self.apply_width(&mut state, surface)?;
            let now = Instant::now();
            self.update_alpha(&mut state, surface, now)
        })();
        if result.is_err() {
            self.log("overlay: applying a setting failed");
        }
        self.flush(state);
    }

    fn world_pose(state: &mut State, surface: Surface, pose_of: &dyn Fn(Option<Device>) -> Option<Mat4>) -> Option<Mat4> {
        let name = state.settings[surface.index()].tracker.clone();
        let (_, device) = Self::tracker(state, &name);
        let tracker_pose = pose_of(device)?;
        Some(math::mul(&tracker_pose, &math::to_homogeneous(&Self::relative(state, surface))))
    }

    /// Stores where a window now is, from its pose relative to its tracker (`commitPosition`).
    fn commit_position(&self, state: &mut State, surface: Surface, relative: &Mat34) {
        let index = surface.index();
        let base = Tracker::from_setting(&state.settings[index].tracker).base();
        if let Some(position) = math::matrix_to_position(&base, relative) {
            state.settings[index].position = position.map(layout::round4);
        }
        state.events.push(Event::Position(surface, state.settings[index].position_json()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::fake::FakeVr;

    fn settings() -> [WindowSettings; 2] {
        let base = |tracker: &str, fade: f64, scaling: f64| WindowSettings {
            position: [0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
            tracker: tracker.into(),
            display_duration: 5.0,
            fadeout_duration: fade,
            opacity: 1.0,
            ui_scaling: scaling,
        };
        [base("HMD", 2.0, 1.0), base("HMD", 2.0, 0.25)]
    }

    fn overlay(vr: &FakeVr, events: Arc<Mutex<Vec<Event>>>) -> Overlay {
        let sink = Arc::clone(&events);
        Overlay::new(Options {
            vr: Arc::new(vr.clone()),
            settings: settings(),
            events: Arc::new(move |e| sink.lock().unwrap().push(e)),
            log: Arc::new(|_| {}),
            steamvr_poll: Duration::from_millis(20),
        })
    }

    fn wait(what: &str, f: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !f() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn waits_for_steamvr_then_makes_the_overlays() {
        let vr = FakeVr::default();
        let events = Arc::new(Mutex::new(Vec::new()));
        let overlay = overlay(&vr, events);
        assert!(overlay.start());
        std::thread::sleep(Duration::from_millis(60));
        assert!(!overlay.initialized());
        assert_eq!(vr.with(|s| s.connects), 0);
        vr.with(|s| {
            s.running = true;
            s.hands_connected = true;
        });
        wait("connected", || overlay.initialized());
        let keys: Vec<String> = vr.with(|s| s.created.iter().map(|(k, _)| k.clone()).collect());
        assert_eq!(keys, ["ASTAROT0", "ASTAROT1", "ASTAROT_pointer_dot", "ASTAROT_pointer_plus", "ASTAROT_pointer_minus"]);
        let small = vr.handle("ASTAROT0").unwrap();
        assert!(vr.with(|s| s.visible.contains(&small)));
        overlay.shutdown();
        assert!(!overlay.running());
        assert_eq!(vr.with(|s| s.sessions_open), 0);
    }

    #[test]
    fn a_picture_shows_then_fades_and_a_clear_cancels_older_ones() {
        let vr = FakeVr::running();
        let overlay = overlay(&vr, Arc::new(Mutex::new(Vec::new())));
        let token = overlay.publication_token(Surface::Small);
        assert_eq!(overlay.update_image(Surface::Small, &[0; 16], 2, 2, token, &|| true), Ok(false), "not connected yet");
        overlay.start();
        wait("connected", || overlay.initialized());
        let token = overlay.publication_token(Surface::Small);
        assert_eq!(overlay.update_image(Surface::Small, &[0; 16], 2, 2, token, &|| true), Ok(true));
        let small = vr.handle("ASTAROT0").unwrap();
        assert_eq!(vr.with(|s| s.raw[&small]), (2, 2));
        overlay.clear_image(Surface::Small);
        assert_eq!(overlay.update_image(Surface::Small, &[0; 16], 2, 2, token, &|| true), Ok(false), "stale after a clear");
        assert_eq!(vr.with(|s| s.raw[&small]), (1, 1));
        let large = vr.handle("ASTAROT1").unwrap();
        assert_eq!(vr.with(|s| s.captions.clone()), [
            (small, 1, 1), (large, 1, 1), (small, 2, 2), (small, 1, 1),
        ]);
        overlay.shutdown();
    }

    #[test]
    fn steamvr_quitting_closes_and_reconnects() {
        let vr = FakeVr::running();
        let overlay = overlay(&vr, Arc::new(Mutex::new(Vec::new())));
        overlay.start();
        wait("connected", || overlay.initialized());
        vr.with(|s| s.quit = true);
        wait("reconnected", || vr.with(|s| s.connects) >= 2 && overlay.initialized());
        overlay.shutdown();
        assert_eq!(vr.with(|s| s.sessions_open), 0);
    }

    #[test]
    fn a_failing_upload_retries_the_picture_on_one_new_connection() {
        let vr = FakeVr::running();
        let events = Arc::new(Mutex::new(Vec::new()));
        let overlay = overlay(&vr, events.clone());
        overlay.start();
        wait("connected", || overlay.initialized());
        let before = vr.with(|s| {
            s.fail_raw_once = true;
            s.captions.clear();
            s.connects
        });
        let token = overlay.publication_token(Surface::Large);
        assert_eq!(overlay.update_image(Surface::Large, &[7; 24], 3, 2, token, &|| true), Ok(true));
        overlay.shutdown();
        vr.with(|s| {
            assert_eq!(s.connects, before + 1);
            // The two 1x1 clears belong to initialization of the new windows.
            let sizes: Vec<_> = s.captions.iter().map(|&(_, w, h)| (w, h)).collect();
            assert_eq!(sizes, [(3, 2), (1, 1), (1, 1), (3, 2)]);
            assert_ne!(s.captions[0].0, s.captions[3].0, "retry used the retired handle");
        });
        assert!(events.lock().unwrap().is_empty());
    }

    #[test]
    fn a_failing_upload_reconnects_once_then_reports() {
        let vr = FakeVr::running();
        let events = Arc::new(Mutex::new(Vec::new()));
        let overlay = overlay(&vr, events.clone());
        overlay.start();
        wait("connected", || overlay.initialized());
        let before = vr.with(|s| {
            s.fail_raw = true;
            s.captions.clear();
            s.connects
        });
        let token = overlay.publication_token(Surface::Large);
        // The failed initialization cancels this publication and reports the failure.
        assert_eq!(overlay.update_image(Surface::Large, &[7; 24], 3, 2, token, &|| true), Ok(false));
        wait("runtime failure", || !events.lock().unwrap().is_empty());
        overlay.shutdown();
        assert_eq!(*events.lock().unwrap(), [Event::Failure("runtime")]);
        vr.with(|s| {
            assert_eq!(s.connects, before + 1);
            let sizes: Vec<_> = s.captions.iter().map(|&(_, w, h)| (w, h)).collect();
            assert_eq!(sizes, [(3, 2)]);
            assert_eq!(s.sessions_open, 0);
        });
    }

    #[test]
    fn start_retries_immediately_when_failure_is_reported_after_failed_init() {
        use std::sync::mpsc::channel;

        let vr = FakeVr::running();
        let (failed_tx, failed_rx) = channel();
        let (release_tx, release_rx) = channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let overlay = Overlay::new(Options {
            vr: Arc::new(vr.clone()),
            settings: settings(),
            events: Arc::new(move |event| {
                if matches!(event, Event::Failure("runtime")) {
                    let _ = failed_tx.send(());
                    let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
                }
            }),
            log: Arc::new(|_| {}),
            steamvr_poll: Duration::from_millis(20),
        });
        assert!(overlay.start());
        wait("connected", || overlay.initialized());

        vr.with(|s| s.fail_raw = true);
        let token = overlay.publication_token(Surface::Large);
        let _ = overlay.update_image(Surface::Large, &[0; 4], 1, 1, token, &|| true);
        failed_rx.recv_timeout(Duration::from_secs(5)).expect("failure event reported");

        assert_eq!(vr.with(|s| s.sessions_open), 0, "failed session closed before failure event");
        assert!(!overlay.running(), "failed worker stopped before failure event");
        vr.with(|s| s.fail_raw = false);
        assert!(overlay.start(), "retry while failure callback is still active");
        let _ = release_tx.send(());

        wait("reconnected", || overlay.initialized() && vr.with(|s| s.sessions_open) == 1);
        overlay.shutdown();
        assert_eq!(vr.with(|s| s.sessions_open), 0);
    }

    #[test]
    fn start_retries_immediately_when_failure_is_reported_for_missing_library() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc::channel;

        struct SwitchableVr {
            missing: Arc<AtomicBool>,
            inner: FakeVr,
        }

        impl Vr for SwitchableVr {
            fn runtime_running(&self) -> bool {
                self.inner.runtime_running()
            }
            fn connect(&self) -> Result<Box<dyn Session>, VrError> {
                if self.missing.load(Ordering::SeqCst) {
                    return Err(VrError("openvr_api_not_found".into()));
                }
                self.inner.connect()
            }
        }

        let vr = FakeVr::running();
        let missing = Arc::new(AtomicBool::new(true));
        let (failed_tx, failed_rx) = channel();
        let (release_tx, release_rx) = channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let overlay = Overlay::new(Options {
            vr: Arc::new(SwitchableVr { missing: Arc::clone(&missing), inner: vr.clone() }),
            settings: settings(),
            events: Arc::new(move |event| {
                if matches!(event, Event::Failure("runtime")) {
                    let _ = failed_tx.send(());
                    let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
                }
            }),
            log: Arc::new(|_| {}),
            steamvr_poll: Duration::from_millis(20),
        });
        assert!(overlay.start());
        failed_rx.recv_timeout(Duration::from_secs(5)).expect("failure event reported");

        assert!(!overlay.running(), "failed worker stopped before failure event");
        missing.store(false, Ordering::SeqCst);
        assert!(overlay.start(), "retry while missing-library callback is still active");
        let _ = release_tx.send(());

        wait("connected after retry", || overlay.initialized() && vr.with(|s| s.sessions_open) == 1);
        overlay.shutdown();
        assert_eq!(vr.with(|s| s.sessions_open), 0);
    }

    #[test]
    fn start_retries_cleanly_after_clear_image_failure() {
        let vr = FakeVr::running();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&observed);
        let vr_check = vr.clone();
        let overlay_slot: Arc<Mutex<Option<Overlay>>> = Arc::new(Mutex::new(None));
        let overlay_ref = Arc::clone(&overlay_slot);
        let overlay = Overlay::new(Options {
            vr: Arc::new(vr.clone()),
            settings: settings(),
            events: Arc::new(move |event| {
                if matches!(event, Event::Failure("runtime")) {
                    let running = overlay_ref.lock().unwrap().as_ref().unwrap().running();
                    let open = vr_check.with(|s| s.sessions_open);
                    seen.lock().unwrap().push((running, open));
                }
            }),
            log: Arc::new(|_| {}),
            steamvr_poll: Duration::from_millis(20),
        });
        *overlay_slot.lock().unwrap() = Some(overlay.clone());

        assert!(overlay.start());
        wait("connected", || overlay.initialized());
        vr.with(|s| s.fail_raw = true);
        overlay.clear_image(Surface::Small);

        assert_eq!(*observed.lock().unwrap(), vec![(false, 0)], "worker and session stopped before failure event");
        vr.with(|s| s.fail_raw = false);
        assert!(overlay.start());
        wait("reconnected", || overlay.initialized() && vr.with(|s| s.sessions_open) == 1);
        overlay.shutdown();
        assert_eq!(vr.with(|s| s.sessions_open), 0);
    }

    #[test]
    fn start_waits_for_a_stopping_thread_and_starts_a_new_one() {
        use std::sync::mpsc::{Receiver, Sender, channel};

        type TeardownGate = Arc<Mutex<Option<(Sender<()>, Receiver<()>)>>>;

        struct BlockingTeardownSession {
            inner: Box<dyn Session>,
            gate: TeardownGate,
        }

        impl Session for BlockingTeardownSession {
            fn create_overlay(&mut self, key: &str, name: &str) -> Result<Handle, VrError> { self.inner.create_overlay(key, name) }
            fn destroy_overlay(&mut self, overlay: Handle) -> Result<(), VrError> {
                if let Some((entered, release)) = self.gate.lock().unwrap().take() {
                    let _ = entered.send(());
                    let _ = release.recv_timeout(Duration::from_secs(5));
                }
                self.inner.destroy_overlay(overlay)
            }
            fn set_raw(&mut self, overlay: Handle, rgba: &[u8], width: u32, height: u32) -> Result<(), VrError> { self.inner.set_raw(overlay, rgba, width, height) }
            fn set_caption(&mut self, overlay: Handle, rgba: &[u8], width: u32, height: u32) -> Result<(), VrError> { self.inner.set_caption(overlay, rgba, width, height) }
            fn set_alpha(&mut self, overlay: Handle, alpha: f32) -> Result<(), VrError> { self.inner.set_alpha(overlay, alpha) }
            fn set_color(&mut self, overlay: Handle, rgb: [f32; 3]) -> Result<(), VrError> { self.inner.set_color(overlay, rgb) }
            fn set_width(&mut self, overlay: Handle, metres: f32) -> Result<(), VrError> { self.inner.set_width(overlay, metres) }
            fn set_sort_order(&mut self, overlay: Handle, order: u32) -> Result<(), VrError> { self.inner.set_sort_order(overlay, order) }
            fn set_transform_absolute(&mut self, overlay: Handle, pose: &Mat34) -> Result<(), VrError> { self.inner.set_transform_absolute(overlay, pose) }
            fn set_transform_relative(&mut self, overlay: Handle, device: Device, pose: &Mat34) -> Result<(), VrError> { self.inner.set_transform_relative(overlay, device, pose) }
            fn show(&mut self, overlay: Handle) -> Result<(), VrError> { self.inner.show(overlay) }
            fn hide(&mut self, overlay: Handle) -> Result<(), VrError> { self.inner.hide(overlay) }
            fn quit_requested(&mut self) -> bool { self.inner.quit_requested() }
            fn hand(&mut self, hand: Hand) -> Device { self.inner.hand(hand) }
            fn connected(&mut self, device: Device) -> bool { self.inner.connected(device) }
            fn poses(&mut self) -> Vec<Option<Mat4>> { self.inner.poses() }
        }

        struct BlockingTeardownVr {
            inner: FakeVr,
            gate: TeardownGate,
        }

        impl Vr for BlockingTeardownVr {
            fn runtime_running(&self) -> bool { self.inner.runtime_running() }
            fn connect(&self) -> Result<Box<dyn Session>, VrError> {
                Ok(Box::new(BlockingTeardownSession { inner: self.inner.connect()?, gate: Arc::clone(&self.gate) }))
            }
        }

        let vr = FakeVr::running();
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        let gate = Arc::new(Mutex::new(Some((entered_tx, release_rx))));
        let overlay = Overlay::new(Options {
            vr: Arc::new(BlockingTeardownVr { inner: vr.clone(), gate }),
            settings: settings(),
            events: Arc::new(|_| {}),
            log: Arc::new(|_| {}),
            steamvr_poll: Duration::from_millis(20),
        });
        assert!(overlay.start());
        wait("connected", || overlay.initialized());

        let stopping = overlay.clone();
        let stop_thread = std::thread::spawn(move || stopping.shutdown());
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("worker entered teardown");

        let restarting = overlay.clone();
        let (starting_tx, starting_rx) = channel();
        let start_thread = std::thread::spawn(move || {
            let _ = starting_tx.send(());
            restarting.start()
        });
        starting_rx.recv_timeout(Duration::from_secs(5)).expect("restart thread started");
        let _ = release_tx.send(());

        stop_thread.join().unwrap();
        assert!(start_thread.join().unwrap(), "start waits for stopping thread and restarts");
        wait("reconnected", || overlay.initialized() && vr.with(|s| s.sessions_open) == 1);
        overlay.shutdown();
        assert_eq!(vr.with(|s| s.sessions_open), 0);
    }
}
