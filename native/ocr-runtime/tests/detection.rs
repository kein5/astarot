//! Lines without a usable box in the bubble grouping and the chatbox style check, and a region
//! with no pixels (`detection.rs`), as the Python implementation of 0.5.2 handled them
//! (`ocr_detection.py`). The pipeline's tests and the conformance test cover the rest.

use astarot_ocr_runtime::detection::{block_bounds, group_lines, looks_like_chatbox, normalize_region, region_pixels, RegionCandidates, RegionValue, Surface, FULL_REGION};
use astarot_ocr_runtime::engine::Word;
use astarot_ocr_runtime::BgrImage;

fn word(text: &str, bounds: Option<(f64, f64, f64, f64)>) -> Word {
    Word { text: text.to_string(), confidence: 0.9, bounds }
}

fn texts(groups: &[Vec<Word>]) -> Vec<Vec<&str>> {
    groups.iter().map(|group| group.iter().map(|w| w.text.as_str()).collect()).collect()
}

#[test]
fn lines_without_a_usable_box_stay_alone_after_the_bubbles() {
    let lines = [
        word("no box", None),
        word("top", Some((0.0, 100.0, 0.0, 10.0))),
        // No width: right is not past left.
        word("flat", Some((50.0, 50.0, 12.0, 22.0))),
        word("below", Some((0.0, 100.0, 12.0, 22.0))),
    ];
    let groups = group_lines(&lines);
    assert_eq!(texts(&groups), [vec!["top", "below"], vec!["no box"], vec!["flat"]]);
    // Their bounds are those of the lines that have a box.
    assert_eq!(block_bounds(&groups[0]), Some((0, 0, 100, 22)));
    assert_eq!(block_bounds(&groups[1]), None);
    assert_eq!(block_bounds(&groups[2]), None);
}

#[test]
fn a_region_that_rounds_past_the_edge_of_a_small_frame_reads_nothing() {
    // The region starts at 98 % of the width: 9.8 of 10 pixels, which rounds to the edge.
    let candidates = RegionCandidates::new(RegionValue::Values([0.98, 0.0, 0.02, 1.0]));
    assert!(candidates.detect(&BgrImage::filled(10, 10, 0), None).is_empty());
    // In a frame 100 pixels wide the same region has its last two columns.
    let found = candidates.detect(&BgrImage::filled(100, 10, 0), None);
    assert_eq!(found.iter().map(|(bbox, crop)| (*bbox, crop.width)).collect::<Vec<_>>(), [((98, 0, 2, 10), 2)]);
}

#[test]
fn nothing_to_look_at_is_not_a_chatbox() {
    let line = [word("chat", Some((0.0, 20.0, 0.0, 10.0)))];
    // An empty crop.
    assert!(!looks_like_chatbox(&BgrImage::filled(0, 0, 0), &line));
    // Boxes under two pixels across, or outside the crop, give no pixels to judge.
    let panel = BgrImage::filled(40, 20, 30);
    assert!(!looks_like_chatbox(&panel, &[word("thin", Some((0.0, 20.0, 5.0, 6.5)))]));
    assert!(!looks_like_chatbox(&panel, &[word("outside", Some((50.0, 60.0, 0.0, 10.0)))]));
    assert!(!looks_like_chatbox(&panel, &[word("no box", None)]));
}

#[test]
fn block_bounds_cover_fractional_edges() {
    let line = word("line", Some((0.75, 10.75, -0.25, 2.25)));
    assert_eq!(block_bounds(&[line]), Some((0, -1, 11, 4)));
}

#[test]
fn normalize_region_clamps_height_and_region_pixels_rounds_ties_to_even() {
    let (_, y, _, h) = normalize_region(RegionValue::Values([0.0, 0.6, 0.5, 0.8]));
    assert!((y - 0.6).abs() < 1e-12);
    assert!((h - 0.4).abs() < 1e-12);
    // 0.05 * 10 = 0.5 -> 0, (0.05 + 0.2) * 10 = 2.5 -> 2 under half-to-even rounding.
    assert_eq!(region_pixels((0.05, 0.0, 0.2, 1.0), 10, 10), (0, 0, 2, 10));
}

#[test]
fn group_lines_uses_inclusive_gap_ratio_and_shorter_line_height() {
    // Gap of 6.0 equals 0.6 * 10.0, so the two lines stay in one bubble.
    let exact = [word("top", Some((0.0, 100.0, 0.0, 10.0))), word("bottom", Some((0.0, 100.0, 16.0, 26.0)))];
    assert_eq!(texts(&group_lines(&exact)), [vec!["top", "bottom"]]);

    // Gap of 8.0 exceeds 0.6 * min(10.0, 30.0) = 6.0 even though 0.6 * max = 18.0.
    let mixed = [word("short", Some((0.0, 100.0, 0.0, 10.0))), word("tall", Some((0.0, 100.0, 18.0, 48.0)))];
    assert_eq!(texts(&group_lines(&mixed)), [vec!["short"], vec!["tall"]]);
}

#[test]
fn region_candidates_keep_vr_independent_preserve_frame_bbox_and_use_area_downscale() {
    let window = RegionValue::Values([0.1, 0.2, 0.5, 0.5]);
    let mut candidates = RegionCandidates::new(window);
    assert_eq!(candidates.region(Some(Surface::Window)), (0.1, 0.2, 0.5, 0.5));
    assert_eq!(candidates.region(Some(Surface::Vr)), FULL_REGION);

    // Downscaling reports the original frame bbox, not the resized crop dimensions.
    let mut scaled = RegionCandidates::default();
    scaled.max_side = 10;
    let found = scaled.detect(&BgrImage::filled(20, 10, 5), None);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, (0, 0, 20, 10));
    assert_eq!((found[0].1.width, found[0].1.height), (10, 5));

    // Downscaling uses area averaging: one white corner pixel in a 3×3 block averages to 28,
    // whereas linear interpolation samples the black center pixel as 0.
    let mut data = vec![0u8; 6 * 3 * 3];
    data[..3].fill(255);
    let picture = BgrImage::new(6, 3, data).unwrap();
    candidates.set_region(RegionValue::Values([0.0, 0.0, 1.0, 1.0]));
    candidates.max_side = 2;
    let found = candidates.detect(&picture, Some(Surface::Window));
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].1.width, found[0].1.height), (2, 1));
    assert_eq!(found[0].1.pixel(0, 0), [28, 28, 28]);
}
