//! The chatbox detector's steps around the network (`chatbox.rs`): non-maximum suppression and
//! the letterbox. The expected indices are what the Python detector of 0.5.2
//! (`ocr_bubble_detector.nonMaxSuppression`, on NumPy 1.26.4) returned for the same boxes.

use std::path::PathBuf;

use astarot_ocr_runtime::chatbox::{non_max_suppression, ChatboxDetector, PAD_COLOR};
use astarot_ocr_runtime::models::DETECTOR_FILE_NAME;
use astarot_ocr_runtime::BgrImage;

#[test]
fn overlapping_boxes_give_way_to_the_strongest() {
    let boxes = [[0.0, 0.0, 10.0, 10.0], [1.0, 1.0, 11.0, 11.0], [20.0, 0.0, 30.0, 10.0], [0.0, 0.0, 10.0, 10.5], [40.0, 0.0, 50.0, 10.0]];
    let scores = [0.8, 0.9, 0.7, 0.75, 0.7];
    // 0 and 3 overlap the strongest, 1, by more than 0.65 of their union (0.68 and 0.72);
    // 2 and 4 overlap nothing and tie, and ties are visited from the last index.
    assert_eq!(non_max_suppression(&boxes, &scores, 0.65), [1, 4, 2]);
    // With a looser threshold 0 stays, and 3 now gives way to it (0.95).
    assert_eq!(non_max_suppression(&boxes, &scores, 0.9), [1, 0, 4, 2]);
    assert_eq!(non_max_suppression(&[], &[], 0.65), Vec::<usize>::new());
}

#[test]
fn equal_scores_are_kept_from_the_last_index_like_numpy() {
    let boxes = [[0.0, 0.0, 1.0, 1.0], [5.0, 5.0, 6.0, 6.0], [9.0, 9.0, 10.0, 10.0]];
    assert_eq!(non_max_suppression(&boxes, &[0.5, 0.5, 0.5], 0.5), [2, 1, 0]);
}

fn detector(image_size: usize) -> ChatboxDetector {
    let path = std::env::temp_dir().join(format!("ocr-chatbox-test-{}", std::process::id())).join(DETECTOR_FILE_NAME);
    let mut detector = ChatboxDetector::new(path, 1).unwrap();
    detector.image_size = image_size;
    detector
}

/// An even BGR (10, 20, 30) frame.
fn frame(w: usize, h: usize) -> BgrImage {
    BgrImage::new(w, h, [10, 20, 30].repeat(w * h)).unwrap()
}

#[test]
fn the_letterbox_scales_the_longest_side_and_pads_to_multiples_of_32() {
    // 200×100 fits 64×32 exactly: no padding.
    let (tensor, h, w, scale) = detector(64).letterbox(&frame(200, 100));
    assert_eq!((h, w, scale), (32, 64, 0.32));
    assert_eq!(tensor.len(), 3 * 32 * 64);
    assert!(tensor[..32 * 64].iter().all(|v| *v == 10.0));
    // 100×30 becomes 64×19 on a 64×32 canvas: BGR from 0 to 255 at the top left, YOLOX's
    // grey below, in every plane.
    let (tensor, h, w, scale) = detector(64).letterbox(&frame(100, 30));
    assert_eq!((h, w, scale), (32, 64, 0.64));
    let plane = 32 * 64;
    for (c, value) in [10.0, 20.0, 30.0].into_iter().enumerate() {
        let rows: Vec<f32> = (0..32).map(|y| tensor[c * plane + y * 64]).collect();
        assert!(rows[..19].iter().all(|v| *v == value), "plane {c}");
        assert!(rows[19..].iter().all(|v| *v == PAD_COLOR as f32), "plane {c}");
    }
}

#[test]
fn without_its_file_or_a_frame_the_detector_finds_nothing_and_loads_nothing() {
    let mut detector = detector(64);
    assert!(!detector.is_available());
    assert!(detector.detect(&frame(100, 30)).unwrap().is_empty());
    let dir: PathBuf = detector.model_path.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&detector.model_path, b"not an ONNX graph").unwrap();
    assert!(detector.is_available());
    // An empty frame is not read: the file, which is not a graph, is never loaded.
    assert!(detector.detect(&BgrImage::filled(0, 0, 0)).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn suppression_skips_nan_scores_without_renumbering_boxes() {
    let mut scores: Vec<_> = (0..32).map(|i| ((i * 7) % 13) as f32).collect();
    scores[10] = f32::NAN;
    let kept = non_max_suppression(&[[0.0; 4]; 32], &scores, 0.5);
    assert_eq!(kept.len(), 31);
    assert!(!kept.contains(&10));

    let boxes = [[0.0, 0.0, 1.0, 1.0]; 3];
    assert_eq!(non_max_suppression(&boxes, &[0.2, f32::NAN, 0.8], 0.5), [2]);
    assert!(non_max_suppression(&boxes, &[f32::NAN; 3], 0.5).is_empty());
}

#[test]
fn suppression_keeps_exact_threshold_disjoint_vertical_boxes_and_uses_1e6_union_floor() {
    // Exact IoU = 4 / 8 = 0.5 is kept when threshold is 0.5.
    let exact = [[0.0, 0.0, 2.0, 2.0], [0.0, 0.0, 2.0, 4.0]];
    assert_eq!(non_max_suppression(&exact, &[0.9, 0.8], 0.5), [0, 1]);

    // Vertically disjoint boxes with overlapping x have zero overlap.
    let vertical = [[0.0, 0.0, 10.0, 10.0], [0.0, 12.0, 10.0, 22.0]];
    assert_eq!(non_max_suppression(&vertical, &[0.9, 0.8], 0.1), [0, 1]);

    // Identical boxes of area 4e-6 exceed 1e-6 floor (IoU = 1.0 > 0.5), suppressing the second.
    let tiny = [[0.0, 0.0, 0.002, 0.002], [0.0, 0.0, 0.002, 0.002]];
    assert_eq!(non_max_suppression(&tiny, &[0.9, 0.8], 0.5), [0]);
}

#[test]
fn letterbox_clamps_thin_strips_to_one_pixel_and_preserves_row_order() {
    // Extreme aspect ratios clamp the shrunk side to at least 1 pixel instead of 0.
    let (tensor, h, w, _) = detector(64).letterbox(&frame(1, 200));
    assert_eq!((h, w), (64, 32));
    assert_eq!(tensor[0], 10.0);

    let (tensor, h, w, _) = detector(64).letterbox(&frame(200, 1));
    assert_eq!((h, w), (32, 64));
    assert_eq!(tensor[0], 10.0);

    // Distinct rows stay on their own rows in every channel plane.
    let mut data = vec![0u8; 64 * 32 * 3];
    data[..64 * 3].copy_from_slice(&[1, 2, 3].repeat(64));
    data[64 * 3..128 * 3].copy_from_slice(&[40, 50, 60].repeat(64));
    let striped = BgrImage::new(64, 32, data).unwrap();
    let (tensor, h, w, _) = detector(64).letterbox(&striped);
    assert_eq!((h, w), (32, 64));
    let plane = h * w;
    assert_eq!([tensor[0], tensor[plane], tensor[2 * plane]], [1.0, 2.0, 3.0]);
    assert_eq!([tensor[w], tensor[plane + w], tensor[2 * plane + w]], [40.0, 50.0, 60.0]);
}
