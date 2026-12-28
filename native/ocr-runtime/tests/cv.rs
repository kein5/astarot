//! Small cases of the OpenCV and pyclipper reimplementations that the recorded cases
//! (`cv_conformance.rs`) do not have. The expected values are what cv2 4.10.0.84 and pyclipper
//! 1.4.0 returned for the same inputs.

use astarot_ocr_runtime::cv::{self, contours, draw, geometry, warp, Interpolation};
use astarot_ocr_runtime::unclip::{offset_round, polygon_area, polygon_length};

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

#[test]
fn polygon_area_and_length_handle_both_orientations_and_more_than_four_vertices() {
    let cw = [(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (0.0, 5.0)];
    let ccw = [(0.0, 5.0), (10.0, 5.0), (10.0, 0.0), (0.0, 0.0)];
    assert_eq!(polygon_area(&cw), 50.0);
    assert_eq!(polygon_area(&ccw), 50.0);
    assert_eq!(polygon_length(&cw), 30.0);

    // Pentagon (5 vertices, 6-point closed ring) with 5th vertex off x0: area = 14.
    let pentagon = [(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.0, 4.0), (-1.0, 2.0)];
    assert_eq!(polygon_area(&pentagon), 14.0);
}

#[test]
fn offset_round_uses_half_away_from_zero_handles_negative_delta_and_exact_collinearity() {
    // Delta 0.5 lands on exact half-integers with even integer parts (-0.5 -> -1, 10.5 -> 11).
    let square = [(0, 0), (10, 0), (10, 10), (0, 10)];
    let grown = offset_round(&square, 0.5);
    assert!(grown.iter().any(|&(x, _)| x == 11), "expected half-away-from-zero rounding to 11, got {grown:?}");
    assert!(grown.iter().any(|&(_, y)| y == -1), "expected half-away-from-zero rounding to -1, got {grown:?}");

    // Negative delta falls through the non-positive shortcut and returns the cleaned ring.
    let rect = [(0, 0), (10, 0), (10, 5), (0, 5)];
    assert_eq!(offset_round(&rect, -1.0), [(10, 5), (0, 5), (0, 0), (10, 0)]);

    // Cross product is -1 in i128 but cancels to 0.0 in f64 (products exceed 2^53).
    let m: i64 = 1 << 28;
    let nearly_collinear = [(0, 0), (m, m + 1), (2 * m + 1, 2 * m + 3)];
    assert_eq!(offset_round(&nearly_collinear, 0.0).len(), 3);
}

#[test]
fn mean_masked_accepts_any_nonzero_mask_shorter_slice_and_non_finite_values() {
    assert_eq!(cv::mean_masked(&[1.0, 3.0], &[255, 0]), 1.0);
    assert_eq!(cv::mean_masked(&[1.0, 2.0, 100.0], &[1, 1]), 1.5);
    assert!(cv::mean_masked(&[f32::INFINITY, 1.0], &[1, 1]).is_infinite());
}

#[test]
fn cv_round_f64_keeps_double_precision_beyond_f32_mantissa() {
    assert_eq!(cv::cv_round_f64(16_777_217.0), 16_777_217);
}

#[test]
fn dilate_2x2_propagates_from_first_column_and_preserves_byte_values() {
    assert_eq!(cv::dilate_2x2(&[1, 0, 0, 0, 0, 0], 3, 2), [1, 1, 0, 1, 1, 0]);
    assert_eq!(cv::dilate_2x2(&[200, 0, 0, 0], 2, 2), [200, 200, 200, 200]);
}

#[test]
fn contours_accept_any_nonzero_mask_and_empty_dimensions() {
    assert_eq!(contours::find_contours_list_simple(&[255], 1, 1), vec![vec![(0, 0)]]);
    assert!(contours::find_contours_list_simple(&[], 0, 0).is_empty());
    assert!(contours::find_contours_list_simple(&[], 0, 3).is_empty());
}

#[test]
fn fill_poly_draws_single_point_and_uses_requested_color() {
    let mut one = vec![9u8; 4 * 3];
    draw::fill_poly(&mut one, 4, 3, &[(2, 1)], 7);
    assert_eq!(one[4 + 2], 7);
    assert_eq!(one[0], 9);

    let mut tri = vec![9u8; 5 * 5];
    draw::fill_poly(&mut tri, 5, 5, &[(1, 1), (3, 1), (1, 3)], 7);
    assert_eq!(tri[5 + 1], 7);
    assert_eq!(tri[5 + 3], 7);
    assert_eq!(tri[0], 9);
}

#[test]
fn geometry_preserves_signed_angles_negative_centers_and_i64_cross_products() {
    let neg_angle = geometry::RotatedRect { center: (10.0, 20.0), size: (8.0, 4.0), angle: -30.0 };
    let pos_angle = geometry::RotatedRect { center: (10.0, 20.0), size: (8.0, 4.0), angle: 30.0 };
    assert_ne!(geometry::box_points(&neg_angle), geometry::box_points(&pos_angle));

    let neg_center = geometry::RotatedRect { center: (-10.0, -20.0), size: (4.0, 2.0), angle: 0.0 };
    let pts = geometry::box_points(&neg_center);
    assert!(pts.iter().all(|&(x, y)| x < 0.0 && y < 0.0), "expected negative corners, got {pts:?}");

    // Cross product of (100_000, 0) -> (200_000, 30_000) is -3_000_000_000, which wraps positive in i32.
    let wide = [(0, 0), (100_000, 0), (200_000, 30_000), (100_000, 5_000), (0, 30_000)];
    let hull = geometry::convex_hull(&wide);
    assert_eq!(hull.len(), 4);
    assert!(hull.contains(&(100_000, 0)));
    assert!(!hull.contains(&(100_000, 5_000)));

    // Two-point segment whose hull edge has negative dy keeps its negative angle.
    let seg = geometry::min_area_rect(&[(0, 0), (10, 10)]);
    assert_eq!(seg.angle, -135.0);
}

#[test]
fn warp_perspective_handles_empty_output_and_multi_block_widths() {
    let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    assert!(warp::warp_perspective_cubic_replicate(&[1, 2, 3], 1, 1, 3, &identity, 0, 2).is_empty());
    assert!(warp::warp_perspective_cubic_replicate(&[1, 2, 3], 1, 1, 3, &identity, 2, 0).is_empty());

    // Width 66 with height 16 crosses the 64-column warp block boundary (x = 64 != 0).
    let (w, h) = (66usize, 16usize);
    let mut src = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            src[y * w + x] = x as u8;
        }
    }
    let out = warp::warp_perspective_cubic_replicate(&src, w, h, 1, &identity, w, h);
    assert_eq!(out[64], 64);
    assert_eq!(out[65], 65);
}

