//! Text line recognition's pre- and post-processing (`rec.rs`) on small made-up lines and
//! probabilities. The expected values are what RapidOCR 3.9.2 (`resize_norm_img`,
//! `CTCLabelDecode`) and python-bidi 0.6.11 (`bidi.algorithm.get_display`, which RapidOCR
//! calls) returned for the same inputs; the network is not needed.

use astarot_ocr_runtime::rec::{bidi_display, ctc_characters, ctc_decode, resize_norm, REC_HEIGHT, REC_WIDTH};
use astarot_ocr_runtime::BgrImage;

/// An even BGR (255, 0, 128) line of `w`×`h`.
fn line(w: usize, h: usize) -> BgrImage {
    BgrImage::new(w, h, [255, 0, 128].repeat(w * h)).unwrap()
}

/// How many columns of the first plane's first row hold the line, and the three planes'
/// first values.
fn filled(planes: &[f32], width: usize) -> (usize, [f64; 3]) {
    let plane = REC_HEIGHT * width;
    let columns = planes[..width].iter().take_while(|v| **v != 0.0).count();
    (columns, [0, 1, 2].map(|c| f64::from(planes[c * plane])))
}

#[test]
fn a_line_is_scaled_to_48_rows_and_padded_to_the_batch_s_widest() {
    // Each channel goes from 0..255 to -1..1: 255 is 1, 0 is -1, 128 is just above 0.
    let values = [1.0, -1.0, 0.003921627998352051];
    let ratio = REC_WIDTH as f64 / REC_HEIGHT as f64;
    // 20×10 keeps its shape (96×48); the rest of the 320 columns is zero.
    let (planes, width) = resize_norm(&line(20, 10), ratio);
    assert_eq!((planes.len(), width), (3 * REC_HEIGHT * 320, 320));
    assert_eq!(filled(&planes, width), (96, values));
    assert!(planes[..width][96..].iter().all(|v| *v == 0.0));
    // A line wider than the batch's widest ratio is squeezed into it.
    let (planes, width) = resize_norm(&line(200, 10), ratio);
    assert_eq!(filled(&planes, width), (320, values));
}

#[test]
fn a_line_without_columns_is_only_padding() {
    // RapidOCR would fail in cv2.resize here; the boxes the detector gives are never empty.
    let (planes, width) = resize_norm(&BgrImage::new(0, 10, Vec::new()).unwrap(), 2.0);
    assert_eq!(width, 96);
    assert!(planes.iter().all(|v| *v == 0.0));
}

#[test]
fn the_characters_are_blank_the_dictionary_and_a_space() {
    let characters = ctc_characters(&["a".to_string(), "b".to_string(), "c".to_string()]);
    assert_eq!(characters, ["blank", "a", "b", "c", " "]);
}

#[test]
fn greedy_decoding_drops_blanks_and_repeats_and_rounds_the_score_twice() {
    let characters = ctc_characters(&["a".to_string(), "b".to_string(), "c".to_string()]);
    // The most likely class of each step: a, a, blank, a, b (a tie with c: the first wins),
    // b, space.
    let rows: [[f32; 5]; 7] = [
        [0.1, 0.62, 0.1, 0.1, 0.08],
        [0.1, 0.71, 0.1, 0.05, 0.04],
        [0.9, 0.05, 0.02, 0.02, 0.01],
        [0.2, 0.555555, 0.1, 0.1, 0.044445],
        [0.1, 0.1, 0.4, 0.4, 0.0],
        [0.1, 0.1, 0.5, 0.2, 0.1],
        [0.1, 0.1, 0.1, 0.1, 0.6],
    ];
    let probs: Vec<f32> = rows.concat();
    // The kept steps' maxima are rounded to five decimals (0.55555), then their mean
    // (0.5438875) with NumPy's half-to-even rounding.
    assert_eq!(ctc_decode(&probs, 7, 5, &characters), ("aab ".to_string(), 0.54389));
    // Only blanks: no text, and a score of 0.
    assert_eq!(ctc_decode(&[0.9, 0.1, 0.0, 0.0, 0.0].repeat(3), 3, 5, &characters), (String::new(), 0.0));
}

