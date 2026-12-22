//! The times of a message, drawn as a browser's network panel draws those of a request: every step
//! on one axis from the message's origin, a bar as long as the step took, a dot where an output was
//! reached. An open row has the whole chart. A row that is not open has a small one, on an axis all
//! the rows share, so that a slow message stands out.
use super::log_page::{LINE, fit};
use super::*;
use crate::io_flow::{Part, Step, Timing, Trace, format_ms};
use crate::resources_page::draw_hatch;
use cpui::accesskit::Role;
use cpui::{Color, Font, Painter, Sizing};
use ng::log as words;
use segal_cpui::SegalPalette;

/// No axis is shorter, so that a message that took a few ms does not look slow.
const AT_LEAST: u64 = 100;
/// The rows' small charts cover no more, so that one very slow message does not shrink the others'
/// bars to nothing. Its own is broken off.
const AT_MOST: u64 = 3_000;
/// Space between the names, the bars and the times.
const GAP: f32 = 12.;
/// The narrowest the bars may be beside their names, at 100% scaling. Below it they go under them.
const BARS_BESIDE: f32 = 100.;
/// The size of a dot, and the height of a bar, at 100% scaling.
const DOT: f32 = 7.;
const BAR: f32 = 8.;

/// The least of `steps`, times a power of ten, that `ms` does not exceed.
fn round_up(ms: u64, steps: &[u64]) -> u64 {
    let mut ten: u64 = 1;
    loop {
        if let Some(round) = steps.iter().map(|n| ten.saturating_mul(*n)).find(|round| *round >= ms) {
            return round;
        }
        ten = ten.saturating_mul(10);
    }
}

/// The ms the rows' small charts cover. It goes up in steps, so that a new message seldom changes
/// the others' bars.
pub(super) fn shared_span<'a>(traces: impl Iterator<Item = &'a Trace>) -> u64 {
    round_up(traces.filter_map(Trace::total).fold(AT_LEAST, u64::max).min(AT_MOST), &[10, 15, 20, 30, 50, 70])
}

/// The colors are those of the same work on the Resources page: speech.cpp's, translation's and the
/// voice changer's. What the app itself takes is gray, and waiting is a gray outline.
fn color(palette: &SegalPalette, part: Part) -> Color {
    match part {
        Part::Recognition | Part::Synthesis => palette.primary,
        Part::Translate => palette.speaker_c,
        Part::Conversion => palette.speaker_b,
        Part::Deliver | Part::Wait | Part::Queue => palette.field_border,
        Part::Chatbox | Part::Speech => palette.text,
    }
}

/// A bar of a step from `x` to `end`. One that took no time is still seen.
fn bar(p: &mut Painter<'_>, palette: &SegalPalette, step: &Step, (x, end): (f32, f32), y: f32, h: f32) {
    let rect = Rect::new(x, y, (end - x).max(2.), h);
    let color = color(palette, step.part);
    if matches!(step.timing, Timing::Guide(..)) {
        p.rect(rect, color.alpha(0.32));
        draw_hatch(p, rect, 6., color.alpha(0.75));
    } else if matches!(step.part, Part::Wait | Part::Queue) && rect.w > 3. {
        for side in [(x, y, rect.w, 1.), (x, y + h - 1., rect.w, 1.), (x, y, 1., h), (x + rect.w - 1., y, 1., h)] {
            p.rect(Rect::new(side.0, side.1, side.2, side.3), color);
        }
    } else {
        p.rounded(rect, (rect.w / 2.).min(2.), color);
    }
}

/// The small chart of a row that is not open: its stages one after another, and its speech, which
/// may begin before they end, below them. A bar that goes on past the axis is broken off at its end.
pub(super) fn strip(p: &mut Painter<'_>, theme: &SegalTheme, rect: Rect, steps: &[Step], span: u64) {
    let right = rect.x + rect.w;
    let at = |ms: u64| rect.x + rect.w * (ms.min(span) as f32 / span as f32);
    let spoken = |step: &Step| matches!(step.part, Part::Queue | Part::Synthesis | Part::Speech | Part::Conversion);
    let lane = (rect.h / 3.).round();
    let two = steps.iter().any(|step| spoken(step) && step.timing.end().is_some());
    let top = if two { rect.y } else { rect.y + ((rect.h - lane) / 2.).round() };
    for (y, below) in [(top, false), (rect.y + rect.h - lane, true)] {
        let mut drawn = rect.x;
        for step in steps.iter().filter(|step| spoken(step) == below) {
            let Some(over) = step.timing.end() else { continue };
            let end = at(over);
            match step.timing {
                // A line of the ground parts two bars.
                Timing::Took(from, _) | Timing::Guide(from, _) if from < span => {
                    let cut = if over > span { 2. * lane } else { 0. };
                    bar(p, &theme.palette, step, (at(from).min(right - cut - 2.), end - cut - 1.), y, lane);
                    if over > span {
                        p.rect(Rect::new(right - lane, y, lane, lane), color(&theme.palette, step.part));
                    }
                }
                // An output reached after the bars are over ends its lane.
                Timing::Reached(_) if end > drawn + 1. => p.rect(Rect::new(end.min(right) - 2., y, 2., lane), theme.palette.text),
                _ => {}
            }
            drawn = drawn.max(end);
        }
    }
}

