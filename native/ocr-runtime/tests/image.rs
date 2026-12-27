//! BGR pictures (`image.rs`): cropping, the quarter turn, PNG reading, and the engine's crop
//! of a detected line (`engine::rotate_crop`, RapidOCR 3.9.2's `get_rotate_crop_image`).

use std::path::{Path, PathBuf};

use astarot_ocr_runtime::engine::rotate_crop;
use astarot_ocr_runtime::{BgrImage, Error};

/// A `w`×`h` picture whose bytes count up (mod 251), so that every pixel differs.
fn counting(w: usize, h: usize) -> BgrImage {
    BgrImage::new(w, h, (0..w * h * 3).map(|i| (i % 251) as u8).collect()).unwrap()
}

/// The pixel rows `y0..y1`, columns `x0..x1`, read pixel by pixel.
fn pixels(picture: &BgrImage, x0: usize, y0: usize, x1: usize, y1: usize) -> Vec<[u8; 3]> {
    (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| picture.pixel(x, y)).collect()
}

#[test]
fn a_crop_is_clipped_to_the_picture() {
    let picture = counting(6, 4);
    let inside = picture.crop(1, 1, 3, 2);
    assert_eq!((inside.width, inside.height), (3, 2));
    assert_eq!(pixels(&inside, 0, 0, 3, 2), pixels(&picture, 1, 1, 4, 3));
    // Past the right and bottom edges only what is there is kept.
    let edge = picture.crop(4, 2, 10, 10);
    assert_eq!((edge.width, edge.height), (2, 2));
    assert_eq!(pixels(&edge, 0, 0, 2, 2), pixels(&picture, 4, 2, 6, 4));
    // Starting outside the picture gives an empty one.
    assert!(picture.crop(7, 0, 2, 2).is_empty());
    assert!(picture.crop(0, 5, 2, 2).is_empty());
}

#[test]
fn a_quarter_turn_is_counter_clockwise_like_np_rot90() {
    // a b c       c f
    // d e f  ->   b e
    //             a d
    let picture = BgrImage::new(3, 2, vec![1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6]).unwrap();
    let turned = picture.rot90();
    assert_eq!((turned.width, turned.height), (2, 3));
    assert_eq!(turned.data, vec![3, 3, 3, 6, 6, 6, 2, 2, 2, 5, 5, 5, 1, 1, 1, 4, 4, 4]);
}

#[test]
fn debug_output_shows_the_size_and_never_the_pixels() {
    assert_eq!(format!("{:?}", counting(3, 2)), "BgrImage(3x2)");
}

#[test]
fn an_upright_line_is_cropped_as_it_is_and_a_tall_one_is_turned() {
    // RapidOCR gives the same: corners on whole pixels warp onto themselves.
    let picture = counting(12, 8);
    let flat = rotate_crop(&picture, &[(2.0, 1.0), (9.0, 1.0), (9.0, 5.0), (2.0, 5.0)]);
    assert_eq!(flat, picture.crop(2, 1, 7, 4));
    // 2 wide and 7 high: at least 1.5 times as high as wide, so read lying down.
    let tall = rotate_crop(&picture, &[(3.0, 0.0), (5.0, 0.0), (5.0, 7.0), (3.0, 7.0)]);
    assert_eq!(tall, picture.crop(3, 0, 2, 7).rot90());
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ocr-image-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A 2×1 PNG of `color` and `depth` with the raw `data`.
fn write_png(path: &Path, color: png::ColorType, depth: png::BitDepth, data: &[u8], palette: Option<&[u8]>) {
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).unwrap()), 2, 1);
    encoder.set_color(color);
    encoder.set_depth(depth);
    if let Some(palette) = palette {
        encoder.set_palette(palette.to_vec());
    }
    encoder.write_header().unwrap().write_image_data(data).unwrap();
}

#[test]
fn every_png_layout_is_read_as_bgr_without_alpha() {
    use png::{BitDepth::*, ColorType::*};
    let dir = scratch("png");
    let read = |name: &str, color, depth, data: &[u8], palette: Option<&[u8]>| {
        let path = dir.join(name);
        write_png(&path, color, depth, data, palette);
        let picture = BgrImage::read_png(&path).unwrap();
        assert_eq!((picture.width, picture.height), (2, 1), "{name}");
        picture.data
    };
    let bgr = vec![30, 20, 10, 60, 50, 40];
    assert_eq!(read("rgb.png", Rgb, Eight, &[10, 20, 30, 40, 50, 60], None), bgr);
    assert_eq!(read("rgba.png", Rgba, Eight, &[10, 20, 30, 0, 40, 50, 60, 255], None), bgr);
    // 16 bits per sample keep their high byte.
    assert_eq!(read("rgb16.png", Rgb, Sixteen, &[10, 1, 20, 2, 30, 3, 40, 4, 50, 5, 60, 6], None), bgr);
    // A palette is expanded to its colours.
    assert_eq!(read("indexed.png", Indexed, Eight, &[1, 0], Some(&[10, 20, 30, 40, 50, 60])), [60, 50, 40, 30, 20, 10]);
    // Grey is copied to the three channels.
    assert_eq!(read("grey.png", Grayscale, Eight, &[7, 200], None), [7, 7, 7, 200, 200, 200]);
    assert_eq!(read("grey-alpha.png", GrayscaleAlpha, Eight, &[7, 0, 200, 255], None), [7, 7, 7, 200, 200, 200]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_is_not_a_png_is_refused() {
    let dir = scratch("not-png");
    let path = dir.join("picture.png");
    std::fs::write(&path, b"GIF89a, not a PNG").unwrap();
    assert!(matches!(BgrImage::read_png(&path), Err(Error::Format { kind: "PNG", .. })));
    assert!(matches!(BgrImage::read_png(&dir.join("missing.png")), Err(Error::Io(_))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn oversized_crops_keep_the_remaining_pixels() {
    let row = counting(2, 1);
    assert_eq!(row.crop(1, 0, usize::MAX, 1), row.crop(1, 0, 1, 1));
    let column = counting(1, 2);
    assert_eq!(column.crop(0, 1, 1, usize::MAX), column.crop(0, 1, 1, 1));
}

#[test]
fn image_size_must_fit_in_bytes() {
    let side = 1usize << (usize::BITS / 2);
    assert!(BgrImage::new(side, side, vec![]).is_err());
    assert!(BgrImage::new(usize::MAX / 3 + 1, 1, vec![0; 2]).is_err());
}
