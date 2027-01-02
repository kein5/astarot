//! The times of a message, drawn as a browser's network panel draws those of a request: each
//! output of the message and what led up to it on one axis from the message's origin. An open row
//! has the whole chart. A row that is not open has a strip, on an axis all the rows share, so that
//! a slow message stands out.
use super::*;
use crate::io_flow::{Part, Step, Timing, Trace, format_ms};
use cpui::accesskit::Role;
use cpui::{Color, Painter};
use ng::log as words;
use segal_cpui::{SegalPalette, SpanKind, Waterfall, WaterfallLane, WaterfallSpan, shared_axis, waterfall_strip};
use std::collections::BTreeMap;

/// No axis is shorter, so that a message that took a few ms does not look slow.
const AT_LEAST: u64 = 100;
/// The rows' strips cover no more, so that one very slow message does not shrink the others' bars
/// to nothing. Its own is broken off.
const AT_MOST: u64 = 3_000;

/// The ms the rows' strips cover.
pub(super) fn shared_span<'a>(traces: impl Iterator<Item = &'a Trace>) -> u64 {
    shared_axis(traces.filter_map(Trace::total).fold(AT_LEAST, u64::max).min(AT_MOST))
}

/// The steps by the lane they are drawn in. An output has the way to it in its lane, and a wait is
/// in the lane of what waited. An output that was not reached has only the reason, so handing the
/// message over is then a lane of its own.
fn lanes(steps: &[Step]) -> BTreeMap<Part, Vec<&Step>> {
    let took = |part: Part| steps.iter().any(|step| step.part == part && step.timing.end().is_some());
    let deliver = if took(Part::Chatbox) { Part::Chatbox } else { Part::Deliver };
    let mut lanes = BTreeMap::<_, Vec<_>>::new();
    for step in steps {
        let lane = match step.part {
            Part::Wait if took(Part::Translate) => Part::Translate,
            Part::Wait if took(Part::Deliver) => deliver,
            Part::Deliver => deliver,
            Part::Queue | Part::Synthesis => Part::Speech,
            part => part,
        };
        lanes.entry(lane).or_default().push(step);
    }
    lanes
}

/// The colors are those of the same work on the Resources page: speech.cpp's, chat reading's,
/// translation's and the voice changer's. What the app itself takes is gray.
fn color(palette: &SegalPalette, part: Part) -> Color {
    match part {
        Part::Recognition | Part::Synthesis => palette.primary,
        Part::Reading => palette.speaker_d,
        Part::Translate => palette.speaker_c,
        Part::Conversion => palette.speaker_b,
        _ => palette.field_border,
    }
}

/// The bar of a step that took time.
fn span<'a>(palette: &SegalPalette, step: &Step, label: &'a str) -> Option<WaterfallSpan<'a>> {
    let (kind, start) = match step.timing {
        Timing::Took(from, _) if matches!(step.part, Part::Wait | Part::Queue) => (SpanKind::Wait, from),
        Timing::Took(from, _) => (SpanKind::Work, from),
        Timing::Guide(from, _) => (SpanKind::Estimate, from),
        Timing::Reached(_) | Timing::NotReached(_) => return None,
    };
    Some(WaterfallSpan { kind, start, end: step.timing.end()?, color: color(palette, step.part), label })
}

/// When the last step was over.
fn whole(steps: &[Step]) -> u64 {
    steps.iter().filter_map(|step| step.timing.end()).max().unwrap_or(0)
}

/// Whether a step is a wait or the handover of the message and was over in no time beside the rest of
/// the way. What followed it then says it all.
fn passing(step: &Step, whole: u64) -> bool {
    matches!(step.part, Part::Wait | Part::Queue | Part::Deliver)
        && matches!(step.timing, Timing::Took(_, ms) if ms < whole.max(AT_LEAST) / 10)
}

