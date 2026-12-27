//! The controllers on the overlays ([`overlay.py`]'s `updateGrab` and its helpers).
//!
//! Each tick, on the overlay thread:
//! - The laser leaves each controller's tip (`tipOffset`), tilted 12 degrees up. SteamVR finds
//!   what it hits (`ComputeOverlayIntersection`); pages take ordinary pointing and trigger presses. A grip
//!   picks the nearest visible surface. Transparent parts of subtitles do not count.
//! - Pressing the grip on a window grabs it; it follows the hand and turns to the eyes, the stick
//!   pushes it away or pulls it in, the trigger held with the grip scales it. Letting go saves
//!   where it is ([`Event::Position`](super::Event::Position)). A window on a hand cannot be
//!   grabbed with that hand.
//! - On a page of the app ([`super::panes`]) the trigger presses what the laser is on. A page is
//!   not grabbed, and covers the windows behind it.
//!
//! Nothing here logs user text; the log lines name hands, windows and states.
//!
//! [`overlay.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py

use super::{Overlay, State, Surface};
use crate::layout;
use crate::math::{self, Mat34, Mat4, Tracker, Vec3};
use crate::panes::{Pane, place_on};
use crate::pose::{self, GrabSmoother, ScaleIcon};
use crate::runtime::{ControllerState, Device, HMD, Hand, Handle, INVALID_DEVICE, Intersection, VrError};
use crate::timing;
use std::collections::HashMap;

const POINTER_WIDTH_M: f64 = 0.0075;
/// The pointer grows to this on a grab, to say it took.
const GRAB_POP_SCALE: f64 = 1.8;
const GRAB_POP_SEC: f64 = 0.12;
/// A subtitle is hit where it has ink within this radius (px).
const HIT_MARGIN_PX: i64 = 12;
/// When the tip is not known, it is asked again after this.
const TIP_RETRY_SEC: f64 = 5.0;
const COLOR_NORMAL: [f32; 3] = [1.0, 1.0, 1.0];
/// VRCT's primary colours (`--primary_300_color`, `--primary_100_color`).
const COLOR_POINTER: [f32; 3] = [0x61 as f32 / 255.0, 0xB4 as f32 / 255.0, 0xA7 as f32 / 255.0];
const COLOR_GRABBING: [f32; 3] = [0xB7 as f32 / 255.0, 0xDE as f32 / 255.0, 0xD8 as f32 / 255.0];
const POINTER_ICONS: [ScaleIcon; 3] = [ScaleIcon::Dot, ScaleIcon::Plus, ScaleIcon::Minus];

/// Holding the trigger with the grip: the window stays and the hand's push scales it.
pub(super) struct GrabScale {
    start: Vec3,
    forward: Vec3,
    width: f64,
    overlay: Mat4,
}

/// A held window (`grabbing` and the `grab_*` fields).
pub(super) struct Grab {
    pub(super) surface: Surface,
    hand: Device,
    hand_to_overlay: Mat4,
    started: f64,
    prev_time: f64,
    smoother: GrabSmoother,
    /// The eye distance of a window in the play space or on the head (it moves on a sphere).
    radius: Option<f64>,
    /// The eye-to-hand distance when grabbed: reaching out moves the window by the same ratio.
    hand_distance: f64,
    last_relative: Option<Mat34>,
    scale: Option<GrabScale>,
}

#[derive(Default)]
pub(super) struct Interaction {
    pub(super) grabbing: Option<Grab>,
    /// The grip of each hand last tick: only a fresh press grabs (not one held while the laser
    /// slides onto a window, as when holding something in VRChat).
    grip_prev: HashMap<Device, bool>,
    pointer_handles: Vec<(ScaleIcon, Handle)>,
    tip_offsets: HashMap<Device, (Mat4, Option<f64>)>,
    /// The subtitles' last pictures' alpha, for what can be pointed at.
    images: [Option<(u32, u32, Vec<u8>)>; 2],
    /// (grip, what is hit) per hand, logged when it changes.
    debug: HashMap<Device, (bool, Option<Target>)>,
    error: Option<String>,
}

