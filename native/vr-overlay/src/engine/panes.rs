//! The app's pages inside VR on the overlay thread ([`crate::panes`]): when the launcher and the
//! panel show, where they hang, and what the lasers and the triggers do on them.
//!
//! The pages have overlays only while they are on, so the captions are as without them otherwise.
//! A page that SteamVR refuses is logged and left out: it never takes the captions with it.

use super::input::Aim;
use super::{Overlay, State};
use crate::math::{self, Mat4, Vec3};
use crate::panes::{LauncherSight, Pane, PaneEvent, PaneInput, PaneView, PanelView, Picture, launcher_pose};
use crate::pose;
use crate::runtime::{Device, HMD, Hand, Handle, INVALID_DEVICE, VrError};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The stick scrolls past this, by this share of the page's height in a second at full tilt.
const SCROLL_DEADZONE: f64 = 0.3;
const SCROLL_PER_SEC: f64 = 1.2;
/// The longest step of the scrolling in one tick.
const MAX_STEP_SEC: f64 = 0.1;
/// The events kept for an app that does not take them.
const EVENTS_KEPT: usize = 256;

/// The hand on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pointer {
    pane: Pane,
    hand: Device,
    /// Its trigger was pressed on the page and is still held.
    pressed: bool,
}

/// The panel. It stays closed until it was opened, and is placed once the head is tracked.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Panel {
    #[default]
    Closed,
    Opening,
    Open { pose: Mat4, out_of_sight: bool },
}

#[derive(Default)]
pub(super) struct Panes {
    on: bool,
    handles: [Option<Handle>; 2],
    /// What each page shows. The launcher's is kept, so that a new connection to SteamVR shows it
    /// again.
    pictures: [Option<Arc<Picture>>; 2],
    sight: LauncherSight,
    panel: Panel,
    pointer: Option<Pointer>,
    /// The trigger of each hand in the last tick. Only a fresh press counts, not one held while
    /// the laser slides onto a page.
    triggers: HashMap<Device, bool>,
    scrolled: Option<f64>,
    events: Vec<PaneEvent>,
    /// The view [`Overlay::pane_events`] told last.
    told: PaneView,
    /// The pages were turned off since. The app is told so once, also when they are on again by
    /// then: its pictures and what it knows of a press went with them.
    gone: bool,
    error: Option<String>,
    /// When overlays that SteamVR refused are asked for again.
    retry_at: Option<f64>,
}

impl Panes {
    fn view(&self) -> PaneView {
        PaneView {
            connected: self.handles.iter().all(Option::is_some),
            launcher: self.sight.shown,
            panel: match self.panel {
                Panel::Closed => PanelView::Closed,
                Panel::Opening => PanelView::Open { in_sight: true },
                Panel::Open { out_of_sight, .. } => PanelView::Open { in_sight: !out_of_sight },
            },
            captions_hidden: false,
        }
    }

    /// Whether the loop is to run quicker: the laser is on a page, or the launcher comes or goes.
    pub(super) fn wants_quick_ticks(&self) -> bool {
        self.pointer.is_some() || self.handles[0].is_some() && self.sight.fading()
    }

    pub(super) fn handle(&self, pane: Pane) -> Option<Handle> {
        self.handles[pane.index()]
    }

    /// Whether a page is there to be pointed at. SteamVR may answer for a hidden overlay too.
    pub(super) fn shows(&self, pane: Pane) -> bool {
        self.pictures[pane.index()].is_some()
            && match pane {
                Pane::Launcher => self.sight.alpha > 0.0,
                Pane::Panel => matches!(self.panel, Panel::Open { .. }),
            }
    }

    /// The size of what a page shows, in pixels.
    pub(super) fn size(&self, pane: Pane) -> (u32, u32) {
        self.pictures[pane.index()].as_ref().map_or((1, 1), |picture| (picture.width, picture.height))
    }

