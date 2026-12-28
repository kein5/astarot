//! Where windows go in the room: the laser's tilt, windows that face the user and the motions
//! while a window is held.
//!
//! Poses are 4x4 world matrices whose rotation columns are the x, y and z axes. An overlay's
//! face is its +Z; a controller and the head look along their -Z.
use super::math::{self, Mat34, Mat4, Vec3};

/// While held, the stick moves a window this fraction of its distance per second.
pub const PUSH_PULL_SPEED: f64 = 1.0;
/// The stick also reaches VRChat, so only a clear vertical push moves the window.
pub const PUSH_PULL_DEADZONE: f64 = 0.5;
pub const PUSH_PULL_DISTANCE_RANGE_M: (f64, f64) = (0.25, 2.5);
/// Hand travel (m) that doubles or halves a window while the trigger is held.
pub const SCALE_DOUBLING_M: f64 = 0.15;
/// Travel past which the pointer shows plus or minus.
pub const SCALE_ICON_THRESHOLD_M: f64 = 0.01;
pub const WIDTH_RANGE_M: (f64, f64) = (0.05, 3.0);
/// Smoothing of a held window, applied only while the hand moves slowly.
pub const GRAB_SMOOTH_TAU_SEC: f64 = 0.06;
pub const GRAB_SMOOTH_MAX_SPEED_M: f64 = 0.3;
/// How far the laser points up from the controller tip.
pub const LASER_PITCH_UP_DEG: f64 = 12.0;
/// Where a page opens before the eyes: this far away, a little below them.
pub const OPEN_DISTANCE_M: f64 = 0.75;
pub const OPEN_BELOW_EYE_M: f64 = 0.1;
/// How far down and up it follows the gaze (up positive), so that a look at the wrist opens it
/// above the hands.
pub const OPEN_PITCH_RANGE_DEG: (f64, f64) = (-25.0, 20.0);
/// A page is out of sight past these (leaving, coming back), so that a head that sways at the
/// border does not change it again and again.
pub const OUT_OF_SIGHT_DEG: (f64, f64) = (60.0, 50.0);
pub const OUT_OF_SIGHT_DISTANCE_M: (f64, f64) = (3.0, 2.7);

/// Rotation about the tip's x axis that points the laser `degrees` up (`laserTilt`).
pub fn laser_tilt(degrees: f64) -> Mat4 {
    let angle = degrees.to_radians();
    let mut tilt = math::IDENTITY;
    tilt[1][1] = angle.cos();
    tilt[1][2] = -angle.sin();
    tilt[2][1] = angle.sin();
    tilt[2][2] = angle.cos();
    tilt
}

fn normalized_or_self(v: Vec3) -> Vec3 {
    let length = math::norm(v);
    math::scale(v, 1.0 / if length == 0.0 { 1.0 } else { length })
}