/// What a laser is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Log(Surface),
    Page(Pane),
}

impl Target {
    fn key(self) -> &'static str {
        match self {
            Self::Log(surface) => surface.key(),
            Self::Page(pane) => pane.overlay_key(),
        }
    }
}

/// A hand whose laser is on a page of the app.
#[derive(Clone, Copy, Debug)]
pub(super) struct Aim {
    pub(super) hand: Device,
    pub(super) pane: Pane,
    /// Where on the page, as [`PaneInput`](crate::panes::PaneInput) has it.
    pub(super) place: (f64, f64),
    pub(super) trigger: bool,
    pub(super) pressed_now: bool,
    pub(super) stick: (f64, f64),
    /// The same place in the room, and the way the page faces.
    pub(super) hit: (Vec3, Vec3),
}

/// Keeps a subtitle's alpha for the laser (`self.images`).
pub(super) fn remember_image(state: &mut State, surface: Surface, rgba: &[u8], width: u32, height: u32) {
    let alpha = rgba.chunks_exact(4).map(|p| p[3]).collect();
    state.input.images[surface.index()] = Some((width, height, alpha));
}

pub(super) fn forget_image(state: &mut State, surface: Surface) {
    state.input.images[surface.index()] = None;
}

/// The pointer's marks: white, tinted by the overlay's colour (`createPointerImages`).
fn pointer_image(icon: ScaleIcon) -> Vec<u8> {
    let mut rgba = vec![0u8; 64 * 64 * 4];
    let (center, outer, inner) = (31.5f64, 27.5f64, 22.5f64);
    for y in 0..64i64 {
        for x in 0..64i64 {
            let distance = ((x as f64 - center).powi(2) + (y as f64 - center).powi(2)).sqrt();
            let pixel = if distance > outer {
                continue;
            } else if distance > inner {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            };
            let horizontal = (18..=46).contains(&x) && (29..=35).contains(&y);
            let vertical = (18..=46).contains(&y) && (29..=35).contains(&x);
            let line = match icon {
                ScaleIcon::Dot => false,
                ScaleIcon::Minus => horizontal,
                ScaleIcon::Plus => horizontal || vertical,
            };
            let at = ((y * 64 + x) * 4) as usize;
            rgba[at..at + 4].copy_from_slice(if line { &[0, 0, 0, 255] } else { &pixel });
        }
    }
    rgba
}

pub(super) type PoseOf<'a> = &'a dyn Fn(Option<Device>) -> Option<Mat4>;

impl Overlay {
    // ---- the overlays the controllers use ---------------------------------------------

    /// The pointer's three marks, each its own overlay (changing one picture again and again
    /// with `setOverlayRaw` failed after about 190 times).
    pub(super) fn make_pointers(&self, state: &mut State) -> Result<(), VrError> {
        for icon in POINTER_ICONS {
            let handle = self.create(state, &format!("ASTAROT_pointer_{}", icon.key()))?;
            let session = state.session.as_mut().expect("connected");
            session.set_sort_order(handle, 100)?;
            session.set_raw(handle, &pointer_image(icon), 64, 64)?;
            state.input.pointer_handles.push((icon, handle));
        }
        Ok(())
    }

