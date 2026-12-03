//! Text line detection's pre- and post-processing (`det.rs`) on small made-up pictures and
//! probability maps. The expected boxes, scores, sizes and values are what RapidOCR 3.9.2
//! (`DetPreProcess`, `DBPostProcess` and `TextDetector.sorted_boxes`, on OpenCV 4.10.0.84,
//! Shapely 2.1.2 and pyclipper 1.4.0) returned for the same inputs; the network is not needed.

use astarot_ocr_runtime::cv::draw;
use astarot_ocr_runtime::det::{postprocess, preprocess, DetConfig, Quad};
use astarot_ocr_runtime::BgrImage;

/// A `w`×`h` probability map: zero, with `p` in each rectangle `[x0, x1) × [y0, y1)`.
fn map(w: usize, h: usize, regions: &[(usize, usize, usize, usize, f32)]) -> Vec<f32> {
    let mut pred = vec![0f32; w * h];
    for &(x0, y0, x1, y1, p) in regions {
        for y in y0..y1 {
            pred[y * w + x0..y * w + x1].fill(p);
        }
    }
    pred
}

fn quad(left: f32, top: f32, right: f32, bottom: f32) -> Quad {
    [(left, top), (right, top), (right, bottom), (left, bottom)]
}

#[test]
fn one_line_becomes_one_box_grown_around_it_in_picture_pixels() {
    // The map is half the picture's size: the box is scaled back, after the unclip.
    let pred = map(64, 32, &[(8, 10, 56, 18, 0.9)]);
    let (boxes, scores) = postprocess(&pred, 64, 32, 128, 64, &DetConfig::default());
    assert_eq!(boxes, [quad(6.0, 10.0, 122.0, 46.0)]);
    // The mean probability inside the box, which the dilation made one pixel larger.
    assert_eq!(scores, [0.7836734486274979]);
}

#[test]
fn boxes_go_top_to_bottom_and_lines_left_to_right_and_scores_keep_detection_order() {
    let pred = map(96, 48, &[(60, 6, 88, 12, 0.8), (8, 9, 40, 15, 0.7), (20, 30, 70, 38, 0.95), (70, 42, 96, 48, 0.85)]);
    let (boxes, scores) = postprocess(&pred, 96, 48, 96, 48, &DetConfig::default());
    // The first two tops are less than 10 px apart, so they are one line, read left to right.
    // The last region touches the picture's corner and is clipped to its last pixel.
    assert_eq!(boxes, [quad(4.0, 5.0, 44.0, 19.0), quad(56.0, 2.0, 92.0, 16.0), quad(14.0, 24.0, 76.0, 44.0), quad(67.0, 39.0, 95.0, 47.0)]);
    // RapidOCR sorts the boxes only: the scores stay in the order the contours were found,
    // bottom-most first.
    assert_eq!(scores, [0.8500000238418579, 0.8278866998510424, 0.5818181719098773, 0.6620689753828377]);
}

#[test]
fn a_tilted_line_gets_its_corners_clockwise_from_the_top_left() {
    // A band rising or falling to the right, 0.9 inside (filled as cv2.fillPoly fills it).
    let tilted = |corners: &[(i32, i32)]| {
        let mut mask = vec![0u8; 64 * 48];
        draw::fill_poly(&mut mask, 64, 48, corners, 1);
        mask.iter().map(|&m| f32::from(m) * 0.9).collect::<Vec<f32>>()
    };
    let rising = tilted(&[(10, 30), (50, 10), (54, 18), (14, 38)]);
    let (boxes, scores) = postprocess(&rising, 64, 48, 64, 48, &DetConfig::default());
    assert_eq!(boxes, [[(0.0, 27.0), (54.0, 0.0), (63.0, 21.0), (11.0, 47.0)]]);
    assert_eq!(scores, [0.7620560545787634]);
    let falling = tilted(&[(10, 10), (50, 30), (46, 38), (6, 18)]);
    let (boxes, scores) = postprocess(&falling, 64, 48, 64, 48, &DetConfig::default());
    assert_eq!(boxes, [[(7.0, 0.0), (61.0, 27.0), (50.0, 47.0), (0.0, 21.0)]]);
    assert_eq!(scores, [0.8009822970523347]);
}

#[test]
fn weak_and_thin_regions_are_dropped() {
    // 0.4 passes the 0.3 threshold but its box scores under 0.5; two rows are too thin.
    let pred = map(64, 48, &[(4, 4, 40, 12, 0.4), (4, 20, 40, 22, 0.9), (4, 30, 40, 40, 0.9)]);
    let (boxes, scores) = postprocess(&pred, 64, 48, 64, 48, &DetConfig::default());
    assert_eq!(boxes, [quad(0.0, 24.0, 46.0, 46.0)]);
    assert_eq!(scores, [0.7960687749801748]);
}