/// A pose at `position` whose face (+Z) turns to `target`, with `up` as its up (the world's up
/// when `None`, so it does not tilt) (`popupPoseFacing`).
pub fn pose_facing(position: Vec3, target: Vec3, up: Option<Vec3>) -> Mat4 {
    let z = normalized_or_self(math::sub(target, position));
    let up = up.unwrap_or([0.0, 1.0, 0.0]);
    let mut x = math::cross(up, z);
    if math::norm(x) < 1e-6 {
        // Project a nonparallel axis onto the plane facing the target.
        let seed = if z[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        x = math::sub(seed, math::scale(z, math::dot(seed, z)));
    }
    let x = math::scale(x, 1.0 / math::norm(x));
    let y = math::cross(z, x);
    let mut pose = math::IDENTITY;
    math::set_axis(&mut pose, 0, x);
    math::set_axis(&mut pose, 1, y);
    math::set_axis(&mut pose, 2, z);
    math::set_axis(&mut pose, 3, position);
    pose
}

/// At `position`, facing the head and upright for the person looking (`faceHead`).
pub fn face_head(position: Vec3, head: &Mat4) -> Mat4 {
    pose_facing(position, math::translation(head), Some(math::axis(head, 1)))
}

/// Before the eyes, its pitch kept in [`OPEN_PITCH_RANGE_DEG`], facing the head: where a page
/// opens.
pub fn before_the_eyes(head: &Mat4) -> Mat4 {
    let eyes = math::translation(head);
    let gaze = math::neg(math::axis(head, 2));
    let mut forward = [gaze[0], 0.0, gaze[2]];
    if math::norm(forward) < 1e-6 {
        // Straight up or down: the top of the head says which way the body faces.
        let up = math::scale(math::axis(head, 1), -gaze[1].signum());
        forward = [up[0], 0.0, up[2]];
    }
    let forward = normalized_or_self(forward);
    let (low, high) = OPEN_PITCH_RANGE_DEG;
    let pitch = gaze[1].clamp(-1.0, 1.0).asin().to_degrees().clamp(low, high).to_radians();
    let direction = math::add(math::scale(forward, pitch.cos()), [0.0, pitch.sin(), 0.0]);
    let ahead = math::add(eyes, math::scale(direction, OPEN_DISTANCE_M));
    pose_facing(math::sub(ahead, [0.0, OPEN_BELOW_EYE_M, 0.0]), eyes, None)
}

/// Whether something at `position` is away from where the head looks, or far from it. `was_out`
/// is what this said the last time.
pub fn is_out_of_sight(head: &Mat4, position: Vec3, was_out: bool) -> bool {
    let (leaving, back) = (OUT_OF_SIGHT_DEG, OUT_OF_SIGHT_DISTANCE_M);
    let (degrees, limit) = if was_out { (leaving.1, back.1) } else { (leaving.0, back.0) };
    let way = math::sub(position, math::translation(head));
    let distance = math::norm(way);
    if distance < 1e-6 {
        return false;
    }
    distance > limit || math::dot(math::scale(way, 1.0 / distance), math::neg(math::axis(head, 2))) < degrees.to_radians().cos()
}

/// Whether the face (+Z) of `page` turns to the head within `face_deg` and it is within
/// `gaze_deg` of the gaze. Controllers differ in their axes, so the page's own pose decides, not
/// the hand's.
pub fn is_looked_at(page: &Mat4, head: &Mat4, face_deg: f64, gaze_deg: f64) -> bool {
    let to_head = math::sub(math::translation(head), math::translation(page));
    let distance = math::norm(to_head);
    if distance < 1e-6 {
        return false;
    }
    let to_head = math::scale(to_head, 1.0 / distance);
    math::dot(math::axis(page, 2), to_head) >= face_deg.to_radians().cos()
        && math::dot(math::axis(head, 2), to_head) >= gaze_deg.to_radians().cos()
}

/// On the sphere of `radius` around the eyes, in the direction of `point`, facing the head
/// (`poseOnSphere`). A held window turns to the user rather than with the hand.
pub fn pose_on_sphere(point: Vec3, head: &Mat4, radius: f64) -> Mat4 {
    let head_pos = math::translation(head);
    let mut direction = math::sub(point, head_pos);
    let mut length = math::norm(direction);
    if length < 1e-6 {
        direction = math::neg(math::axis(head, 2));
        length = 1.0;
    }
    face_head(math::add(head_pos, math::scale(math::scale(direction, 1.0 / length), radius)), head)
}

/// The eye-to-window distance while held (`sphereRadius`). Reaching out or pulling in moves the
/// window by the same ratio. A window outside the range is not snapped into it on grab; it
/// only moves back towards the range.
pub fn sphere_radius(base: f64, hand_start: f64, hand_now: f64) -> f64 {
    let (low, high) = PUSH_PULL_DISTANCE_RANGE_M;
    (base * hand_now / hand_start.max(0.05)).max(low.min(base)).min(high.max(base))
}

/// The held window's distance after the stick's push (up, away) or pull (down)
/// (`pushPullDistance`). `stick` is the holding hand's (x, y); `None` when it is unknown. Only a
/// clearly vertical tilt counts, and outside the range the window only moves back towards it.
pub fn push_pull_distance(distance: f64, stick: Option<(f64, f64)>, dt: f64) -> f64 {
    let Some((x, y)) = stick else {
        return distance;
    };
    if y.abs() < PUSH_PULL_DEADZONE || y.abs() < 2.0 * x.abs() {
        return distance;
    }
    let (low, high) = PUSH_PULL_DISTANCE_RANGE_M;
    let moved = distance * (1.0 + y * PUSH_PULL_SPEED * dt);
    if y > 0.0 {
        moved.min(high.max(distance))
    } else {
        moved.max(low.min(distance))
    }
}

/// `hand_to_overlay` with its offset stretched by the stick (`pushPull`).
pub fn push_pull(hand_to_overlay: &Mat4, stick: Option<(f64, f64)>, dt: f64) -> Mat4 {
    let offset = math::translation(hand_to_overlay);
    let distance = math::norm(offset);
    if distance < 1e-6 {
        return *hand_to_overlay;
    }
    let mut result = *hand_to_overlay;
    math::set_axis(&mut result, 3, math::scale(math::scale(offset, 1.0 / distance), push_pull_distance(distance, stick, dt)));
    result
}

/// The pointer's mark while scaling a held window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaleIcon {
    Dot,
    Plus,
    Minus,
}