#[test]
fn resize_covers_channel_counts_axis_ratios_cutoffs_and_interpolation_selection() {
    // 61-A: exact 2×2 area fast path for 3 and 4 channels uses (sum + 2) >> 2 (0.5 -> 1),
    // whereas the generic area_fast path rounds half to even (0.5 -> 0).
    let block3 = [0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1];
    assert_eq!(cv::resize(&block3, 2, 2, 3, 1, 1, Interpolation::Area), [1, 1, 1]);
    let block4 = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1];
    assert_eq!(cv::resize(&block4, 2, 2, 4, 1, 1, Interpolation::Area), [1, 1, 1, 1]);

    // 61-B: non-square integer reduction uses scale_x for columns and scale_y for rows.
    let rect_2x3 = [10, 10, 200, 200, 10, 10, 200, 200, 10, 10, 200, 200];
    assert_eq!(cv::resize(&rect_2x3, 4, 3, 1, 2, 1, Interpolation::Area), [10, 200]);

    // 62-A: same width with non-integer height reduction still resizes vertically.
    let tall = [0, 10, 20, 30, 40, 50];
    assert_eq!(cv::resize(&tall, 2, 3, 1, 2, 2, Interpolation::Area).len(), 4);

    // 62-B: area_tab right-edge cutoff at 1e-3 excludes a 0.000999 overlap on pixel 2.
    let mut wide = vec![0u8; 2003];
    wide[0] = 1;
    wide[2] = 255;
    let reduced = cv::resize(&wide, 2003, 1, 1, 1001, 1, Interpolation::Area);
    assert_eq!(reduced[0], 0);

    // 62-C: non-integer area reduction processes the 4th channel.
    let rgba3x3 = [10, 20, 30, 200].repeat(9);
    let rgba2x2 = cv::resize(&rgba3x3, 3, 3, 4, 2, 2, Interpolation::Area);
    assert_eq!(rgba2x2[3], 200);

    // 63-A: 1-row linear resize still interpolates horizontally.
    assert_eq!(cv::resize(&[0, 100], 2, 1, 1, 3, 1, Interpolation::Linear), [0, 50, 100]);

    // 63-B: 4-channel linear resize maps the 4th channel across columns.
    let rgba2x1 = [0, 0, 0, 10, 0, 0, 0, 200];
    let rgba3x1 = cv::resize(&rgba2x1, 2, 1, 4, 3, 1, Interpolation::Linear);
    assert_eq!(rgba3x1[11], 200);

    // 64-A: exact 2×2 Linear delegates to Area (for 2 channels, area_fast rounds 0.5 -> 0,
    // whereas generic_linear computes (sum + 2) >> 2 = 1).
    let block2 = [0, 0, 0, 0, 1, 1, 1, 1];
    assert_eq!(cv::resize(&block2, 2, 2, 2, 1, 1, Interpolation::Linear), [0, 0]);

    // 64-B: single-axis Area reduction (scale_x == 1.0, scale_y == 3.0) averages all 3 rows.
    assert_eq!(cv::resize(&[0, 0, 255], 1, 3, 1, 1, 1, Interpolation::Area), [85]);
}

#[test]
#[should_panic(expected = "resize needs non-empty sizes")]
fn resize_rejects_zero_dimensions() {
    let _ = cv::resize(&[], 0, 1, 1, 0, 1, Interpolation::Linear);
}