#[test]
fn a_class_past_the_character_list_adds_no_character_but_counts_for_the_score() {
    let characters = ctc_characters(&["a".to_string()]);
    // Three characters, two classes more than the list (blank, a, space) holds.
    let probs = [[0.0, 0.8, 0.1, 0.1, 0.0], [0.0, 0.1, 0.1, 0.2, 0.6]].concat();
    let (text, score) = ctc_decode(&probs, 2, 5, &characters);
    assert_eq!(text, "a");
    assert_eq!(score, 0.7);
}

#[test]
fn right_to_left_lines_are_reordered_for_display_like_python_bidi() {
    assert_eq!(bidi_display("\u{633}\u{644}\u{627}\u{645}"), "\u{645}\u{627}\u{644}\u{633}");
    // Numbers and Latin words keep their own order inside the reversed line.
    assert_eq!(bidi_display("\u{633}\u{644}\u{627}\u{645} 123 abc"), "abc 123 \u{645}\u{627}\u{644}\u{633}");
    assert_eq!(bidi_display("abc"), "abc");
    assert_eq!(bidi_display(""), "");
}

/// The cases where the current rules (the `unicode-bidi` crate's reordering, used before)
/// gave other lines than RapidOCR.
#[test]
fn brackets_right_to_left_are_mirrored_and_not_paired_like_python_bidi() {
    // Reversed, a bracket would face the wrong way: it is replaced by its mirror image.
    assert_eq!(bidi_display("(\u{633}\u{644}\u{627}\u{645})"), "(\u{645}\u{627}\u{644}\u{633})");
    assert_eq!(bidi_display("\u{633}\u{644}\u{627}\u{645} (1)"), "(1) \u{645}\u{627}\u{644}\u{633}");
    assert_eq!(bidi_display("\u{628}\u{62a} \u{ab}\u{627}\u{628}\u{bb}"), "\u{ab}\u{628}\u{627}\u{bb} \u{62a}\u{628}");
    assert_eq!(bidi_display("\u{628} \u{2264} \u{62a}"), "\u{62a} \u{2265} \u{628}");
    // `∠` has a mirror image only from Unicode 11; python-bidi's table is older.
    assert_eq!(bidi_display("\u{628} \u{2220} \u{62a}"), "\u{62a} \u{2220} \u{628}");
    // Each bracket takes the direction of its own neighbours, as before Unicode 6.3: the
    // closing one between Arabic letters and a number goes right to left and is mirrored.
    // The current rules keep a pair together: "ab [تب] 12".
    assert_eq!(bidi_display("ab [\u{628}\u{62a}] 12"), "ab [12 [\u{62a}\u{628}");
}

#[test]
fn numbers_keep_their_separators_and_signs_and_marks_follow_their_letter_like_python_bidi() {
    // A separator between two numbers, and a sign next to one, is part of the number.
    assert_eq!(bidi_display("1+2 \u{628}"), "\u{628} 1+2");
    assert_eq!(bidi_display("1,5 \u{628}"), "\u{628} 1,5");
    assert_eq!(bidi_display("\u{661},\u{662} \u{628}"), "\u{628} \u{661},\u{662}");
    assert_eq!(bidi_display("5% \u{628}"), "\u{628} 5%");
    assert_eq!(bidi_display("$5 \u{628}"), "\u{628} $5");
    assert_eq!(bidi_display("5%% \u{628}"), "\u{628} 5%%");
    assert_eq!(bidi_display("%%5 \u{628}"), "\u{628} %%5");
    // With a number on one side only, they are not.
    assert_eq!(bidi_display("5 +6 \u{628}"), "\u{628} 6+ 5");
    assert_eq!(bidi_display("5+ 6 \u{628}"), "\u{628} 6 +5");
    assert_eq!(bidi_display("5 ,6 \u{628}"), "\u{628} 6, 5");
    assert_eq!(bidi_display("5, 6 \u{628}"), "\u{628} 6 ,5");
    assert_eq!(bidi_display("5 % \u{628}"), "\u{628} % 5");
    // At the end of a line, too; after an Arabic letter the number is an Arabic one, which
    // takes no sign.
    assert_eq!(bidi_display("abc 5%"), "abc 5%");
    assert_eq!(bidi_display("\u{628} 5%"), "%5 \u{628}");
    // After an Arabic letter, 1 and 2 count as Arabic numbers, which a plus sign does not join.
    assert_eq!(bidi_display("\u{628} 1+2"), "2+1 \u{628}");
    // After Latin letters a number is read with them, the space between included.
    assert_eq!(bidi_display("\u{628} abc 12"), "abc 12 \u{628}");
    // A mark takes the direction of the letter before it and is reversed with the line.
    assert_eq!(bidi_display("\u{628}\u{64e}\u{62a}"), "\u{62a}\u{64e}\u{628}");
}