#[test]
fn a_box_that_stays_thin_after_the_unclip_is_dropped() {
    let pred = map(64, 32, &[(8, 10, 56, 14, 0.9)]);
    let config = DetConfig { unclip_ratio: 0.1, ..DetConfig::default() };
    assert_eq!(postprocess(&pred, 64, 32, 64, 32, &config), (vec![], vec![]));
    // With the usual ratio the same line is kept.
    assert_eq!(postprocess(&pred, 64, 32, 64, 32, &DetConfig::default()).0.len(), 1);
}

#[test]
fn nothing_is_found_in_an_empty_map_or_where_the_box_shrinks_to_a_few_pixels() {
    assert_eq!(postprocess(&map(32, 16, &[]), 32, 16, 32, 16, &DetConfig::default()), (vec![], vec![]));
    // The line of the first test, for a picture eight times smaller than the map.
    let pred = map(64, 32, &[(8, 10, 56, 18, 0.9)]);
    assert_eq!(postprocess(&pred, 64, 32, 8, 4, &DetConfig::default()), (vec![], vec![]));
}

#[test]
fn the_dilation_joins_regions_one_pixel_apart() {
    let pred = map(64, 32, &[(8, 10, 30, 18, 0.9), (31, 10, 56, 18, 0.9)]);
    let (boxes, scores) = postprocess(&pred, 64, 32, 64, 32, &DetConfig::default());
    assert_eq!((boxes, scores), (vec![quad(3.0, 5.0, 61.0, 23.0)], vec![0.7673469184477584]));
    let apart = DetConfig { use_dilation: false, ..DetConfig::default() };
    let (boxes, scores) = postprocess(&pred, 64, 32, 64, 32, &apart);
    assert_eq!(boxes, [quad(4.0, 6.0, 33.0, 21.0), quad(27.0, 6.0, 59.0, 21.0)]);
    assert_eq!(scores, [0.8999999761581421, 0.8999999761581421]);
}

#[test]
fn only_the_first_contours_up_to_the_limit_are_looked_at() {
    // Contours come bottom-most first, so a limit of one keeps the lowest line.
    let pred = map(64, 48, &[(4, 4, 40, 10, 0.9), (4, 20, 40, 26, 0.9), (4, 34, 40, 40, 0.9)]);
    let config = DetConfig { max_candidates: 1, ..DetConfig::default() };
    let (boxes, scores) = postprocess(&pred, 64, 48, 64, 48, &config);
    assert_eq!((boxes, scores), (vec![quad(0.0, 30.0, 44.0, 44.0)], vec![0.7505791306955935]));
}

/// The network input for an even BGR (10, 128, 250) picture of `w`×`h`: its height, width
/// and the one value of each plane.
fn input(w: usize, h: usize, config: &DetConfig) -> Option<(usize, usize, [f64; 3])> {
    let picture = BgrImage::new(w, h, [10, 128, 250].repeat(w * h)).unwrap();
    let (tensor, rh, rw) = preprocess(&picture, config)?;
    assert_eq!(tensor.len(), 3 * rh * rw);
    let plane = rh * rw;
    for c in 0..3 {
        assert!(tensor[c * plane..(c + 1) * plane].iter().all(|v| *v == tensor[c * plane]), "plane {c} is even");
    }
    Some((rh, rw, [0, 1, 2].map(|c| f64::from(tensor[c * plane]))))
}

#[test]
fn the_picture_is_scaled_to_multiples_of_32_and_normalised_like_imagenet() {
    // `(v / 255 - mean) / std` per channel, in BGR order, as RapidOCR feeds the network.
    let values = [-1.946656346321106, 0.20518220961093903, 2.552854299545288];
    let min = DetConfig::default();
    // The shorter side is scaled up to 320.
    assert_eq!(input(100, 50, &min), Some((320, 640, values)));
    let min64 = DetConfig { limit_side_len: 64, ..DetConfig::default() };
    assert_eq!(input(40, 200, &min64), Some((320, 64, values)));
    // A picture whose shorter side is long enough keeps its scale; 400 / 32 = 12.5 rounds to
    // the even 12.
    assert_eq!(input(800, 400, &min), Some((384, 800, values)));
    // With a limit on the longer side, it is scaled down to it.
    let max64 = DetConfig { limit_side_len: 64, limit_type_min: false, ..DetConfig::default() };
    assert_eq!(input(200, 100, &max64), Some((32, 64, values)));
    assert_eq!(input(100, 200, &max64), Some((64, 32, values)));
}

#[test]
fn a_picture_that_rounds_to_no_rows_gives_no_input() {
    let max32 = DetConfig { limit_side_len: 32, limit_type_min: false, ..DetConfig::default() };
    assert_eq!(input(10, 1, &max32), None);
}