/// What the chart says of a step: how long it took, when it was reached, or why not.
fn value(step: &Step) -> String {
    match step.timing {
        Timing::Reached(_) => tr!(words::TIME_REACHED, time = step.value()).to_string(),
        _ => step.value(),
    }
}

/// The same in words alone, which also say when it began.
fn spelled(step: &Step) -> String {
    let said = format!("{} {}", step.part.label(), value(step));
    match step.timing {
        Timing::Took(from, _) | Timing::Guide(from, _) if from > 0 => tr!(words::TIME_FROM, step = said, time = format_ms(Some(from))).to_string(),
        _ => said,
    }
}

/// How far apart the marks of an axis are: a round number, for about `count` of them. It is never
/// past the axis, which would leave only the mark at 0.
fn every(span: u64, count: u64) -> u64 {
    (count.max(1)..).map(|count| round_up(span.div_ceil(count), &[1, 2, 5])).find(|every| *every <= span).unwrap_or(span)
}

/// The whole chart, under a heading whose mark says how to read it.
pub(super) fn chart(ui: &mut Ui<'_>, theme: &SegalTheme, steps: &[Step], origin: Option<String>) {
    let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
    let palette = &theme.palette;
    let font = Font::ui(theme.typography.description).tabular_nums();
    let heading = words::TIME_HINT.to_string();
    let mark = (16. * scale).round();
    let width = ui.available_width();
    let fonts = ui.font_system();
    let span = steps.iter().filter_map(|step| step.timing.end()).fold(AT_LEAST, u64::max);
    let label = steps.iter().map(|step| fonts.measure(font, &step.part.label())).fold(fonts.measure(font, &heading) + 6. + mark, f32::max).ceil();
    let values = steps.iter().filter(|step| step.timing.end().is_some()).map(|step| fonts.measure(font, &value(step))).fold(0., f32::max).ceil();
    let tick = fonts.measure(font, &format_ms(Some(span)));
    let dot = DOT * scale;

    let beside = width - label - values - 2. * GAP >= BARS_BESIDE * scale;
    let (left, room) = if beside { (label + GAP, width - label - values - 2. * GAP) } else { (0., width) };
    // The last dot has its place at the end.
    let room = room - dot / 2.;
    let every = every(span, ((room / (tick + 24. * scale)) as u64).min(6));
    let at = |ms: u64| room * (ms as f32 / span as f32);
    let ticks: Vec<u64> = (0..=span / every).map(|n| n * every).collect();

    let text = (font.size * LINE).round();
    let height = (BAR * scale).round();
    let line = if beside { text + (5. * scale).round() } else { text + height + (8. * scale).round() };
    let axis = |ui: &mut Ui<'_>| {
        ui.canvas(Sizing::FILL, text).paint(|p| {
            let (w, _) = p.size();
            let mut free = 0.;
            for &tick in &ticks {
                let words = format_ms(Some(tick));
                let wide = p.measure(font, &words);
                let x = (at(tick) - wide / 2.).min(w - wide).max(0.);
                // Where the marks are close, some of them have no number.
                if x >= free {
                    p.text(font, (x, 0.), &words, palette.description_text);
                    free = x + wide + GAP;
                }
            }
        });
    };
    let read = |ui: &mut Ui<'_>| {
        let guide = steps.iter().any(|step| matches!(step.timing, Timing::Guide(..))).then(|| words::TIME_GUIDE.to_string());
        let hint: Vec<String> = origin.iter().cloned().chain([words::TIME_READ.to_string()]).chain(guide).collect();
        ui.row().when(beside, |row| row.w(label)).gap(6.).items_center().children(|ui| {
            ui.text(&heading).text_size(font.size).line_height(text).text_color(palette.secondary_text);
            info_mark(ui, theme, mark, &hint.join("\n"));
        });
    };
    ui.column().w_fill().children(|ui| {
        if beside {
            ui.row().w_fill().gap(GAP).items_center().children(|ui| {
                read(ui);
                axis(ui);
            });
        } else {
            read(ui);
            axis(ui);
        }
        let said: Vec<String> = steps.iter().map(spelled).collect();
        let bars = ui
            .canvas(Sizing::FILL, line * steps.len() as f32)
            .aria_role(Role::Image)
            .aria_label(said.join(&flow_text::LIST_SEPARATOR.to_string()));
        bars.paint(|p| {
            let (w, _) = p.size();
            let bar_top = |row: usize| {
                let end = (row + 1) as f32 * line;
                (end - height - if beside { (line - height) / 2. } else { 5. * scale }).round()
            };
            for (row, step) in steps.iter().enumerate() {
                let top = bar_top(row);
                // No line of the axis runs through words: names over their bars, or why there is none.
                let (y, h) = if beside { (row as f32 * line, line) } else { (top - 2. * scale, height + 4. * scale) };
                for &tick in ticks.iter().filter(|_| step.timing.end().is_some()) {
                    p.rect(Rect::new((left + at(tick)).round(), y, 1., h), palette.border);
                }
                let words = if beside { (top + (height - text) / 2.).round() } else { top - text };
                let value = value(step);
                let wide = p.measure(font, &value);
                let end = left + step.timing.end().map_or(0., at);
                let room = if beside { label } else { w - wide - GAP };
                fit(p, font, (0., words), room, &step.part.label(), palette.secondary_text);
                p.text(font, (w - wide, words), &value, if step.timing.end().is_some() { palette.text } else { palette.secondary_text });
                match step.timing {
                    Timing::Took(from, _) | Timing::Guide(from, _) => bar(p, palette, step, (left + at(from), end), top, height),
                    Timing::Reached(_) => {
                        let middle = top + (height / 2.).floor();
                        p.rect(Rect::new(left, middle, end - left, 1.), palette.field_border);
                        p.rounded(Rect::new(end - dot / 2., middle + 0.5 - dot / 2., dot, dot), dot / 2., color(palette, step.part));
                    }
                    Timing::NotReached(_) => {}
                }
            }
        });
    });
}