    fn push(&mut self, pane: Pane, input: PaneInput) {
        // Only where the laser is now matters, not each place on its way.
        if let (Some(last), PaneInput::Move { .. }) = (self.events.last_mut(), input)
            && last.pane == pane
            && matches!(last.input, PaneInput::Move { .. })
        {
            last.input = input;
            return;
        }
        if self.events.len() == EVENTS_KEPT {
            // Without the end of a press the page would hold it on: what it knows of one is given up.
            self.events.clear();
            self.events.extend(Pane::ALL.map(|pane| PaneEvent { pane, input: PaneInput::Leave }));
        }
        self.events.push(PaneEvent { pane, input });
    }

    /// The laser is on no page. A press that was held is given up.
    pub(super) fn leave(&mut self) {
        self.scrolled = None;
        if let Some(pointer) = self.pointer.take() {
            self.push(pointer.pane, PaneInput::Leave);
        }
    }

    /// The buttons are used for something else, or cannot be read: what is held now is no press
    /// on a page later.
    pub(super) fn forget_triggers(&mut self, hands: [Device; 2]) {
        self.triggers.extend(hands.map(|hand| (hand, true)));
    }

    /// Whether `hand` pressed its trigger since the last tick. `None`: it cannot be read.
    pub(super) fn trigger_pressed(&mut self, hand: Device, held: Option<bool>) -> bool {
        let before = self.triggers.insert(hand, held.unwrap_or(true)).unwrap_or(true);
        held == Some(true) && !before
    }

    /// The next time the panel shows what is true then, once the app has drawn it.
    fn close(&mut self) {
        self.panel = Panel::Closed;
        self.pictures[Pane::Panel.index()] = None;
    }

    /// The overlays are gone with the connection.
    pub(super) fn disconnected(&mut self) {
        self.leave();
        self.handles = [None; 2];
        self.sight = LauncherSight::default();
        self.close();
        self.triggers.clear();
        self.retry_at = None;
    }
}

fn view(state: &State) -> PaneView {
    PaneView { captions_hidden: state.captions_hidden, ..state.panes.view() }
}

impl Overlay {
    // ---- the app's side ----------------------------------------------------------------

    /// Offers the launcher and its panel, or takes them away. They show once SteamVR runs, the
    /// overlay was started and the app gave their pictures.
    pub fn set_panes(&self, on: bool) {
        let mut state = self.lock();
        if state.panes.on == on {
            return;
        }
        state.panes.on = on;
        if !on {
            self.drop_panes(&mut state);
            let told = state.panes.told;
            state.panes = Panes { told, gone: told.connected, ..Panes::default() };
        } else if state.initialized {
            self.make_panes(&mut state);
        }
        self.shared.panes_changed.notify_all();
    }

    /// Gives a page its picture. It stays until the next one.
    pub fn show_pane(&self, pane: Pane, picture: Picture) {
        let mut state = self.lock();
        if !state.panes.on || picture.width == 0 || picture.rgba.len() != picture.width as usize * picture.height as usize * 4 {
            return;
        }
        let picture = Arc::new(picture);
        state.panes.pictures[pane.index()] = Some(Arc::clone(&picture));
        if !state.initialized || state.panes.handle(pane).is_none() {
            return;
        }
        if self.upload_pane(&mut state, pane, &picture).is_err() {
            // A picture that SteamVR refused may have cost it the overlay: once more on a new one.
            let made = self.drop_pane(&mut state, pane).and_then(|()| self.make_pane(&mut state, pane));
            if let Err(error) = made {
                self.pane_failed(&mut state, &error);
                // One page without the other is no use. The loop asks for both again.
                self.drop_panes(&mut state);
                self.shared.panes_changed.notify_all();
            }
        }
    }

    /// Opens the panel before the eyes, also when it is open somewhere else.
    pub fn open_panel(&self) {
        let mut state = self.lock();
        if state.panes.handle(Pane::Panel).is_some() {
            if state.panes.pointer.is_some_and(|pointer| pointer.pane == Pane::Panel) {
                state.panes.leave();
            }
            state.panes.panel = Panel::Opening;
            self.shared.panes_changed.notify_all();
        }
    }