/// The strip of a row that is not open.
pub(super) fn strip(p: &mut Painter<'_>, theme: &SegalTheme, rect: Rect, steps: &[Step], axis: u64) {
    let whole = whole(steps);
    let bars = |lane: &Vec<&Step>| lane.iter().filter(|step| !passing(step, whole)).filter_map(|step| span(&theme.palette, step, "")).collect();
    let lanes: Vec<Vec<_>> = lanes(steps).values().map(bars).collect();
    let lanes: Vec<_> = lanes.iter().map(Vec::as_slice).collect();
    let reached = |step: &Step| if let Timing::Reached(at) = step.timing { Some(at) } else { None };
    waterfall_strip(p, theme, rect, &lanes, steps.iter().filter_map(reached).max(), axis);
}

/// What the chart says of a lane.
struct Said {
    name: String,
    /// A few words for each of its steps.
    steps: Vec<String>,
    /// All of it, with when each step began.
    detail: String,
}

fn said(lane: Part, steps: &[&Step], whole: u64) -> Said {
    let name = if lane == Part::Conversion { flow_text::CONVERSION.to_string() } else { lane.label() };
    let value = |step: &Step| match step.timing {
        Timing::Reached(_) if step.part == Part::Speech => tr!(words::TIME_SPOKEN, time = step.value()).to_string(),
        Timing::Reached(_) => tr!(words::TIME_SENT, time = step.value()).to_string(),
        Timing::Guide(..) => tr!(words::TIME_ABOUT, time = step.value()).to_string(),
        // The lane's name says what it was.
        _ if step.part == lane => step.value(),
        _ => format!("{} {}", step.part.label(), step.value()),
    };
    let short = |step: &&Step| match step.timing {
        _ if step.part != lane && passing(step, whole) => String::new(),
        // A wait stands in the lane of what waited.
        Timing::Took(..) if step.part == Part::Queue => format!("{} {}", Part::Wait.label(), step.value()),
        _ => value(step),
    };
    let long = |step: &&Step| match step.timing {
        Timing::Took(from, _) | Timing::Guide(from, _) if from > 0 => {
            tr!(words::TIME_FROM, step = value(step), time = format_ms(Some(from))).to_string()
        }
        _ => value(step),
    };
    let detail = steps.iter().map(long).collect::<Vec<_>>().join(&flow_text::LIST_SEPARATOR.to_string());
    Said { steps: steps.iter().map(short).collect(), detail: tr!(words::TIME_LANE, name = name.as_str(), steps = detail).to_string(), name }
}

/// The whole chart, under a heading that says where 0 is and has a mark with how to read it.
pub(super) fn chart(ui: &mut Ui<'_>, theme: &SegalTheme, steps: &[Step], trace: Option<&Trace>) {
    let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
    let small = theme.typography.description;
    let heading = words::TIME_HINT.to_string();
    let guide = steps.iter().any(|step| matches!(step.timing, Timing::Guide(..))).then(|| words::TIME_GUIDE.to_string());
    let origin = trace.and_then(Trace::origin_words);
    let hint: Vec<String> = origin.into_iter().chain([words::TIME_READ.to_string()]).chain(guide).collect();

    let whole = whole(steps);
    let said: Vec<_> = lanes(steps).into_iter().map(|(lane, steps)| (said(lane, &steps, whole), steps)).collect();
    let spans: Vec<Vec<_>> = said
        .iter()
        .map(|(said, steps)| steps.iter().zip(&said.steps).filter_map(|(step, label)| span(&theme.palette, step, label)).collect())
        .collect();
    let rows: Vec<_> = said
        .iter()
        .zip(&spans)
        .map(|((said, steps), spans)| {
            let mut row = WaterfallLane { name: &said.name, spans, detail: &said.detail, ..Default::default() };
            for (step, label) in steps.iter().zip(&said.steps) {
                match step.timing {
                    Timing::Reached(at) => row.mark = Some((at, label)),
                    Timing::NotReached(_) => row.note = label,
                    _ => {}
                }
            }
            row
        })
        .collect();
    ui.column().w_fill().gap(6. * scale).children(|ui| {
        ui.flow().w_fill().gap(8. * scale).gap_y(2. * scale).items_center().children(|ui| {
            ui.row().gap(6. * scale).items_center().children(|ui| {
                ui.text(&heading).text_size(small).text_color(theme.palette.secondary_text);
                info_mark(ui, theme, (16. * scale).round(), &words::TIME_HINT.to_string(), &hint.join("\n"));
            });
            if let Some(origin) = trace.and_then(|trace| trace.origin_in("node_graph.log.time_origin")) {
                ui.text(&origin).text_size(small).text_color(theme.palette.description_text);
            }
        });
        Waterfall { label: &heading, lanes: &rows, least: AT_LEAST, format: &|ms| format_ms(Some(ms)) }.show(ui, theme);
    });
}