/// An info mark as a heading has: its hint opens under the pointer and with the keyboard on it.
fn info_mark(ui: &mut Ui<'_>, theme: &SegalTheme, side: f32, hint: &str) {
    let color = theme.palette.description_text;
    let mark = ui
        .canvas(side, side)
        .rounded(side / 2.)
        .focusable()
        .aria_role(Role::Button)
        .aria_label(words::TIME_HINT.to_string())
        .aria_description(hint)
        .paint(|p| {
            let lit = p.response().focused() || p.response().hovered();
            let color = if lit { p.theme().foreground } else { color };
            p.icon(IconName::Info, Rect::new(0., 0., side, side), color);
        });
    ui.tooltip(&mark, hint);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_axis_of_the_rows_goes_up_in_steps_and_holds_the_longest_message() {
        assert_eq!([0, 1, 2, 3, 6, 100, 101, 4001].map(|ms| round_up(ms, &[1, 2, 5])), [1, 1, 2, 5, 10, 100, 200, 5000]);
        assert_eq!(round_up(u64::MAX, &[1, 2, 5]), u64::MAX);
        let trace = |ms: u64| Trace::parse(&json!({ "id": "a", "input": "chat", "stages": { "deliver": ms }, "outputs": {} })).unwrap();
        assert_eq!(shared_span([].into_iter()), 100, "with nothing measured");
        assert_eq!(shared_span([trace(3)].iter()), 100, "a few ms do not fill the axis");
        assert_eq!(shared_span([trace(3), trace(640), trace(195)].iter()), 700);
        assert_eq!(shared_span([trace(3), trace(30_000)].iter()), AT_MOST, "one very slow message leaves the others their bars");
    }

    #[test]
    fn an_axis_has_a_mark_beside_the_one_at_its_start() {
        for span in (100..6_000).step_by(7).chain([u64::MAX]) {
            for count in 0..=6 {
                let every = every(span, count);
                assert!((1..=span).contains(&every) && span / every <= 12, "{every} of {span}, for {count}");
            }
        }
        assert_eq!((every(450, 2), every(1_177, 6), every(1_177, 1)), (200, 200, 1_000));
    }
}