impl ScaleIcon {
    pub fn key(self) -> &'static str {
        match self {
            Self::Dot => "dot",
            Self::Plus => "plus",
            Self::Minus => "minus",
        }
    }
}

/// The width while the trigger is held on a held window: pushing the hand forward by
/// `SCALE_DOUBLING_M` doubles it (`updateGrabScale`). `pushed` is the hand's travel along its
/// forward at the start.
pub fn grab_scale(start_width: f64, pushed: f64) -> (f64, ScaleIcon) {
    let (low, high) = WIDTH_RANGE_M;
    let width = (start_width * 2f64.powf(pushed / SCALE_DOUBLING_M)).max(low).min(high);
    let icon = if pushed > SCALE_ICON_THRESHOLD_M {
        ScaleIcon::Plus
    } else if pushed < -SCALE_ICON_THRESHOLD_M {
        ScaleIcon::Minus
    } else {
        ScaleIcon::Dot
    };
    (width, icon)
}

/// Steadies a held window while the hand moves slowly, and follows at once when it moves
/// fast (`smoothGrab`). Works in the tracker's space, so a window on a hand does not lag.
#[derive(Clone, Debug, Default)]
pub struct GrabSmoother {
    smoothed: Option<Mat34>,
    previous_target: Option<Mat34>,
}

impl GrabSmoother {
    pub fn step(&mut self, target: &Mat34, dt: f64) -> Mat34 {
        let previous = self.smoothed;
        let previous_target = self.previous_target.replace(*target);
        let (Some(previous), Some(previous_target)) = (previous, previous_target) else {
            self.smoothed = Some(*target);
            return *target;
        };
        if dt <= 0.0 {
            self.smoothed = Some(*target);
            return *target;
        }
        // The speed is the hand's own motion; the smoothed position lags.
        let column = |m: &Mat34| [m[0][3], m[1][3], m[2][3]];
        let speed = math::norm(math::sub(column(target), column(&previous_target))) / dt;
        let alpha = if speed >= GRAB_SMOOTH_MAX_SPEED_M { 1.0 } else { 1.0 - (-dt / GRAB_SMOOTH_TAU_SEC).exp() };
        let mut smoothed = *target;
        for row in 0..3 {
            smoothed[row][3] = previous[row][3] + (target[row][3] - previous[row][3]) * alpha;
        }
        self.smoothed = Some(smoothed);
        smoothed
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_up_still_gives_an_orthonormal_frame() {
        for target in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [1.0, 2.0, 3.0]] {
            let pose = pose_facing([0.0; 3], target, Some(target));
            assert!(math::inverse(&pose).is_some());
            for i in 0..3 {
                let axis = math::axis(&pose, i);
                assert!((math::norm(axis) - 1.0).abs() < 1e-12);
                assert!(math::dot(axis, math::axis(&pose, (i + 1) % 3)).abs() < 1e-12);
            }
        }
    }

    fn head_at(position: Vec3) -> Mat4 {
        let mut head = math::IDENTITY;
        math::set_axis(&mut head, 3, position);
        head
    }

    #[test]
    fn a_window_faces_the_head() {
        let head = head_at([0.0, 1.6, 0.0]);
        let pose = face_head([0.3, 1.0, -0.2], &head);
        let to_head = math::sub(math::translation(&head), math::translation(&pose));
        assert!((math::dot(math::axis(&pose, 2), to_head) - math::norm(to_head)).abs() < 1e-9);
    }

