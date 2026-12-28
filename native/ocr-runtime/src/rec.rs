//! Text line recognition: RapidOCR 3.9.2's `TextRecognizer` (resize, normalise, pad,
//! CTC greedy decoding) around the PP-OCR recognition network.

use crate::cv::Interpolation;
use crate::image::BgrImage;
use crate::numeric::{np_mean, np_round, py_round};
use unicode_bidi::BidiClass;

pub const REC_HEIGHT: usize = 48;
pub const REC_WIDTH: usize = 320;
pub const REC_BATCH: usize = 6;

/// `resize_norm_img`: one line resized to height 48, scaled to [-1, 1] and padded with
/// zeros to `int(48 * max_wh_ratio)` columns. Returns the `[3, 48, width]` planes.
pub fn resize_norm(img: &BgrImage, max_wh_ratio: f64) -> (Vec<f32>, usize) {
    let img_width = (REC_HEIGHT as f64 * max_wh_ratio) as usize;
    let ratio = img.width as f64 / img.height as f64;
    let wanted = (REC_HEIGHT as f64 * ratio).ceil();
    let resized_w = if wanted > img_width as f64 { img_width } else { wanted as usize };
    let mut out = vec![0f32; 3 * REC_HEIGHT * img_width];
    if resized_w == 0 {
        return (out, img_width);
    }
    let resized = img.resize(resized_w, REC_HEIGHT, Interpolation::Linear);
    let plane = REC_HEIGHT * img_width;
    for y in 0..REC_HEIGHT {
        for x in 0..resized_w {
            let i = (y * resized_w + x) * 3;
            for c in 0..3 {
                // float32: v / 255, - 0.5, / 0.5
                let v = resized.data[i + c] as f32 / 255.0;
                out[c * plane + y * img_width + x] = (v - 0.5) / 0.5;
            }
        }
    }
    (out, img_width)
}

/// The recogniser's characters as `CTCLabelDecode` holds them: "blank" first, then the
/// dictionary, then a space.
pub fn ctc_characters(dictionary: &[String]) -> Vec<String> {
    let mut characters = Vec::with_capacity(dictionary.len() + 2);
    characters.push("blank".to_string());
    characters.extend(dictionary.iter().cloned());
    characters.push(" ".to_string());
    characters
}

/// Greedy CTC decoding of one line's `[steps][classes]` probabilities: text and score
/// (`np.mean` of the per-character maxima, each rounded with Python's `round(x, 5)`,
/// then rounded again with `np.round(..., 5)`).
pub fn ctc_decode(probs: &[f32], steps: usize, classes: usize, characters: &[String]) -> (String, f64) {
    let mut text = String::new();
    let mut confidences = Vec::new();
    let mut previous: Option<usize> = None;
    for t in 0..steps {
        let row = &probs[t * classes..(t + 1) * classes];
        // argmax keeps the first maximum, max is the value itself.
        let (mut index, mut best) = (0usize, row[0]);
        for (i, &v) in row.iter().enumerate().skip(1) {
            if v > best {
                best = v;
                index = i;
            }
        }
        let keep = previous != Some(index) && index != 0;
        previous = Some(index);
        if keep {
            if let Some(c) = characters.get(index) {
                text.push_str(c);
            }
            confidences.push(py_round(best as f64, 5));
        }
    }
    if confidences.is_empty() {
        confidences.push(0.0);
    }
    (text, np_round(np_mean(&confidences), 5))
}