    /// The pointer where the laser hits, or hidden (`showPointer`).
    fn show_pointer(&self, state: &mut State, hit: Option<(Vec3, Vec3)>, color: [f32; 3], scale: f64, icon: ScaleIcon) {
        let handles = state.input.pointer_handles.clone();
        for (other, handle) in &handles {
            if *other != icon || hit.is_none() {
                let handle = *handle;
                let _ = self.submit(state, handle, "visibility", "hide".into(), |s| s.hide(handle));
            }
        }
        let (Some((point, normal)), Some(&(_, handle))) = (hit, handles.iter().find(|(i, _)| *i == icon)) else { return };
        let point = math::add(point, math::scale(normal, 0.002));
        let up = if normal[1].abs() < 0.99 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
        let x_axis = math::cross(up, normal);
        let x_axis = math::scale(x_axis, 1.0 / math::norm(x_axis));
        let y_axis = math::cross(normal, x_axis);
        let mut pose = math::IDENTITY;
        math::set_axis(&mut pose, 0, x_axis);
        math::set_axis(&mut pose, 1, y_axis);
        math::set_axis(&mut pose, 2, normal);
        math::set_axis(&mut pose, 3, point);
        let width = POINTER_WIDTH_M * if icon == ScaleIcon::Dot { 1.0 } else { 2.0 } * scale;
        let _ = (|| -> Result<(), VrError> {
            self.set_transform(state, handle, None, &math::to_mat34(&pose))?;
            self.submit(state, handle, "color", format!("{color:?}"), |s| s.set_color(handle, color))?;
            self.submit(state, handle, "width", format!("{width}"), |s| s.set_width(handle, width as f32))?;
            self.submit(state, handle, "visibility", "show".into(), |s| s.show(handle))
        })();
    }

    /// Tints the held window; `None` gives every window its colour back (`setHighlight`).
    fn set_highlight(&self, state: &mut State, surface: Option<Surface>) {
        for each in Surface::ALL {
            let Some(&handle) = state.handles.get(&each) else { continue };
            let color = if Some(each) == surface { COLOR_GRABBING } else { COLOR_NORMAL };
            let _ = self.submit(state, handle, "color", format!("{color:?}"), |s| s.set_color(handle, color));
        }
    }

    // ---- what the laser hits ---------------------------------------------------------

    /// The controller's tip as seen from its body (`tipOffset`): the laser leaves the tip, which
    /// on some controllers points well below the body's forward.
    fn tip_offset(&self, state: &mut State, hand: Device, now: f64) -> Mat4 {
        if let Some((offset, retry)) = state.input.tip_offsets.get(&hand)
            && retry.is_none_or(|at| now < at)
        {
            return *offset;
        }
        let first = !state.input.tip_offsets.contains_key(&hand);
        let found = state.session.as_mut().and_then(|s| s.tip_offset(hand));
        let entry = match found {
            Some(offset) => (offset, None),
            None => (math::IDENTITY, Some(now + TIP_RETRY_SEC)),
        };
        if first && entry.1.is_some() {
            self.log(&format!("overlay: the tip of controller {hand} is not known; its laser leaves the body"));
        }
        state.input.tip_offsets.insert(hand, entry);
        entry.0
    }

    /// Where the laser leaves (`rayOf`); a held window follows this pose too.
    fn ray_of(&self, state: &mut State, pose_of: PoseOf, hand: Device, now: f64) -> Option<Mat4> {
        let body = pose_of(Some(hand))?;
        let tip = self.tip_offset(state, hand, now);
        Some(math::mul(&math::mul(&body, &tip), &pose::laser_tilt(pose::LASER_PITCH_UP_DEG)))
    }

    fn intersect_handle(state: &mut State, handle: Handle, ray: &Mat4) -> Option<Intersection> {
        let direction = math::neg(math::axis(ray, 2));
        state.session.as_mut()?.intersect(handle, math::translation(ray), direction)
    }

    /// Whether a subtitle has ink near the hit (`hasContentAt`).
    fn has_content_at(input: &Interaction, surface: Surface, (u, v): (f64, f64)) -> bool {
        let Some((width, height, alpha)) = &input.images[surface.index()] else { return true };
        if *width == 0 || *height == 0 {
            return false;
        }
        let (x, y) = layout::uv_to_pixel(u, v, *width, *height);
        let (w, h) = (i64::from(*width), i64::from(*height));
        for py in (y - HIT_MARGIN_PX).max(0)..=(y + HIT_MARGIN_PX).min(h - 1) {
            for px in (x - HIT_MARGIN_PX).max(0)..=(x + HIT_MARGIN_PX).min(w - 1) {
                if alpha[(py * w + px) as usize] > 0 {
                    return true;
                }
            }
        }
        false
    }