/// An info mark as a heading has: its hint opens under the pointer and with the keyboard on it.
pub(super) fn info_mark(ui: &mut Ui<'_>, theme: &SegalTheme, side: f32, name: &str, hint: &str) {
    let color = theme.palette.description_text;
    let mark = ui
        .canvas(side, side)
        .rounded(side / 2.)
        .focusable()
        .aria_role(Role::Button)
        .aria_label(name)
        .aria_description(hint)
        .paint(|p| {
            let lit = p.response().focused() || p.response().hovered();
            let color = if lit { p.theme().foreground } else { color };
            p.icon(IconName::Info, Rect::new(0., 0., side, side), color);
        });
    segal_cpui::tooltip(ui, theme, &mark, hint);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn trace(stages: Value, outputs: Value) -> Trace {
        Trace::parse(&json!({ "id": "a", "input": "voice", "stages": stages, "outputs": outputs })).unwrap()
    }

    #[test]
    fn the_axis_of_the_rows_goes_up_in_steps_and_leaves_out_what_is_very_slow() {
        let trace = |ms: u64| trace(json!({ "deliver": ms }), json!({}));
        assert_eq!(shared_span([].into_iter()), 100, "with nothing measured");
        assert_eq!(shared_span([trace(3)].iter()), 100, "a few ms do not fill the axis");
        assert_eq!(shared_span([trace(3), trace(640), trace(195)].iter()), 700);
        assert_eq!(shared_span([trace(3), trace(30_000)].iter()), AT_MOST, "one very slow message leaves the others their bars");
    }

    #[test]
    fn a_lane_has_the_way_to_its_output_and_a_wait_is_with_what_waited() {
        let parts = |stages, outputs| {
            let steps = trace(stages, outputs).steps();
            lanes(&steps).into_iter().map(|(lane, steps)| (lane, steps.iter().map(|step| step.part).collect::<Vec<_>>())).collect::<Vec<_>>()
        };
        use Part::*;
        let all = json!({ "recognition": 90, "wait": 5, "translate": 200, "deliver": 10 });
        let spoken = json!({ "state": "playing", "at_ms": 800, "asked_ms": 420, "synthesis_ms": 300, "converted": true, "conversion_ms": 100 });
        assert_eq!(
            parts(all.clone(), json!({ "chatbox": { "state": "sent", "at_ms": 300 }, "speech": spoken })),
            [
                (Recognition, vec![Recognition]),
                (Translate, vec![Wait, Translate]),
                (Chatbox, vec![Deliver, Chatbox]),
                (Speech, vec![Queue, Synthesis, Speech]),
                (Conversion, vec![Conversion]),
            ]
        );
        assert_eq!(
            parts(all, json!({ "chatbox": { "state": "off" }, "speech": { "state": "queued" } })),
            [
                (Recognition, vec![Recognition]),
                (Translate, vec![Wait, Translate]),
                (Deliver, vec![Deliver]),
                (Chatbox, vec![Chatbox]),
                (Speech, vec![Speech]),
            ],
            "an output that was not reached has only the reason"
        );
        assert_eq!(
            parts(json!({ "wait": 5, "deliver": 10 }), json!({ "chatbox": { "state": "sent", "at_ms": 12 } })),
            [(Chatbox, vec![Wait, Deliver, Chatbox])],
            "without a translation"
        );
        assert_eq!(parts(json!({ "wait": 5 }), json!({})), [(Wait, vec![Wait])]);
        assert_eq!(
            parts(json!({ "reading": 80, "wait": 5, "translate": 200, "deliver": 10 }), json!({})),
            [(Reading, vec![Reading]), (Translate, vec![Wait, Translate]), (Deliver, vec![Deliver])],
            "what others wrote goes to no output of its own"
        );
    }
}
