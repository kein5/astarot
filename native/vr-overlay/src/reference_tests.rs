//! Replays what the Python overlay computed (`tests/vr_overlay_reference/reference.json`,
//! written by `dump_reference.py`) through the Rust port. Floats agree within 1e-9; integers
//! and booleans agree exactly.
use serde_json::Value;

use super::layout;
use super::math::{self, Mat34, Mat4, Tracker, Vec3};
use super::pose;
use super::timing;

const TOLERANCE: f64 = 1e-9;

fn reference() -> Value {
    serde_json::from_str(include_str!("../tests/vr_overlay_reference/reference.json")).unwrap()
}

fn cases<'a>(value: &'a Value, path: &[&str]) -> &'a Vec<Value> {
    let mut node = value;
    for key in path {
        node = &node[*key];
    }
    let list = node.as_array().unwrap_or_else(|| panic!("{path:?} is not a list"));
    assert!(!list.is_empty(), "{path:?} is empty");
    list
}

fn f(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| panic!("{value} is not a number"))
}

fn u(value: &Value) -> u32 {
    value.as_u64().unwrap() as u32
}

fn vec3(value: &Value) -> Vec3 {
    [f(&value[0]), f(&value[1]), f(&value[2])]
}

fn rows<const R: usize, const C: usize>(value: &Value) -> [[f64; C]; R] {
    std::array::from_fn(|r| std::array::from_fn(|c| f(&value[r][c])))
}

fn mat4(value: &Value) -> Mat4 {
    rows::<4, 4>(value)
}

fn mat34(value: &Value) -> Mat34 {
    rows::<3, 4>(value)
}

fn close(actual: f64, expected: f64, what: &str) {
    assert!((actual - expected).abs() <= TOLERANCE, "{what}: {actual} != {expected}");
}

fn close_all<'a>(actual: impl IntoIterator<Item = &'a f64>, expected: impl IntoIterator<Item = f64>, what: &str) {
    for (a, e) in actual.into_iter().zip(expected) {
        close(*a, e, what);
    }
}

fn flat(value: &Value) -> Vec<f64> {
    match value {
        Value::Array(items) => items.iter().flat_map(flat).collect(),
        other => vec![f(other)],
    }
}

fn close_matrix<const R: usize, const C: usize>(actual: &[[f64; C]; R], expected: &Value, what: &str) {
    let expected = flat(expected);
    assert_eq!(expected.len(), R * C, "{what}: shape");
    close_all(actual.iter().flatten(), expected, what);
}

#[test]
fn hit_pixels_match_python() {
    let data = reference();
    for case in cases(&data, &["layout", "uv_to_pixel"]) {
        let (x, y) = layout::uv_to_pixel(f(&case[0]), f(&case[1]), u(&case[2]), u(&case[3]));
        assert_eq!(serde_json::json!([x, y]), case[4], "{case}");
    }
}

#[test]
fn matrices_match_python() {
    let data = reference();
    for case in cases(&data, &["math", "euler"]) {
        close_matrix(&math::euler_to_rotation_matrix(vec3(&case["angles"])), &case["matrix"], "euler");
    }
    for name in ["HMD", "LeftHand", "RightHand"] {
        close_matrix(&Tracker::from_setting(name).base(), &data["math"]["bases"][name], name);
    }
    for case in cases(&data, &["math", "transform"]) {
        let position: [f64; 6] = std::array::from_fn(|index| f(&case["position"][index]));
        let tracker = Tracker::from_setting(case["tracker"].as_str().unwrap());
        close_matrix(&math::relative_pose(tracker, position), &case["relative"], "transform");
    }
    for case in cases(&data, &["math", "matrix_to_position"]) {
        let tracker = Tracker::from_setting(case["tracker"].as_str().unwrap());
        let position = math::matrix_to_position(&tracker.base(), &mat34(&case["relative"])).unwrap();
        close_all(&position, flat(&case["position"]), "matrix_to_position");
    }
}

#[test]
fn poses_match_python() {
    let data = reference();
    for case in cases(&data, &["pose", "laser_tilt"]) {
        close_matrix(&pose::laser_tilt(f(&case["degrees"])), &case["matrix"], "laser_tilt");
    }
    for case in cases(&data, &["pose", "pose_facing"]) {
        let up = (!case["up"].is_null()).then(|| vec3(&case["up"]));
        let facing = pose::pose_facing(vec3(&case["position"]), vec3(&case["target"]), up);
        close_matrix(&facing, &case["pose"], "pose_facing");
    }
    for case in cases(&data, &["pose", "pose_on_sphere"]) {
        let sphere = pose::pose_on_sphere(vec3(&case["point"]), &mat4(&case["head"]), f(&case["radius"]));
        close_matrix(&sphere, &case["pose"], "pose_on_sphere");
    }
    for case in cases(&data, &["pose", "sphere_radius"]) {
        close(pose::sphere_radius(f(&case[0]), f(&case[1]), f(&case[2])), f(&case[3]), "sphere_radius");
    }
    let stick = |value: &Value| (!value.is_null()).then(|| (f(&value[0]), f(&value[1])));
    for case in cases(&data, &["pose", "push_pull_distance"]) {
        let distance = pose::push_pull_distance(f(&case["distance"]), stick(&case["stick"]), f(&case["dt"]));
        close(distance, f(&case["result"]), "push_pull_distance");
    }
    for case in cases(&data, &["pose", "push_pull"]) {
        let moved = pose::push_pull(&mat4(&case["pose"]), stick(&case["stick"]), f(&case["dt"]));
        close_matrix(&moved, &case["result"], "push_pull");
    }
}

#[test]
fn fades_match_python() {
    let data = reference();
    for case in cases(&data, &["fade"]) {
        let ratio = timing::fade_ratio(f(&case["now"]), 100.0, f(&case["display"]), f(&case["fadeout"]));
        close(ratio, f(&case["ratio"]), "fade ratio");
        close(ratio * f(&case["opacity"]), f(&case["alpha"]), "fade alpha");
        assert_eq!(timing::subtitle_visible(f(&case["fadeout"]), ratio), case["visible"].as_bool().unwrap());
    }
}