/// What `bidi.algorithm.get_display` (python-bidi 0.6.11), which RapidOCR 3.9.2 calls for
/// right-to-left languages, makes of a recognised line: the line in display order, each
/// character that ends up right to left replaced by its mirror image (`(` for `)`).
///
/// It applies the rules of the Unicode Bidirectional Algorithm (UAX #9) as they stood before
/// Unicode 6.3, as python-bidi's algorithm does: without the pairing of brackets (N0) and
/// without isolates, the whole text one paragraph with the direction of its first strong
/// character (P2, P3), lines ending at paragraph separators. The `unicode-bidi` crate applies
/// the current rules, which turn a bracket of a pair to the direction of the other one and so
/// gave other lines. Only the characters' bidirectional classes come from it.
///
/// Explicit embeddings and overrides (X1–X8) are not applied: no recogniser's dictionary has
/// their codes, which are removed with the boundary neutrals (X9). An isolate code, which
/// python-bidi cannot handle, counts as a neutral.
pub fn bidi_display(text: &str) -> String {
    use unicode_bidi::BidiClass::*;
    let chars: Vec<(char, BidiClass)> = text.chars().map(|c| (c, unicode_bidi::bidi_class(c))).filter(|(_, class)| !matches!(class, RLE | LRE | RLO | LRO | PDF | BN)).collect();
    let base = chars
        .iter()
        .find_map(|&(_, class)| match class {
            L => Some(0),
            R | AL => Some(1),
            _ => None,
        })
        .unwrap_or(0u8);
    // One level run, so the start and the end of the run (sor, eor) both take the base direction.
    let sor = if base % 2 == 0 { L } else { R };
    let mut types: Vec<BidiClass> = chars.iter().map(|&(_, class)| if matches!(class, LRI | RLI | FSI | PDI) { ON } else { class }).collect();
    resolve_weak(&mut types, sor);
    resolve_neutral(&mut types, sor);
    // I1, I2.
    let mut line: Vec<(char, u8)> = chars
        .iter()
        .zip(&types)
        .map(|(&(c, _), &class)| {
            let raise = match (base % 2, class) {
                (0, R) | (1, L | EN | AN) => 1,
                (0, EN | AN) => 2,
                _ => 0,
            };
            (c, base + raise)
        })
        .collect();
    // L1: separators, and the white space before them or at the end, go back to the base level.
    let mut trailing = true;
    for (i, &(_, class)) in chars.iter().enumerate().rev() {
        match class {
            B | S => {
                line[i].1 = base;
                trailing = true;
            }
            WS if trailing => line[i].1 = base,
            _ => trailing = false,
        }
    }
    // L2, line by line: a line ends at a paragraph separator, which stays where it is.
    let (mut start, mut highest, mut lowest_odd) = (0, 0u8, u8::MAX);
    for i in 0..line.len() {
        let level = line[i].1;
        highest = highest.max(level);
        if level % 2 == 1 {
            lowest_odd = lowest_odd.min(level);
        }
        let separator = chars[i].1 == B;
        if separator || i + 1 == line.len() {
            reverse_levels(&mut line[start..if separator { i } else { i + 1 }], highest, lowest_odd);
            (start, highest, lowest_odd) = (i + 1, 0, u8::MAX);
        }
    }
    // L4.
    line.into_iter().map(|(c, level)| if level % 2 == 1 { mirrored(c) } else { c }).collect()
}

/// W1–W7 over one level run that starts with `sor`.
fn resolve_weak(types: &mut [BidiClass], sor: BidiClass) {
    use unicode_bidi::BidiClass::*;
    // W1: a mark takes the class before it. W2: a European number after Arabic letters is an
    // Arabic number.
    let (mut previous, mut strong) = (sor, sor);
    for class in types.iter_mut() {
        if *class == NSM {
            *class = previous;
        }
        let own = *class;
        if own == EN && strong == AL {
            *class = AN;
        }
        if matches!(own, R | L | AL) {
            strong = own;
        }
        previous = *class;
    }
    // W3.
    for class in types.iter_mut().filter(|class| **class == AL) {
        *class = R;
    }
    // W4: one separator between two numbers of a kind.
    for i in 1..types.len().saturating_sub(1) {
        let (before, own, after) = (types[i - 1], types[i], types[i + 1]);
        if own == ES && before == EN && after == EN {
            types[i] = EN;
        }
        if own == CS && before == after && matches!(before, AN | EN) {
            types[i] = before;
        }
    }
    // W5: a sequence of terminators next to a European number.
    let mut i = 0;
    while i < types.len() {
        if types[i] != ET {
            i += 1;
            continue;
        }
        let start = i;
        while i < types.len() && types[i] == ET {
            i += 1;
        }
        if (start > 0 && types[start - 1] == EN) || types.get(i) == Some(&EN) {
            types[start..i].fill(EN);
        }
    }
    // W6.
    for class in types.iter_mut().filter(|class| matches!(**class, ET | ES | CS)) {
        *class = ON;
    }
    // W7: a European number after left-to-right text is left to right.
    let mut strong = sor;
    for class in types.iter_mut() {
        if *class == EN && strong == L {
            *class = L;
        }
        if matches!(*class, L | R) {
            strong = *class;
        }
    }
}