    /// A head at eye height that looks `pitch` degrees up, towards -Z.
    fn looking(pitch: f64) -> Mat4 {
        let mut head = laser_tilt(pitch);
        math::set_axis(&mut head, 3, [0.0, 1.6, 0.0]);
        head
    }

    #[test]
    fn a_page_opens_upright_before_the_eyes_whatever_the_head_looks_at() {
        for pitch in [0.0, 15.0, -20.0, -60.0, -90.0, 80.0, 90.0] {
            let head = looking(pitch);
            let page = before_the_eyes(&head);
            let at = math::translation(&page);
            let way = math::sub(math::add(at, [0.0, OPEN_BELOW_EYE_M, 0.0]), [0.0, 1.6, 0.0]);
            assert!((math::norm(way) - OPEN_DISTANCE_M).abs() < 1e-9, "{pitch}: {at:?}");
            assert!(way[2] < 0.0 && way[0].abs() < 1e-9, "{pitch}: ahead of the body, {way:?}");
            let up = (way[1] / OPEN_DISTANCE_M).asin().to_degrees();
            assert!((up - pitch.clamp(OPEN_PITCH_RANGE_DEG.0, OPEN_PITCH_RANGE_DEG.1)).abs() < 1e-6, "{pitch}: {up}");
            assert!(math::axis(&page, 0)[1].abs() < 1e-9, "{pitch}: it does not lean");
            assert!(is_looked_at(&page, &before_the_eyes_look(at), 1.0, 1.0), "{pitch}: it faces the eyes");
        }
    }

    #[test]
    fn a_page_opens_ahead_of_the_body_under_a_gaze_straight_down() {
        // Exactly down: the gaze has no way ahead, and the top of the head has.
        let mut head = math::IDENTITY;
        math::set_axis(&mut head, 1, [0.0, 0.0, -1.0]);
        math::set_axis(&mut head, 2, [0.0, 1.0, 0.0]);
        assert!(math::translation(&before_the_eyes(&head))[2] < -0.1);
    }

    /// The head of [`looking`], turned to look at `at`.
    fn before_the_eyes_look(at: Vec3) -> Mat4 {
        let eyes = [0.0, 1.6, 0.0];
        pose_facing(eyes, math::sub(math::scale(eyes, 2.0), at), None)
    }

    #[test]
    fn a_page_out_of_sight_comes_back_only_when_clearly_in_sight() {
        let head = head_at([0.0; 3]);
        let at = |degrees: f64| [degrees.to_radians().sin(), 0.0, -degrees.to_radians().cos()];
        assert!(!is_out_of_sight(&head, at(55.0), false) && is_out_of_sight(&head, at(55.0), true));
        assert!(is_out_of_sight(&head, at(65.0), false) && !is_out_of_sight(&head, at(45.0), true));
        // The angle alone counts, not how near it is.
        assert!(!is_out_of_sight(&head, math::scale(at(55.0), 0.5), false) && is_out_of_sight(&head, math::scale(at(65.0), 2.0), false));
        assert!(is_out_of_sight(&head, [0.0, 0.0, -3.1], false));
        assert!(is_out_of_sight(&head, [0.0, 0.0, -2.8], true) && !is_out_of_sight(&head, [0.0, 0.0, -2.8], false));
    }

    #[test]
    fn stick_moves_only_on_a_clear_vertical_push() {
        assert_eq!(push_pull_distance(1.0, Some((0.4, 0.6)), 0.1), 1.0);
        assert!(push_pull_distance(1.0, Some((0.0, 1.0)), 0.1) > 1.0);
        assert_eq!(push_pull_distance(3.0, Some((0.0, 1.0)), 0.1), 3.0);
        assert_eq!(push_pull_distance(1.0, None, 0.1), 1.0);
    }

    #[test]
    fn smoothing_follows_fast_motion() {
        let mut smoother = GrabSmoother::default();
        let mut target = math::to_mat34(&math::IDENTITY);
        smoother.step(&target, 0.016);
        target[0][3] = 0.1; // 6 m/s
        assert_eq!(smoother.step(&target, 0.016)[0][3], 0.1);
        target[0][3] = 0.1001;
        assert!(smoother.step(&target, 0.016)[0][3] < 0.1001);
    }
}