/// No recognised line has a line break or a tab; python-bidi gives the same for these.
#[test]
fn separators_and_the_space_before_them_keep_the_line_s_direction() {
    // A line break ends a line and stays in place.
    assert_eq!(bidi_display("\u{627}\u{628}\n\u{62a}\u{62b}"), "\u{628}\u{627}\n\u{62b}\u{62a}");
    // A tab and the space before it go back to the line's left-to-right direction, so they
    // are not reversed with the Arabic letters on both sides.
    assert_eq!(bidi_display("a \u{628} \t\u{62a}"), "a \u{628} \t\u{62a}");
    assert_eq!(bidi_display("a \u{628}\t \u{62a} b"), "a \u{628}\t\u{62a}  b");
}

#[test]
fn resize_norm_ceils_width_keeps_row_order_and_allows_zero_output_width() {
    // 10×11 scales to 48 * 10 / 11 = 43.636..., which rounds up to 44 columns.
    let (planes, width) = resize_norm(&line(10, 11), 2.0);
    assert_eq!(width, 96);
    assert_eq!(filled(&planes, width).0, 44);

    // Distinct rows stay in their vertical positions rather than repeating the top row.
    let mut data = vec![0u8; 4 * 2 * 3];
    data[4 * 3..].fill(255);
    let striped = BgrImage::new(4, 2, data).unwrap();
    let (planes, width) = resize_norm(&striped, 0.5);
    assert_eq!(width, 24);
    assert_eq!(planes[0], -1.0);
    assert_eq!(planes[(REC_HEIGHT - 1) * width], 1.0);

    // A zero max_wh_ratio produces zero columns without forcing a 1-column minimum.
    let (planes, width) = resize_norm(&line(10, 10), 0.0);
    assert_eq!(width, 0);
    assert!(planes.is_empty());
}

#[test]
fn ctc_decode_rounds_each_step_deduplicates_unknown_runs_and_empty_dict_keeps_space() {
    assert_eq!(ctc_characters(&[]), ["blank", " "]);

    let characters = ctc_characters(&["a".to_string(), "b".to_string()]);
    // Rounding each maximum to 5 decimals gives 0.60000 and 0.60001 (mean 0.600005 -> 0.60000);
    // skipping per-step rounding would give mean ~0.600009 -> 0.60001.
    let probs = [[0.0, 0.600004, 0.0, 0.0], [0.0, 0.0, 0.600014, 0.0]].concat();
    assert_eq!(ctc_decode(&probs, 2, 4, &characters), ("ab".to_string(), 0.6));

    // Repeated out-of-range class indices collapse as one run instead of counting every step.
    let short = ctc_characters(&["a".to_string()]);
    let probs = [[0.0, 0.1, 0.1, 0.0, 0.8], [0.0, 0.1, 0.1, 0.0, 0.4]].concat();
    assert_eq!(ctc_decode(&probs, 2, 5, &short), (String::new(), 0.8));
}

#[test]
fn bidi_display_drops_boundary_neutrals_treats_isolates_as_neutral_and_handles_hebrew_base() {
    // Boundary neutral (U+200B) is removed before reordering.
    assert_eq!(bidi_display("a\u{200b}b"), "ab");
    // Isolate codes count as neutral (ON), not left-to-right (L).
    assert_eq!(bidi_display("\u{627}\u{2066}ab"), "ab\u{2066}\u{627}");
    // Strong R (Hebrew) sets the paragraph base direction to right-to-left.
    assert_eq!(bidi_display("\u{5d0}\u{5d1} abc"), "abc \u{5d1}\u{5d0}");
    // Characters outside the BMP pass through mirroring unchanged.
    assert_eq!(bidi_display("\u{628} \u{1f600} \u{62a}"), "\u{62a} \u{1f600} \u{628}");
}