    fn is_visible(state: &State, surface: Surface) -> bool {
        let settings = &state.settings[surface.index()];
        settings.opacity > 0.0 && timing::subtitle_visible(settings.fadeout_duration, state.fade[surface.index()])
    }

    /// The nearest window or page the hand can point at. One fixed to that hand cannot take its
    /// input, and should not block another one behind it.
    fn pointing_overlay(&self, state: &mut State, ray: &Mat4, hand: Device, grip: bool) -> Option<(Target, Intersection)> {
        let mut best: Option<(Target, Intersection)> = None;
        for surface in Surface::ALL {
            if state.captions_hidden || !Self::is_visible(state, surface) {
                continue;
            }
            let tracker = state.settings[surface.index()].tracker.clone();
            if Self::tracker(state, &tracker).1 == Some(hand) {
                continue;
            }
            let Some(&handle) = state.handles.get(&surface) else { continue };
            let Some(hit) = Self::intersect_handle(state, handle, ray) else { continue };
            if !Self::has_content_at(&state.input, surface, hit.uv) {
                continue;
            }
            if best.as_ref().is_none_or(|(_, b)| hit.distance < b.distance) {
                best = Some((Target::Log(surface), hit));
            }
        }
        for pane in Pane::ALL {
            let Some(handle) = state.panes.handle(pane).filter(|_| state.panes.shows(pane)) else { continue };
            if pane == Pane::Launcher && Self::tracker(state, "LeftHand") == (Tracker::LeftHand, Some(hand)) {
                continue;
            }
            let Some(hit) = Self::intersect_handle(state, handle, ray) else { continue };
            // A caption can be moved with the grip, but has no buttons. Keep hover,
            // scrolling and trigger presses on the same page, even through visible ink.
            if best.as_ref().is_none_or(|(target, b)| (!grip && matches!(target, Target::Log(_))) || hit.distance < b.distance) {
                best = Some((Target::Page(pane), hit));
            }
        }
        best
    }

    /// Lifts a faded subtitle back (`wakeOverlay`).
    pub(super) fn wake(&self, state: &mut State, surface: Surface) {
        let index = surface.index();
        state.last_update[index] = std::time::Instant::now();
        state.fade[index] = 1.0;
        let opacity = state.settings[index].opacity;
        let _ = self.set_alpha(state, surface, opacity);
    }

    // ---- the tick ---------------------------------------------------------------------------

    fn controller(state: &mut State, cache: &mut HashMap<Device, Option<ControllerState>>, device: Device) -> Option<ControllerState> {
        *cache.entry(device).or_insert_with(|| state.session.as_mut().and_then(|s| s.controller_state(device)))
    }

    /// An error in the controller handling ends what it was doing, once logged (`onGrabError`).
    pub(super) fn on_input_error(&self, state: &mut State, error: &VrError) {
        state.input.grabbing = None;
        self.set_highlight(state, None);
        self.show_pointer(state, None, COLOR_NORMAL, 1.0, ScaleIcon::Dot);
        let text = error.to_string();
        if state.input.error.as_ref() != Some(&text) {
            self.log(&format!("overlay: the controllers' handling failed: {text}"));
            state.input.error = Some(text);
        }
    }

    /// The controllers' part of a tick (`updateGrab` after the windows).
    pub(super) fn update_input(&self, state: &mut State, pose_of: PoseOf, now: f64) -> Result<(), VrError> {
        let mut controllers: HashMap<Device, Option<ControllerState>> = HashMap::new();
        if state.input.grabbing.is_some() {
            // The trigger scales the held window: it is no press on a page, also once let go of.
            let hands = [Hand::Left, Hand::Right].map(|side| state.session.as_mut().map_or(INVALID_DEVICE, |s| s.hand(side)));
            state.panes.leave();
            state.panes.forget_triggers(hands);
            return self.update_grab(state, pose_of, now, &mut controllers);
        }
        self.update_pointing(state, pose_of, now, &mut controllers)
    }