    pub fn close_panel(&self) {
        let mut state = self.lock();
        if state.panes.panel == Panel::Closed {
            return;
        }
        if state.panes.pointer.is_some_and(|pointer| pointer.pane == Pane::Panel) {
            state.panes.leave();
        }
        state.panes.close();
        // At once, not with the next tick: it is what the user just pressed.
        let _ = self.show_or_hide(&mut state, Pane::Panel);
        self.shared.panes_changed.notify_all();
    }

    /// What happened on the pages since the last call, in order, and how they stand. Waits until
    /// there is something new, at most `wait`.
    pub fn pane_events(&self, wait: Duration) -> (PaneView, Vec<PaneEvent>) {
        let deadline = Instant::now() + wait;
        let mut state = self.lock();
        loop {
            let mut view = view(&state);
            view.connected &= !state.panes.gone;
            let now = Instant::now();
            if !state.panes.events.is_empty() || view != state.panes.told || now >= deadline {
                (state.panes.told, state.panes.gone) = (view, false);
                return (view, std::mem::take(&mut state.panes.events));
            }
            state = self.shared.panes_changed.wait_timeout(state, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    // ---- the overlays ------------------------------------------------------------------

    /// Makes the pages' overlays, hidden, with the pictures they had.
    pub(super) fn make_panes(&self, state: &mut State) {
        if !state.panes.on {
            return;
        }
        for pane in Pane::ALL {
            if let Err(error) = self.make_pane(state, pane) {
                self.pane_failed(state, &error);
                self.drop_panes(state);
                return;
            }
        }
        self.shared.panes_changed.notify_all();
    }

    /// Makes the overlay of a page with the picture it had. When it fails, the caller drops both
    /// pages, also the one just made: without its picture it would stay empty, because the app
    /// gives a picture only when the page changes.
    fn make_pane(&self, state: &mut State, pane: Pane) -> Result<(), VrError> {
        let handle = self.create(state, pane.overlay_key())?;
        state.panes.handles[pane.index()] = Some(handle);
        let session = state.session.as_mut().expect("connected");
        session.set_sort_order(handle, pane.sort_order())?;
        session.set_width(handle, pane.width_m() as f32)?;
        match state.panes.pictures[pane.index()].clone() {
            Some(picture) => self.upload_pane(state, pane, &picture),
            None => Ok(()),
        }
    }

    /// As the captions do it: on Windows through a texture each overlay keeps, because
    /// `SetOverlayRaw` fails after some hundred pictures.
    fn upload_pane(&self, state: &mut State, pane: Pane, picture: &Picture) -> Result<(), VrError> {
        let (Some(handle), Some(session)) = (state.panes.handles[pane.index()], state.session.as_mut()) else { return Ok(()) };
        session.set_caption(handle, &picture.rgba, picture.width, picture.height)
    }

    fn drop_pane(&self, state: &mut State, pane: Pane) -> Result<(), VrError> {
        let Some(handle) = state.panes.handles[pane.index()].take() else { return Ok(()) };
        state.owned.retain(|owned| *owned != handle);
        state.submitted.remove(&handle);
        state.session.as_mut().map_or(Ok(()), |session| session.destroy_overlay(handle))
    }

    fn drop_panes(&self, state: &mut State) {
        for pane in Pane::ALL {
            let _ = self.drop_pane(state, pane);
        }
        state.panes.disconnected();
    }

    /// Logs what failed once, not in every tick.
    fn pane_failed(&self, state: &mut State, error: &VrError) {
        let text = error.to_string();
        if state.panes.error.as_ref() != Some(&text) {
            self.log(&format!("overlay: a page inside VR failed: {text}"));
            state.panes.error = Some(text);
        }
    }

    /// Shows a page or hides it, as [`Panes::shows`] says.
    fn show_or_hide(&self, state: &mut State, pane: Pane) -> Result<(), VrError> {
        let Some(handle) = state.panes.handles[pane.index()] else { return Ok(()) };
        if state.panes.shows(pane) {
            self.submit(state, handle, "visibility", "show".into(), |s| s.show(handle))
        } else {
            self.submit(state, handle, "visibility", "hide".into(), |s| s.hide(handle))
        }
    }

    // ---- the tick ----------------------------------------------------------------------

    /// The pages' part of a tick, before that of the controllers: where they hang and whether
    /// they show.
    pub(super) fn update_panes(&self, state: &mut State, pose_of: super::input::PoseOf, now: f64) {
        if state.panes.handles.iter().any(Option::is_none) {
            // Refused for the moment, such as while SteamVR is busy. The captions go on meanwhile.
            let retry_at = *state.panes.retry_at.get_or_insert(now + self.shared.options.steamvr_poll.as_secs_f64());
            if state.panes.on && now >= retry_at {
                self.make_panes(state);
            }
            return;
        }
        state.panes.retry_at = None;
        let before = view(state);
        let head = pose_of(Some(HMD));
        let result = self.update_launcher(state, pose_of, head.as_ref(), now).and_then(|()| self.update_panel(state, head.as_ref()));
        match result {
            Ok(()) => state.panes.error = None,
            Err(error) => self.pane_failed(state, &error),
        }
        if view(state) != before {
            self.shared.panes_changed.notify_all();
        }
    }

    fn update_launcher(&self, state: &mut State, pose_of: super::input::PoseOf, head: Option<&Mat4>, now: f64) -> Result<(), VrError> {
        let Some(handle) = state.panes.handles[Pane::Launcher.index()] else { return Ok(()) };
        let wrist = state.session.as_mut().map_or(INVALID_DEVICE, |s| s.hand(Hand::Left));
        let relative = launcher_pose();
        let world = pose_of(Some(wrist)).map(|hand| math::mul(&hand, &math::to_homogeneous(&relative)));
        if world.is_some() {
            self.set_transform(state, handle, Some(wrist), &relative)?;
        }
        let pointed = state.panes.pointer.is_some_and(|pointer| pointer.pane == Pane::Launcher);
        state.panes.sight.update(now, world.as_ref(), head, pointed);
        let alpha = state.panes.sight.alpha;
        self.submit(state, handle, "alpha", format!("{alpha}"), |s| s.set_alpha(handle, alpha as f32))?;
        self.show_or_hide(state, Pane::Launcher)
    }

    fn update_panel(&self, state: &mut State, head: Option<&Mat4>) -> Result<(), VrError> {
        let Some(handle) = state.panes.handles[Pane::Panel.index()] else { return Ok(()) };
        match (state.panes.panel, head) {
            (Panel::Opening, Some(head)) => state.panes.panel = Panel::Open { pose: pose::before_the_eyes(head), out_of_sight: false },
            (Panel::Open { pose, out_of_sight }, Some(head)) => {
                let out_of_sight = pose::is_out_of_sight(head, math::translation(&pose), out_of_sight);
                state.panes.panel = Panel::Open { pose, out_of_sight };
            }
            _ => {}
        }
        if let Panel::Open { pose, .. } = state.panes.panel {
            // SteamVR is told only once, and again for an overlay that took the place of a lost one.
            self.set_transform(state, handle, None, &math::to_mat34(&pose))?;
        }
        self.show_or_hide(state, Pane::Panel)
    }

    /// What the hands that point at a page do there. One hand has the page: the one that holds
    /// its trigger, or else the one that pressed last. Answers where it points.
    pub(super) fn point_at_panes(&self, state: &mut State, aims: &[Aim], now: f64) -> Option<(Vec3, Vec3)> {
        let panes = &mut state.panes;
        let events = panes.events.len();
        let had = panes.pointer;
        let of = |pointer: Pointer| aims.iter().find(move |aim| aim.hand == pointer.hand && aim.pane == pointer.pane);
        let aim = match had {
            Some(pointer) if pointer.pressed => of(pointer),
            _ => aims.iter().find(|aim| aim.pressed_now).or_else(|| had.and_then(of)).or_else(|| aims.first()),
        };
        let Some(&aim) = aim else {
            panes.leave();
            if panes.events.len() != events {
                self.shared.panes_changed.notify_all();
            }
            return None;
        };
        if had.is_some_and(|pointer| pointer.pane != aim.pane) {
            panes.leave();
        }
        let (x, y) = aim.place;
        let held = panes.pointer.is_some_and(|pointer| pointer.pressed);
        let ready = aim.pane != Pane::Launcher || panes.sight.interactive;
        let pressed = if held { aim.trigger } else { aim.pressed_now && ready };
        panes.push(aim.pane, match (held, pressed) {
            (false, true) => PaneInput::Down { x, y },
            (true, false) => PaneInput::Up { x, y },
            _ => PaneInput::Move { x, y },
        });
        let step = panes.scrolled.map_or(0.0, |at| (now - at).clamp(0.0, MAX_STEP_SEC));
        panes.scrolled = Some(now);
        let (across, along) = aim.stick;
        // The stick also turns and moves the user in the game: only a clear push up or down scrolls.
        if along.abs() >= SCROLL_DEADZONE && along.abs() >= 2.0 * across.abs() && step > 0.0 {
            panes.push(aim.pane, PaneInput::Scroll { x, y, by: -along * SCROLL_PER_SEC * step });
        }
        panes.pointer = Some(Pointer { pane: aim.pane, hand: aim.hand, pressed });
        self.shared.panes_changed.notify_all();
        Some(aim.hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_is_quick_while_a_page_is_pointed_at_or_the_launcher_comes_or_goes() {
        let mut panes = Panes { handles: [Some(1), Some(2)], ..Panes::default() };
        assert!(!panes.wants_quick_ticks());
        panes.sight.alpha = 0.5;
        assert!(panes.wants_quick_ticks());
        panes.handles = [None; 2];
        assert!(!panes.wants_quick_ticks(), "there is no launcher to fade");
        panes.pointer = Some(Pointer { pane: Pane::Panel, hand: 1, pressed: false });
        assert!(panes.wants_quick_ticks());
    }

    #[test]
    fn only_the_last_place_of_the_laser_is_kept() {
        let mut panes = Panes::default();
        let (from, to) = (PaneInput::Move { x: 0.1, y: 0.1 }, PaneInput::Move { x: 0.2, y: 0.2 });
        let down = PaneInput::Down { x: 0.2, y: 0.2 };
        for (pane, input) in [(Pane::Launcher, from), (Pane::Panel, from), (Pane::Panel, to), (Pane::Panel, down), (Pane::Panel, to)] {
            panes.push(pane, input);
        }
        let kept: Vec<_> = panes.events.iter().map(|event| (event.pane, event.input)).collect();
        assert_eq!(kept, [(Pane::Launcher, from), (Pane::Panel, to), (Pane::Panel, down), (Pane::Panel, to)]);
    }

    #[test]
    fn a_press_whose_end_the_app_did_not_come_for_in_time_is_given_up() {
        let (x, y) = (0.2, 0.2);
        let mut panes = Panes::default();
        // The app knows of the press. Its end is among what is too much to keep.
        panes.push(Pane::Panel, PaneInput::Up { x, y });
        for _ in 0..EVENTS_KEPT {
            panes.push(Pane::Panel, PaneInput::Move { x, y });
            panes.push(Pane::Panel, PaneInput::Scroll { x, y, by: 0.1 });
        }
        let kept: Vec<_> = panes.events.iter().map(|event| (event.pane, event.input)).collect();
        assert!(kept.len() <= EVENTS_KEPT);
        assert_eq!(kept[..2], [(Pane::Launcher, PaneInput::Leave), (Pane::Panel, PaneInput::Leave)]);
        assert_eq!(kept.last(), Some(&(Pane::Panel, PaneInput::Scroll { x, y, by: 0.1 })), "what it does now goes on");
    }
}
