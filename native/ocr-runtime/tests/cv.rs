//! Small cases of the OpenCV and pyclipper reimplementations that the recorded cases
//! (`cv_conformance.rs`) do not have. The expected values are what cv2 4.10.0.84 and pyclipper
//! 1.4.0 returned for the same inputs.

use astarot_ocr_runtime::cv::{self, geometry, warp, Interpolation};
use astarot_ocr_runtime::unclip::offset_round;

#[test]
fn an_exact_reduction_by_three_averages_each_block() {
    // Each output pixel is the mean of a 3×3 block, rounded: 37 / 9 and 631 / 9.
    let grey = [0, 1, 2, 30, 40, 50, 3, 4, 5, 60, 70, 80, 6, 7, 9, 90, 100, 111];
    assert_eq!(cv::resize(&grey, 6, 3, 1, 2, 1, Interpolation::Area), [4, 70]);
    let bgr: Vec<u8> = grey.iter().flat_map(|&v| [v, 255 - v, v / 2]).collect();
    assert_eq!(cv::resize(&bgr, 6, 3, 3, 2, 1, Interpolation::Area), [4, 251, 2, 70, 185, 35]);
}

#[test]
fn the_masked_mean_counts_only_masked_pixels_and_is_zero_without_any() {
    let values = [0.5, 0.25, 1.0, 2.0];
    assert_eq!(cv::mean_masked(&values, &[1, 0, 1, 1]), 1.1666666666666665);
    assert_eq!(cv::mean_masked(&values, &[0, 0, 0, 0]), 0.0);
}

#[test]
fn cv_round_rounds_half_to_even_and_saturates() {
    assert_eq!([cv::cv_round_f64(2.5), cv::cv_round_f64(3.5), cv::cv_round_f64(-2.5)], [2, 4, -2]);
    assert_eq!([cv::cv_round_f64(1e20), cv::cv_round_f64(-1e20)], [i32::MAX, i32::MIN]);
    // What the SSE2 conversion OpenCV's cvRound uses gives for NaN.
    assert_eq!(cv::cv_round_f64(f64::NAN), i32::MIN);
    assert_eq!(cv::cv_round_f32(0.5), 0);
    assert_eq!([cv::saturate_u8_from_i32(-5), cv::saturate_u8_from_i32(300)], [0, 255]);
}

#[test]
fn a_quad_squeezed_to_one_point_gives_opencv_s_fallback_and_repeats_that_corner() {
    let corner = (3.0, 3.0);
    let m = warp::perspective_transform(&[corner; 4], &[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    // The system is singular: OpenCV leaves the matrix zero with its last element 1.
    assert_eq!(m, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    // That matrix cannot be inverted either, so every pixel comes from the top-left one.
    let src: Vec<u8> = (0..6 * 5 * 3).map(|i| (i % 251) as u8).collect();
    let out = warp::warp_perspective_cubic_replicate(&src, 6, 5, 3, &m, 4, 2);
    assert_eq!(out, [0, 1, 2].repeat(8));
}

#[test]
fn no_points_have_no_hull_and_opencv_s_empty_rectangle() {
    assert!(geometry::convex_hull(&[]).is_empty());
    let empty = geometry::min_area_rect(&[]);
    assert_eq!((empty.center, empty.size, empty.angle), ((0.0, 0.0), (0.0, 0.0), 0.0));
    assert_eq!(geometry::box_points(&empty), [(0.0, 0.0); 4]);
    // One point, even repeated, is a rectangle of no size there.
    let point = geometry::min_area_rect(&[(3, 4), (3, 4)]);
    assert_eq!((point.center, point.size, point.angle), ((3.0, 4.0), (0.0, 0.0), 0.0));
}

/// pyclipper's offset of the 10×5 box by 2, round joins.
const GROWN: [(i64, i64); 8] = [(12, -1), (12, 5), (11, 7), (0, 7), (-2, 6), (-2, 0), (-1, -2), (10, -2)];

#[test]
fn the_offset_ignores_a_closing_point_repeats_and_the_ring_s_direction() {
    let rect = [(0, 0), (10, 0), (10, 5), (0, 5)];
    assert_eq!(offset_round(&rect, 2.0), GROWN);
    assert_eq!(offset_round(&[(0, 0), (10, 0), (10, 5), (0, 5), (0, 0)], 2.0), GROWN);
    assert_eq!(offset_round(&[(0, 5), (10, 5), (10, 0), (0, 0)], 2.0), GROWN);
    assert_eq!(offset_round(&[(0, 0), (0, 0), (10, 0), (10, 5), (10, 5), (0, 5)], 2.0), GROWN);
}

#[test]
fn a_nearly_straight_corner_gets_one_point_instead_of_an_arc() {
    // The corner at (50, 0) turns by about one degree.
    let grown = offset_round(&[(0, 0), (50, 0), (100, 1), (100, 20), (0, 20)], 2.0);
    assert_eq!(grown, [(100, -1), (102, 0), (102, 20), (101, 22), (0, 22), (-2, 21), (-2, 0), (-1, -2), (50, -2)]);
}

#[test]
fn fewer_than_three_points_give_nothing_and_no_distance_gives_the_ring_back() {
    assert!(offset_round(&[], 2.0).is_empty());
    assert!(offset_round(&[(0, 0), (10, 0)], 2.0).is_empty());
    // Clipper's union still drops collinear points, and a ring of only those.
    let back = [(10, 5), (0, 5), (0, 0), (10, 0)];
    assert_eq!(offset_round(&[(0, 0), (10, 0), (10, 5), (0, 5)], 0.0), back);
    assert_eq!(offset_round(&[(0, 0), (5, 0), (10, 0), (10, 5), (0, 5)], 0.0), back);
    assert!(offset_round(&[(0, 0), (5, 0), (10, 0)], 0.0).is_empty());
}