    fn update_grab(&self, state: &mut State, pose_of: PoseOf, now: f64, controllers: &mut HashMap<Device, Option<ControllerState>>) -> Result<(), VrError> {
        let (surface, hand) = {
            let grab = state.input.grabbing.as_ref().expect("grabbing");
            (grab.surface, grab.hand)
        };
        let ray = self.ray_of(state, pose_of, hand, now);
        let name = state.settings[surface.index()].tracker.clone();
        let (_, tracker) = Self::tracker(state, &name);
        let tracker_pose = pose_of(tracker);
        let (Some(hand_pose), Some(tracker_pose)) = (ray, tracker_pose) else {
            // Tracking lost (asleep, switched off): letting go cannot be seen either, so the
            // window stays where it was last shown.
            let grab = state.input.grabbing.take().expect("grabbing");
            self.set_highlight(state, None);
            self.show_pointer(state, None, COLOR_NORMAL, 1.0, ScaleIcon::Dot);
            self.log(&format!("overlay: controller {hand} lost; the {} stays where it was", surface.key()));
            if let Some(relative) = grab.last_relative {
                self.commit_position(state, surface, &relative);
            }
            return Ok(());
        };
        let Some(tracker_inverse) = math::inverse(&tracker_pose) else { return Ok(()) };
        let controller = Self::controller(state, controllers, hand);
        let grip = controller.is_some_and(|c| c.grip());
        let trigger = controller.is_some_and(|c| c.trigger());
        state.input.grip_prev.insert(hand, grip);
        let stick = controller.map(|c| c.axis);
        let head = pose_of(Some(HMD));
        if grip && trigger {
            return self.update_grab_scale(state, surface, &hand_pose, &tracker_pose, tracker, now);
        }
        let grab = state.input.grabbing.as_mut().expect("grabbing");
        if let Some(scale) = grab.scale.take() {
            // Scaling ended: hold the window from where the hand is now.
            if let Some(inverse) = math::inverse(&hand_pose) {
                grab.hand_to_overlay = math::mul(&inverse, &scale.overlay);
            }
            if grab.radius.is_some()
                && let Some(head) = head
            {
                grab.radius = Some(math::norm(math::sub(math::translation(&scale.overlay), math::translation(&head))));
                grab.hand_distance = math::norm(math::sub(math::translation(&hand_pose), math::translation(&head)));
            }
            self.show_pointer(state, None, COLOR_NORMAL, 1.0, ScaleIcon::Dot);
        }
        let grab = state.input.grabbing.as_mut().expect("grabbing");
        // A pause in the loop must not make it jump.
        let dt = (now - grab.prev_time).clamp(0.0, 0.1);
        grab.prev_time = now;
        let on_sphere = grab.radius.is_some() && head.is_some();
        // The head lost for a moment: it cannot be placed on the sphere, so it stays.
        let lost_head = grab.radius.is_some() && head.is_none() && grab.last_relative.is_some();
        if grip && on_sphere {
            grab.radius = grab.radius.map(|r| pose::push_pull_distance(r, stick, dt));
        } else if grip && !lost_head {
            grab.hand_to_overlay = pose::push_pull(&grab.hand_to_overlay, stick, dt);
        }
        let relative = if lost_head {
            grab.last_relative.expect("checked")
        } else {
            let mut world = math::mul(&hand_pose, &grab.hand_to_overlay);
            if let (true, Some(head)) = (on_sphere, head) {
                let hand_distance = math::norm(math::sub(math::translation(&hand_pose), math::translation(&head)));
                let radius = pose::sphere_radius(grab.radius.expect("on the sphere"), grab.hand_distance, hand_distance);
                world = pose::pose_on_sphere(math::translation(&world), &head, radius);
            }
            let mut relative = grab.smoother.step(&math::to_mat34(&math::mul(&tracker_inverse, &world)), dt);
            if let (true, Some(head)) = (on_sphere, head) {
                // Smoothed and a little behind, it still faces the head.
                let smoothed = math::translation(&math::mul(&tracker_pose, &math::to_homogeneous(&relative)));
                relative = math::to_mat34(&math::mul(&tracker_inverse, &pose::face_head(smoothed, &head)));
            }
            relative
        };
        grab.last_relative = Some(relative);
        let started = grab.started;
        let handle = state.handles[&surface];
        if grip {
            self.set_transform(state, handle, tracker, &relative)?;
            self.wake(state, surface); // No fade while held.
            let pop = ((now - started) / GRAB_POP_SEC).min(1.0);
            let hit = Self::intersect_handle(state, handle, &hand_pose).map(|h| (h.point, h.normal));
            self.show_pointer(state, hit, COLOR_POINTER, 1.0 + (GRAB_POP_SCALE - 1.0) * pop, ScaleIcon::Dot);
        } else {
            state.input.grabbing = None;
            self.set_highlight(state, None);
            self.show_pointer(state, None, COLOR_NORMAL, 1.0, ScaleIcon::Dot);
            // Where it was smoothed to, so it does not jump on release.
            self.set_transform(state, handle, tracker, &relative)?;
            self.log(&format!("overlay: let go of the {}", surface.key()));
            self.commit_position(state, surface, &relative);
        }
        Ok(())
    }