/// N1, N2 over one level run whose start and end are `sor`: neutrals between two of one
/// direction take it (numbers count as right to left), the others the run's direction.
fn resolve_neutral(types: &mut [BidiClass], sor: BidiClass) {
    use unicode_bidi::BidiClass::*;
    let neutral = |class: BidiClass| matches!(class, B | S | WS | ON);
    let strong = |class: BidiClass| if matches!(class, EN | AN) { R } else { class };
    let mut i = 0;
    while i < types.len() {
        if !neutral(types[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < types.len() && neutral(types[i]) {
            i += 1;
        }
        let before = strong(if start == 0 { sor } else { types[start - 1] });
        let after = strong(types.get(i).copied().unwrap_or(sor));
        types[start..i].fill(if before == after { before } else { sor });
    }
}

/// L2 on one line: from the highest level down to the lowest odd one, each stretch of
/// characters at that level or above is reversed.
fn reverse_levels(line: &mut [(char, u8)], highest: u8, lowest_odd: u8) {
    if lowest_odd > highest {
        return;
    }
    for level in (lowest_odd..=highest).rev() {
        let mut i = 0;
        while i < line.len() {
            if line[i].1 < level {
                i += 1;
                continue;
            }
            let start = i;
            while i < line.len() && line[i].1 >= level {
                i += 1;
            }
            line[start..i].reverse();
        }
    }
}

/// The mirror image of `c` in python-bidi's table, or `c` itself.
fn mirrored(c: char) -> char {
    MIRRORED.binary_search_by_key(&c, |&(from, _)| from).map_or(c, |i| MIRRORED[i].1)
}

/// python-bidi's table (`bidi/mirror.py`): the mappings of `BidiMirroring.txt` of Unicode
/// 6.0.0 (© Unicode, Inc., Unicode terms of use), in order. Later versions of that file map
/// more characters, among them `∟`, `∠`, `∡` and `∢` of the Arabic recogniser's dictionary, which
/// python-bidi leaves as they are.
#[rustfmt::skip]
const MIRRORED: [(char, char); 362] = [
    ('\u{0028}', '\u{0029}'), ('\u{0029}', '\u{0028}'), ('\u{003C}', '\u{003E}'), ('\u{003E}', '\u{003C}'), ('\u{005B}', '\u{005D}'), ('\u{005D}', '\u{005B}'),
    ('\u{007B}', '\u{007D}'), ('\u{007D}', '\u{007B}'), ('\u{00AB}', '\u{00BB}'), ('\u{00BB}', '\u{00AB}'), ('\u{0F3A}', '\u{0F3B}'), ('\u{0F3B}', '\u{0F3A}'),
    ('\u{0F3C}', '\u{0F3D}'), ('\u{0F3D}', '\u{0F3C}'), ('\u{169B}', '\u{169C}'), ('\u{169C}', '\u{169B}'), ('\u{2039}', '\u{203A}'), ('\u{203A}', '\u{2039}'),
    ('\u{2045}', '\u{2046}'), ('\u{2046}', '\u{2045}'), ('\u{207D}', '\u{207E}'), ('\u{207E}', '\u{207D}'), ('\u{208D}', '\u{208E}'), ('\u{208E}', '\u{208D}'),
    ('\u{2208}', '\u{220B}'), ('\u{2209}', '\u{220C}'), ('\u{220A}', '\u{220D}'), ('\u{220B}', '\u{2208}'), ('\u{220C}', '\u{2209}'), ('\u{220D}', '\u{220A}'),
    ('\u{2215}', '\u{29F5}'), ('\u{223C}', '\u{223D}'), ('\u{223D}', '\u{223C}'), ('\u{2243}', '\u{22CD}'), ('\u{2252}', '\u{2253}'), ('\u{2253}', '\u{2252}'),
    ('\u{2254}', '\u{2255}'), ('\u{2255}', '\u{2254}'), ('\u{2264}', '\u{2265}'), ('\u{2265}', '\u{2264}'), ('\u{2266}', '\u{2267}'), ('\u{2267}', '\u{2266}'),
    ('\u{2268}', '\u{2269}'), ('\u{2269}', '\u{2268}'), ('\u{226A}', '\u{226B}'), ('\u{226B}', '\u{226A}'), ('\u{226E}', '\u{226F}'), ('\u{226F}', '\u{226E}'),
    ('\u{2270}', '\u{2271}'), ('\u{2271}', '\u{2270}'), ('\u{2272}', '\u{2273}'), ('\u{2273}', '\u{2272}'), ('\u{2274}', '\u{2275}'), ('\u{2275}', '\u{2274}'),
    ('\u{2276}', '\u{2277}'), ('\u{2277}', '\u{2276}'), ('\u{2278}', '\u{2279}'), ('\u{2279}', '\u{2278}'), ('\u{227A}', '\u{227B}'), ('\u{227B}', '\u{227A}'),
    ('\u{227C}', '\u{227D}'), ('\u{227D}', '\u{227C}'), ('\u{227E}', '\u{227F}'), ('\u{227F}', '\u{227E}'), ('\u{2280}', '\u{2281}'), ('\u{2281}', '\u{2280}'),
    ('\u{2282}', '\u{2283}'), ('\u{2283}', '\u{2282}'), ('\u{2284}', '\u{2285}'), ('\u{2285}', '\u{2284}'), ('\u{2286}', '\u{2287}'), ('\u{2287}', '\u{2286}'),
    ('\u{2288}', '\u{2289}'), ('\u{2289}', '\u{2288}'), ('\u{228A}', '\u{228B}'), ('\u{228B}', '\u{228A}'), ('\u{228F}', '\u{2290}'), ('\u{2290}', '\u{228F}'),
    ('\u{2291}', '\u{2292}'), ('\u{2292}', '\u{2291}'), ('\u{2298}', '\u{29B8}'), ('\u{22A2}', '\u{22A3}'), ('\u{22A3}', '\u{22A2}'), ('\u{22A6}', '\u{2ADE}'),
    ('\u{22A8}', '\u{2AE4}'), ('\u{22A9}', '\u{2AE3}'), ('\u{22AB}', '\u{2AE5}'), ('\u{22B0}', '\u{22B1}'), ('\u{22B1}', '\u{22B0}'), ('\u{22B2}', '\u{22B3}'),
    ('\u{22B3}', '\u{22B2}'), ('\u{22B4}', '\u{22B5}'), ('\u{22B5}', '\u{22B4}'), ('\u{22B6}', '\u{22B7}'), ('\u{22B7}', '\u{22B6}'), ('\u{22C9}', '\u{22CA}'),
    ('\u{22CA}', '\u{22C9}'), ('\u{22CB}', '\u{22CC}'), ('\u{22CC}', '\u{22CB}'), ('\u{22CD}', '\u{2243}'), ('\u{22D0}', '\u{22D1}'), ('\u{22D1}', '\u{22D0}'),
    ('\u{22D6}', '\u{22D7}'), ('\u{22D7}', '\u{22D6}'), ('\u{22D8}', '\u{22D9}'), ('\u{22D9}', '\u{22D8}'), ('\u{22DA}', '\u{22DB}'), ('\u{22DB}', '\u{22DA}'),
    ('\u{22DC}', '\u{22DD}'), ('\u{22DD}', '\u{22DC}'), ('\u{22DE}', '\u{22DF}'), ('\u{22DF}', '\u{22DE}'), ('\u{22E0}', '\u{22E1}'), ('\u{22E1}', '\u{22E0}'),
    ('\u{22E2}', '\u{22E3}'), ('\u{22E3}', '\u{22E2}'), ('\u{22E4}', '\u{22E5}'), ('\u{22E5}', '\u{22E4}'), ('\u{22E6}', '\u{22E7}'), ('\u{22E7}', '\u{22E6}'),
    ('\u{22E8}', '\u{22E9}'), ('\u{22E9}', '\u{22E8}'), ('\u{22EA}', '\u{22EB}'), ('\u{22EB}', '\u{22EA}'), ('\u{22EC}', '\u{22ED}'), ('\u{22ED}', '\u{22EC}'),
    ('\u{22F0}', '\u{22F1}'), ('\u{22F1}', '\u{22F0}'), ('\u{22F2}', '\u{22FA}'), ('\u{22F3}', '\u{22FB}'), ('\u{22F4}', '\u{22FC}'), ('\u{22F6}', '\u{22FD}'),
    ('\u{22F7}', '\u{22FE}'), ('\u{22FA}', '\u{22F2}'), ('\u{22FB}', '\u{22F3}'), ('\u{22FC}', '\u{22F4}'), ('\u{22FD}', '\u{22F6}'), ('\u{22FE}', '\u{22F7}'),
    ('\u{2308}', '\u{2309}'), ('\u{2309}', '\u{2308}'), ('\u{230A}', '\u{230B}'), ('\u{230B}', '\u{230A}'), ('\u{2329}', '\u{232A}'), ('\u{232A}', '\u{2329}'),
    ('\u{2768}', '\u{2769}'), ('\u{2769}', '\u{2768}'), ('\u{276A}', '\u{276B}'), ('\u{276B}', '\u{276A}'), ('\u{276C}', '\u{276D}'), ('\u{276D}', '\u{276C}'),
    ('\u{276E}', '\u{276F}'), ('\u{276F}', '\u{276E}'), ('\u{2770}', '\u{2771}'), ('\u{2771}', '\u{2770}'), ('\u{2772}', '\u{2773}'), ('\u{2773}', '\u{2772}'),
    ('\u{2774}', '\u{2775}'), ('\u{2775}', '\u{2774}'), ('\u{27C3}', '\u{27C4}'), ('\u{27C4}', '\u{27C3}'), ('\u{27C5}', '\u{27C6}'), ('\u{27C6}', '\u{27C5}'),
    ('\u{27C8}', '\u{27C9}'), ('\u{27C9}', '\u{27C8}'), ('\u{27D5}', '\u{27D6}'), ('\u{27D6}', '\u{27D5}'), ('\u{27DD}', '\u{27DE}'), ('\u{27DE}', '\u{27DD}'),
    ('\u{27E2}', '\u{27E3}'), ('\u{27E3}', '\u{27E2}'), ('\u{27E4}', '\u{27E5}'), ('\u{27E5}', '\u{27E4}'), ('\u{27E6}', '\u{27E7}'), ('\u{27E7}', '\u{27E6}'),
    ('\u{27E8}', '\u{27E9}'), ('\u{27E9}', '\u{27E8}'), ('\u{27EA}', '\u{27EB}'), ('\u{27EB}', '\u{27EA}'), ('\u{27EC}', '\u{27ED}'), ('\u{27ED}', '\u{27EC}'),
    ('\u{27EE}', '\u{27EF}'), ('\u{27EF}', '\u{27EE}'), ('\u{2983}', '\u{2984}'), ('\u{2984}', '\u{2983}'), ('\u{2985}', '\u{2986}'), ('\u{2986}', '\u{2985}'),
    ('\u{2987}', '\u{2988}'), ('\u{2988}', '\u{2987}'), ('\u{2989}', '\u{298A}'), ('\u{298A}', '\u{2989}'), ('\u{298B}', '\u{298C}'), ('\u{298C}', '\u{298B}'),
    ('\u{298D}', '\u{2990}'), ('\u{298E}', '\u{298F}'), ('\u{298F}', '\u{298E}'), ('\u{2990}', '\u{298D}'), ('\u{2991}', '\u{2992}'), ('\u{2992}', '\u{2991}'),
    ('\u{2993}', '\u{2994}'), ('\u{2994}', '\u{2993}'), ('\u{2995}', '\u{2996}'), ('\u{2996}', '\u{2995}'), ('\u{2997}', '\u{2998}'), ('\u{2998}', '\u{2997}'),
    ('\u{29B8}', '\u{2298}'), ('\u{29C0}', '\u{29C1}'), ('\u{29C1}', '\u{29C0}'), ('\u{29C4}', '\u{29C5}'), ('\u{29C5}', '\u{29C4}'), ('\u{29CF}', '\u{29D0}'),
    ('\u{29D0}', '\u{29CF}'), ('\u{29D1}', '\u{29D2}'), ('\u{29D2}', '\u{29D1}'), ('\u{29D4}', '\u{29D5}'), ('\u{29D5}', '\u{29D4}'), ('\u{29D8}', '\u{29D9}'),
    ('\u{29D9}', '\u{29D8}'), ('\u{29DA}', '\u{29DB}'), ('\u{29DB}', '\u{29DA}'), ('\u{29F5}', '\u{2215}'), ('\u{29F8}', '\u{29F9}'), ('\u{29F9}', '\u{29F8}'),
    ('\u{29FC}', '\u{29FD}'), ('\u{29FD}', '\u{29FC}'), ('\u{2A2B}', '\u{2A2C}'), ('\u{2A2C}', '\u{2A2B}'), ('\u{2A2D}', '\u{2A2E}'), ('\u{2A2E}', '\u{2A2D}'),
    ('\u{2A34}', '\u{2A35}'), ('\u{2A35}', '\u{2A34}'), ('\u{2A3C}', '\u{2A3D}'), ('\u{2A3D}', '\u{2A3C}'), ('\u{2A64}', '\u{2A65}'), ('\u{2A65}', '\u{2A64}'),
    ('\u{2A79}', '\u{2A7A}'), ('\u{2A7A}', '\u{2A79}'), ('\u{2A7D}', '\u{2A7E}'), ('\u{2A7E}', '\u{2A7D}'), ('\u{2A7F}', '\u{2A80}'), ('\u{2A80}', '\u{2A7F}'),
    ('\u{2A81}', '\u{2A82}'), ('\u{2A82}', '\u{2A81}'), ('\u{2A83}', '\u{2A84}'), ('\u{2A84}', '\u{2A83}'), ('\u{2A8B}', '\u{2A8C}'), ('\u{2A8C}', '\u{2A8B}'),
    ('\u{2A91}', '\u{2A92}'), ('\u{2A92}', '\u{2A91}'), ('\u{2A93}', '\u{2A94}'), ('\u{2A94}', '\u{2A93}'), ('\u{2A95}', '\u{2A96}'), ('\u{2A96}', '\u{2A95}'),
    ('\u{2A97}', '\u{2A98}'), ('\u{2A98}', '\u{2A97}'), ('\u{2A99}', '\u{2A9A}'), ('\u{2A9A}', '\u{2A99}'), ('\u{2A9B}', '\u{2A9C}'), ('\u{2A9C}', '\u{2A9B}'),
    ('\u{2AA1}', '\u{2AA2}'), ('\u{2AA2}', '\u{2AA1}'), ('\u{2AA6}', '\u{2AA7}'), ('\u{2AA7}', '\u{2AA6}'), ('\u{2AA8}', '\u{2AA9}'), ('\u{2AA9}', '\u{2AA8}'),
    ('\u{2AAA}', '\u{2AAB}'), ('\u{2AAB}', '\u{2AAA}'), ('\u{2AAC}', '\u{2AAD}'), ('\u{2AAD}', '\u{2AAC}'), ('\u{2AAF}', '\u{2AB0}'), ('\u{2AB0}', '\u{2AAF}'),
    ('\u{2AB3}', '\u{2AB4}'), ('\u{2AB4}', '\u{2AB3}'), ('\u{2ABB}', '\u{2ABC}'), ('\u{2ABC}', '\u{2ABB}'), ('\u{2ABD}', '\u{2ABE}'), ('\u{2ABE}', '\u{2ABD}'),
    ('\u{2ABF}', '\u{2AC0}'), ('\u{2AC0}', '\u{2ABF}'), ('\u{2AC1}', '\u{2AC2}'), ('\u{2AC2}', '\u{2AC1}'), ('\u{2AC3}', '\u{2AC4}'), ('\u{2AC4}', '\u{2AC3}'),
    ('\u{2AC5}', '\u{2AC6}'), ('\u{2AC6}', '\u{2AC5}'), ('\u{2ACD}', '\u{2ACE}'), ('\u{2ACE}', '\u{2ACD}'), ('\u{2ACF}', '\u{2AD0}'), ('\u{2AD0}', '\u{2ACF}'),
    ('\u{2AD1}', '\u{2AD2}'), ('\u{2AD2}', '\u{2AD1}'), ('\u{2AD3}', '\u{2AD4}'), ('\u{2AD4}', '\u{2AD3}'), ('\u{2AD5}', '\u{2AD6}'), ('\u{2AD6}', '\u{2AD5}'),
    ('\u{2ADE}', '\u{22A6}'), ('\u{2AE3}', '\u{22A9}'), ('\u{2AE4}', '\u{22A8}'), ('\u{2AE5}', '\u{22AB}'), ('\u{2AEC}', '\u{2AED}'), ('\u{2AED}', '\u{2AEC}'),
    ('\u{2AF7}', '\u{2AF8}'), ('\u{2AF8}', '\u{2AF7}'), ('\u{2AF9}', '\u{2AFA}'), ('\u{2AFA}', '\u{2AF9}'), ('\u{2E02}', '\u{2E03}'), ('\u{2E03}', '\u{2E02}'),
    ('\u{2E04}', '\u{2E05}'), ('\u{2E05}', '\u{2E04}'), ('\u{2E09}', '\u{2E0A}'), ('\u{2E0A}', '\u{2E09}'), ('\u{2E0C}', '\u{2E0D}'), ('\u{2E0D}', '\u{2E0C}'),
    ('\u{2E1C}', '\u{2E1D}'), ('\u{2E1D}', '\u{2E1C}'), ('\u{2E20}', '\u{2E21}'), ('\u{2E21}', '\u{2E20}'), ('\u{2E22}', '\u{2E23}'), ('\u{2E23}', '\u{2E22}'),
    ('\u{2E24}', '\u{2E25}'), ('\u{2E25}', '\u{2E24}'), ('\u{2E26}', '\u{2E27}'), ('\u{2E27}', '\u{2E26}'), ('\u{2E28}', '\u{2E29}'), ('\u{2E29}', '\u{2E28}'),
    ('\u{3008}', '\u{3009}'), ('\u{3009}', '\u{3008}'), ('\u{300A}', '\u{300B}'), ('\u{300B}', '\u{300A}'), ('\u{300C}', '\u{300D}'), ('\u{300D}', '\u{300C}'),
    ('\u{300E}', '\u{300F}'), ('\u{300F}', '\u{300E}'), ('\u{3010}', '\u{3011}'), ('\u{3011}', '\u{3010}'), ('\u{3014}', '\u{3015}'), ('\u{3015}', '\u{3014}'),
    ('\u{3016}', '\u{3017}'), ('\u{3017}', '\u{3016}'), ('\u{3018}', '\u{3019}'), ('\u{3019}', '\u{3018}'), ('\u{301A}', '\u{301B}'), ('\u{301B}', '\u{301A}'),
    ('\u{FE59}', '\u{FE5A}'), ('\u{FE5A}', '\u{FE59}'), ('\u{FE5B}', '\u{FE5C}'), ('\u{FE5C}', '\u{FE5B}'), ('\u{FE5D}', '\u{FE5E}'), ('\u{FE5E}', '\u{FE5D}'),
    ('\u{FE64}', '\u{FE65}'), ('\u{FE65}', '\u{FE64}'), ('\u{FF08}', '\u{FF09}'), ('\u{FF09}', '\u{FF08}'), ('\u{FF1C}', '\u{FF1E}'), ('\u{FF1E}', '\u{FF1C}'),
    ('\u{FF3B}', '\u{FF3D}'), ('\u{FF3D}', '\u{FF3B}'), ('\u{FF5B}', '\u{FF5D}'), ('\u{FF5D}', '\u{FF5B}'), ('\u{FF5F}', '\u{FF60}'), ('\u{FF60}', '\u{FF5F}'),
    ('\u{FF62}', '\u{FF63}'), ('\u{FF63}', '\u{FF62}'),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mirror_table_is_in_order_and_each_mapping_goes_both_ways() {
        assert!(MIRRORED.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(MIRRORED.iter().all(|&(from, to)| mirrored(to) == from));
        assert_eq!(mirrored('a'), 'a');
        assert_eq!(mirrored('\u{2220}'), '\u{2220}');
        assert_eq!(mirrored('\u{1f600}'), '\u{1f600}');
    }
}