    /// Held with the trigger: the window stays and the hand's push scales it (`updateGrabScale`).
    fn update_grab_scale(&self, state: &mut State, surface: Surface, hand_pose: &Mat4, tracker_pose: &Mat4, tracker: Option<Device>, now: f64) -> Result<(), VrError> {
        let index = surface.index();
        let ui_scaling = state.settings[index].ui_scaling;
        let grab = state.input.grabbing.as_mut().expect("grabbing");
        grab.prev_time = now;
        grab.smoother.reset();
        if grab.scale.is_none() {
            let Some(last) = grab.last_relative else { return Ok(()) };
            grab.scale = Some(GrabScale {
                start: math::translation(hand_pose),
                forward: math::neg(math::axis(hand_pose, 2)),
                width: ui_scaling,
                overlay: math::mul(tracker_pose, &math::to_homogeneous(&last)),
            });
        }
        let scale = grab.scale.as_ref().expect("made above");
        let pushed = math::dot(math::sub(math::translation(hand_pose), scale.start), scale.forward);
        let (width, icon) = pose::grab_scale(scale.width, pushed);
        let Some(inverse) = math::inverse(tracker_pose) else { return Ok(()) };
        let relative = math::to_mat34(&math::mul(&inverse, &scale.overlay));
        grab.last_relative = Some(relative);
        state.settings[index].ui_scaling = width;
        self.apply_width(state, surface)?;
        let handle = state.handles[&surface];
        self.set_transform(state, handle, tracker, &relative)?;
        self.wake(state, surface);
        let hit = Self::intersect_handle(state, handle, hand_pose).map(|h| (h.point, h.normal));
        self.show_pointer(state, hit, COLOR_POINTER, 1.0, icon);
        Ok(())
    }

    /// Nothing held: each hand points or grabs (`updateGrab`'s last part).
    fn update_pointing(&self, state: &mut State, pose_of: PoseOf, now: f64, controllers: &mut HashMap<Device, Option<ControllerState>>) -> Result<(), VrError> {
        let mut pointer: Option<(Vec3, Vec3)> = None;
        let mut aims = Vec::new();
        for side in [Hand::Left, Hand::Right] {
            let hand = state.session.as_mut().map_or(INVALID_DEVICE, |s| s.hand(side));
            let ray = if hand == INVALID_DEVICE { None } else { self.ray_of(state, pose_of, hand, now) };
            let controller = if ray.is_some() { Self::controller(state, controllers, hand) } else { None };
            let grip = ray.is_some() && controller.is_some_and(|c| c.grip());
            let found = ray.as_ref().and_then(|ray| self.pointing_overlay(state, ray, hand, grip));
            let target = found.map(|(target, _)| target);
            let pressed_now = state.panes.trigger_pressed(hand, controller.map(|c| c.trigger()));
            let debug = (grip, target);
            if state.input.debug.get(&hand) != Some(&debug) {
                state.input.debug.insert(hand, debug);
                self.log(&format!("overlay grab: hand {hand} grip {grip} hit {}", target.map_or("none", Target::key)));
            }
            let grip_prev = state.input.grip_prev.get(&hand).copied().unwrap_or(false);
            let grip_pressed_now = grip && !grip_prev;
            state.input.grip_prev.insert(hand, grip);
            let Some((target, hit)) = found else { continue };
            let surface = match target {
                Target::Log(surface) => surface,
                Target::Page(pane) => {
                    // Buttons that cannot be read are not let go of: the hand has left the page.
                    if let Some(controller) = controller {
                        let (width, height) = state.panes.size(pane);
                        aims.push(Aim {
                            hand,
                            pane,
                            place: place_on(hit.uv, width, height),
                            trigger: controller.trigger(),
                            pressed_now,
                            stick: controller.axis,
                            hit: (hit.point, hit.normal),
                        });
                    }
                    continue;
                }
            };
            if !grip_pressed_now {
                if !grip {
                    pointer.get_or_insert((hit.point, hit.normal));
                }
                continue;
            }
            let Some(overlay_pose) = Self::world_pose(state, surface, pose_of) else { continue };
            let (Some(hand_pose), Some(inverse)) = (ray, ray.as_ref().and_then(math::inverse)) else { continue };
            self.wake(state, surface); // Keep a partly faded caption visible while held.
            let head = pose_of(Some(HMD));
            let name = state.settings[surface.index()].tracker.clone();
            let on_sphere = matches!(name.as_str(), "Playspace" | "HMD") && head.is_some();
            let eyes = |p: &Mat4| head.map_or(0.0, |head| math::norm(math::sub(math::translation(p), math::translation(&head))));
            state.input.grabbing = Some(Grab {
                surface,
                hand,
                hand_to_overlay: math::mul(&inverse, &overlay_pose),
                started: now,
                prev_time: now,
                smoother: GrabSmoother::default(),
                radius: on_sphere.then(|| eyes(&overlay_pose)),
                hand_distance: if on_sphere { eyes(&hand_pose) } else { 1.0 },
                last_relative: None,
                scale: None,
            });
            self.log(&format!("overlay: controller {hand} grabbed the {}", surface.key()));
            self.show_pointer(state, Some((hit.point, hit.normal)), COLOR_POINTER, 1.0, ScaleIcon::Dot);
            self.set_highlight(state, Some(surface));
            state.panes.leave();
            return Ok(());
        }
        // The hand that has a page has the pointer's one mark too.
        let pointer = self.point_at_panes(state, &aims, now).or(pointer);
        self.show_pointer(state, pointer, if pointer.is_some() { COLOR_POINTER } else { COLOR_NORMAL }, 1.0, ScaleIcon::Dot);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_subtitles_have_no_pixel_to_hit() {
        let mut input = Interaction::default();
        let surface = Surface::Small;
        let hit = (0.5, 0.5);
        assert!(Overlay::has_content_at(&input, surface, hit), "no image recorded yet");
        for (width, height) in [(0, 1), (1, 0), (0, 0)] {
            input.images[surface.index()] = Some((width, height, vec![]));
            assert!(!Overlay::has_content_at(&input, surface, hit));
        }
        input.images[surface.index()] = Some((1, 1, vec![255]));
        assert!(Overlay::has_content_at(&input, surface, hit));
    }

    #[test]
    fn the_pointer_marks_differ_only_by_their_lines() {
        let (dot, plus, minus) = (pointer_image(ScaleIcon::Dot), pointer_image(ScaleIcon::Plus), pointer_image(ScaleIcon::Minus));
        let at = |image: &[u8], x: usize, y: usize| image[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4].to_vec();
        assert_eq!(at(&dot, 32, 32), [255, 255, 255, 255]);
        assert_eq!(at(&minus, 32, 32), [0, 0, 0, 255]);
        assert_eq!(at(&minus, 32, 22), [255, 255, 255, 255], "no vertical line");
        assert_eq!(at(&plus, 32, 22), [0, 0, 0, 255]);
        assert_eq!(at(&dot, 0, 0), [0, 0, 0, 0], "transparent outside the circle");
    }
}
