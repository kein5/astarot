//! A waterfall chart: what ran when, with one lane per task on an axis of time they all share, as
//! the network panel of a browser shows requests.
//!
//! [`Waterfall`] is the whole chart. [`waterfall_strip`] is the same in the height of a line of
//! text, for a row of a list: give every row the axis of [`shared_axis`], so that the slow ones
//! stand out. For steps without times, use [`step_meter`](crate::step_meter()).

use cpui::accesskit::Role;
use cpui::{Color, Font, LineCap, Painter, Path, Rect, Response, Sizing, StrokeStyle, Ui};

use crate::compact_text::centered_line_top;
use crate::{SegalPalette, SegalTheme, Step, contrast_ratio, sentence_prefix};

/// The narrowest the bars may be beside the names at 100% scaling. Below it the names go above.
const BESIDE: f32 = 180.;
/// The diameter of a mark at 100% scaling.
const MARK: f32 = 8.;
/// How small the words after the bars may make them.
const LEAST_SHARE: f32 = 0.4;
/// The opacity of an estimate too small for its outline.
const FAINT: f32 = 0.45;

/// What a span of a lane stands for, which decides how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    /// Work: a filled bar.
    Work,
    /// The time before the work: a dotted line, and a thin one in a strip.
    Wait,
    /// Work whose time was not measured: a dashed outline, and a faint bar in a strip.
    Estimate,
}

/// A stretch of time in a lane. The chart counts in whole units and leaves it to the caller what
/// a unit is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterfallSpan<'a> {
    pub kind: SpanKind,
    pub start: u64,
    pub end: u64,
    /// The fill of a bar. A wait has the color of the chart's lines instead.
    pub color: Color,
    /// A few words on the span, such as how long it took. A bar too short for them has them
    /// after it. A wait too short leaves them to [`WaterfallLane::detail`].
    pub label: &'a str,
}

/// One task: its name and what it did when.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WaterfallLane<'a> {
    pub name: &'a str,
    /// In the order of their starts.
    pub spans: &'a [WaterfallSpan<'a>],
    /// When the task's result was there, and words for it.
    pub mark: Option<(u64, &'a str)>,
    /// Why there is nothing to draw, for a lane without spans and without a mark.
    pub note: &'a str,
    /// The lane in full sentences with every time in it: the tooltip, and what assistive
    /// technology reads.
    pub detail: &'a str,
}

impl WaterfallLane<'_> {
    fn end(&self) -> Option<u64> {
        self.spans.iter().map(|span| span.end).chain(self.mark.map(|(at, _)| at)).max()
    }
}

/// A chart of lanes on one axis that begins at 0.
///
/// The pointer shows the time under it on the axis, and the lane under it in full. With the
/// keyboard on the chart its tooltip has all the lanes.
///
/// Where the bars and the words beside them have too little room, the names and the words go on a
/// line above each bar.
///
/// ```
/// use segal_cpui::{SegalTheme, SpanKind, Waterfall, WaterfallLane, WaterfallSpan};
/// let theme = SegalTheme::default();
/// cpui::doctest::show(move |ui| {
///     let load = [WaterfallSpan {
///         kind: SpanKind::Work,
///         start: 0,
///         end: 120,
///         color: theme.palette.primary,
///         label: "120 ms",
///     }];
///     let lanes = [WaterfallLane { name: "Load", spans: &load, detail: "Load: 0 to 120 ms", ..Default::default() }];
///     Waterfall { label: "Start-up", lanes: &lanes, least: 100, format: &|ms| format!("{ms} ms") }.show(ui, &theme);
/// });
/// ```
#[derive(Clone, Copy)]
pub struct Waterfall<'a> {
    /// The chart's name for assistive technology.
    pub label: &'a str,
    pub lanes: &'a [WaterfallLane<'a>],
    /// No axis is shorter, so that a task of a few units does not look slow.
    pub least: u64,
    /// A time on the axis in words.
    pub format: &'a dyn Fn(u64) -> String,
}

impl Waterfall<'_> {
    /// Fills the width of its container and is as tall as its lanes.
    pub fn show(self, ui: &mut Ui<'_>, theme: &SegalTheme) -> Response {
        let layout = Layout::new(ui, theme, &self);
        let details: Vec<_> = self.lanes.iter().map(|lane| lane.detail).filter(|detail| !detail.is_empty()).collect();
        let pointer = ui.pointer();
        let fonts = ui.font_system().clone();
        let chart = ui
            .canvas(Sizing::FILL, layout.height(self.lanes.len()))
            .rounded(theme.radii.control)
            .focusable()
            .track_pointer()
            .aria_role(Role::Image)
            .aria_label(self.label)
            .aria_description(details.join("\n"))
            .paint(|p| {
                let (hovered, rect) = (p.response().hovered(), p.response().rect());
                let at = pointer.filter(|_| hovered).map(|(x, y)| (x - rect.x, y - rect.y));
                let (palette, radius, ground) = (&theme.palette, theme.radii.control, theme.palette.canvas);
                self.paint(&mut Chart { p, fonts: &fonts, palette, layout: &layout, radius, ground }, at);
            });
        let under = pointer.filter(|_| chart.hovered()).and_then(|(_, y)| layout.lane(y - chart.rect().y));
        match under.and_then(|lane| self.lanes.get(lane)) {
            // The keyboard is on the whole chart, wherever the pointer was left.
            _ if chart.focus_ring() > 0. => ui.tooltip(&chart, details.join("\n")),
            Some(lane) if !lane.detail.is_empty() => ui.tooltip(&chart, lane.detail),
            _ => {}
        }
        chart
    }

    fn paint(&self, chart: &mut Chart<'_, '_>, pointer: Option<(f32, f32)>) {
        let Chart { layout, palette, .. } = *chart;
        let Layout { scale, pad, .. } = *layout;
        let (w, h) = chart.p.size();
        let radius = chart.radius;
        chart.p.rounded(Rect::new(0., 0., w, h), radius, palette.canvas);
        let under = pointer.and_then(|(_, y)| layout.lane(y)).filter(|&lane| lane < self.lanes.len());
        let lit = tint_of(palette);
        if let Some(lane) = under {
            let inset = pad / 2.;
            let row = Rect::new(inset, layout.top(lane), w - 2. * inset, layout.row);
            chart.p.rounded(row, (radius - 2.).max(0.), lit);
        }
        let cursor = pointer.filter(|&(x, _)| x >= layout.left && x <= w - pad);
        let cursor = cursor.map(|(x, _)| {
            let words = (self.format)(((x - layout.left) as f64 / layout.unit).round() as u64);
            let wide = chart.measure(&words) + 12. * scale;
            let left = (x - wide / 2.).min(w - pad - wide).max(layout.left.min(w - pad - wide));
            (x, words, left..left + wide)
        });
        self.paint_axis(chart, cursor.as_ref().map(|(_, _, pill)| pill.clone()));
        for (row, lane) in self.lanes.iter().enumerate() {
            chart.ground = if under == Some(row) { lit } else { palette.canvas };
            chart.lane(row, lane);
        }
        if let Some((x, words, pill)) = cursor {
            let (y, tall) = (layout.axis(), layout.line);
            chart.p.rect(Rect::new(x.round(), y, scale.round(), h - pad / 2. - y), palette.description_text);
            let rect = Rect::new(pill.start, y - tall / 2., pill.end - pill.start, tall);
            chart.p.rounded(rect, 4. * scale, palette.surface_elevated);
            chart.line((pill.start + 6. * scale, y), &words, palette.text);
        }
    }

    /// A line for each round time, and the time where there is room for it: not beside another,
    /// and not under the pointer's.
    fn paint_axis(&self, chart: &mut Chart<'_, '_>, taken: Option<std::ops::Range<f32>>) {
        let Chart { layout, palette, .. } = *chart;
        let Layout { scale, pad, left, unit, .. } = *layout;
        let right = chart.p.size().0 - pad;
        let reach = ((right - left) as f64 / unit) as u64;
        let every = every(reach, ((right - left) / (layout.tick + 24. * scale)) as u64);
        let mut free = f32::MIN;
        for n in 0..=reach / every {
            let units = n * every;
            let at = chart.x(units);
            let color = palette.border.alpha(if n == 0 { 1. } else { 0.6 });
            for (top, bottom) in layout.grid(self.lanes.len()) {
                chart.p.rect(Rect::new(at.round(), top, scale.round(), bottom - top), color);
            }
            let words = (self.format)(units);
            let wide = chart.measure(&words);
            let start = if n == 0 { left } else { (at - wide / 2.).max(left).min(right - wide) };
            if start >= free {
                if !taken.as_ref().is_some_and(|taken| start < taken.end && start + wide > taken.start) {
                    chart.line((start, layout.axis()), &words, palette.description_text);
                }
                free = start + wide + 16. * scale;
            }
        }
    }
}

/// What it takes to paint one lane.
struct Chart<'c, 'p> {
    p: &'c mut Painter<'p>,
    fonts: &'c cpui::FontSystem,
    palette: &'c SegalPalette,
    layout: &'c Layout,
    /// The corners of the chart.
    radius: f32,
    /// What is under the lane.
    ground: Color,
}

impl Chart<'_, '_> {
    fn x(&self, units: u64) -> f32 {
        self.layout.left + (units as f64 * self.layout.unit) as f32
    }

    fn measure(&mut self, words: &str) -> f32 {
        self.p.measure(self.layout.font, words)
    }

    /// Words whose capitals have their middle at `at`.
    fn line(&mut self, at: (f32, f32), words: &str, color: Color) {
        let font = self.layout.font;
        self.p.text(font, (at.0, centered_line_top(self.fonts, font, at.1)), words, color);
    }

    /// As much of `words` as `room` holds, with the lines of the chart kept off them. Gives where
    /// they end.
    fn words(&mut self, at: (f32, f32), room: f32, words: &str, color: Color) -> f32 {
        // Where words end at a side of the chart, their width is the room, but for a rounding.
        let words = sentence_prefix(words, room + 0.5, |part| self.measure(part));
        let (wide, tall, air) = (self.measure(&words), self.layout.line, 4. * self.layout.scale);
        self.p.rect(Rect::new(at.0 - air, at.1 - tall / 2., wide + 2. * air, tall), self.ground);
        self.line(at, &words, color);
        at.0 + wide
    }

    fn lane(&mut self, row: usize, lane: &WaterfallLane<'_>) {
        let Self { layout, palette, .. } = *self;
        let Layout { scale, pad, gap, left, .. } = *layout;
        let right = self.p.size().0 - pad;
        let middle = layout.middle(row);
        let name = (pad, layout.name(row));
        let Some(end) = lane.end() else {
            let note = (lane.note, palette.description_text);
            if layout.beside {
                self.words(name, left - pad - gap, lane.name, palette.secondary_text);
                self.words((left, middle), right - left, note.0, note.1);
            } else {
                self.heading(name, lane.name, vec![note]);
            }
            return;
        };
        for span in lane.spans {
            // A mark on a bar no wider than itself says all there is to see.
            let hidden = lane.mark.is_some() && layout.wide(span) < 1.5 * MARK * scale;
            if span.kind != SpanKind::Work || !hidden {
                self.span(middle, span);
            }
        }
        let mut after = self.x(end);
        if let Some((at, _)) = lane.mark {
            let (x, r) = (self.x(at), MARK * scale / 2.);
            for (r, color) in [(r + 2. * scale, self.ground), (r, palette.text)] {
                self.p.rounded(Rect::new(x - r, middle - r, 2. * r, 2. * r), r, color);
            }
            after = after.max(x + r);
        }
        if layout.beside {
            self.words(name, left - pad - gap, lane.name, palette.secondary_text);
            after += 8. * scale;
            for (words, color) in layout.after(lane, palette, |words| self.p.measure(layout.font, words)) {
                after = self.words((after, middle), right + pad / 2. - after, words, color) + gap;
            }
            return;
        }
        let words = layout.after(lane, palette, |words| self.p.measure(layout.font, words));
        self.heading(name, lane.name, words);
    }

    /// The line above the bars of a lane: its name at the start and all its words at the end. When
    /// it is full the first of them go, as the mark says the most.
    fn heading(&mut self, at: (f32, f32), name: &str, mut words: Vec<(&str, Color)>) {
        let (gap, right) = (self.layout.gap, self.p.size().0 - self.layout.pad);
        let named = self.words(at, right - at.0, name, self.palette.secondary_text) + gap;
        let mut wide: Vec<f32> = words.iter().map(|(words, _)| self.measure(words) + gap).collect();
        while words.len() > 1 && wide.iter().sum::<f32>() - gap > right - named {
            words.remove(0);
            wide.remove(0);
        }
        let mut x = (right + gap - wide.iter().sum::<f32>()).max(named);
        for (words, color) in words {
            x = self.words((x, at.1), right - x, words, color) + gap;
        }
    }

    fn span(&mut self, middle: f32, span: &WaterfallSpan<'_>) {
        let Self { layout, palette, .. } = *self;
        let Layout { scale, bar, beside, .. } = *layout;
        let (start, wide) = (self.x(span.start), layout.wide(span));
        let rect = Rect::new(start, middle - bar / 2., wide.max(3. * scale), bar);
        let radius = (rect.w / 2.).min(4. * scale).min(bar / 2.);
        let words = self.measure(span.label);
        match span.kind {
            SpanKind::Wait => {
                let y = middle.round() - 0.5;
                let mut dots = Path::new();
                let mut dotted = |from: f32, to: f32| {
                    if to - from > 2. * scale {
                        dots.move_to(from, y).line_to(to, y);
                    }
                };
                let said = beside && !span.label.is_empty() && wide >= words + 40. * scale;
                let from = start + (wide - words) / 2.;
                if said {
                    dotted(start + 3. * scale, from - 8. * scale);
                    dotted(from + words + 8. * scale, start + wide - 3. * scale);
                } else {
                    dotted(start + 3. * scale, start + wide - 3. * scale);
                }
                let style = StrokeStyle::new(1.5 * scale).cap(LineCap::Round);
                self.p.stroke_path(&dots, style.dash(&[0.01, 5. * scale], 0.), palette.description_text);
                if said {
                    self.words((from, middle), words, span.label, palette.secondary_text);
                }
                return;
            }
            SpanKind::Work => self.p.rounded(rect, radius, span.color),
            // Dashes need a side to go along.
            SpanKind::Estimate if rect.w < 12. * scale => self.p.rounded(rect, radius, span.color.alpha(FAINT)),
            SpanKind::Estimate => {
                self.p.rounded(rect, radius, span.color.alpha(0.16));
                let style = StrokeStyle::new(scale.round());
                self.p.stroke_path(&outline(rect, radius), style.dash(&[4. * scale, 3. * scale], 0.), span.color);
            }
        }
        if layout.holds(span, words) {
            let ink = if span.kind == SpanKind::Work { ink_on(palette, span.color) } else { palette.text };
            self.line((start + 8. * scale, middle), span.label, ink);
        }
    }
}

/// The ground of the lane under the pointer.
fn tint_of(palette: &SegalPalette) -> Color {
    crate::tint_over(palette.surface_elevated.alpha(0.5), palette.canvas)
}

/// The ink of the theme that reads best on `fill`.
fn ink_on(palette: &SegalPalette, fill: Color) -> Color {
    let dark = palette.neutral.get(Step::S900);
    if contrast_ratio(dark, fill) >= contrast_ratio(palette.text, fill) { dark } else { palette.text }
}

fn outline(rect: Rect, radius: f32) -> Path {
    let (l, t, r, b) = (rect.x + 0.5, rect.y + 0.5, rect.x + rect.w - 0.5, rect.y + rect.h - 0.5);
    let c = radius.min((r - l) / 2.).max(0.);
    let mut path = Path::new();
    path.move_to(l + c, t).line_to(r - c, t).quad_to(r, t, r, t + c).line_to(r, b - c).quad_to(r, b, r - c, b);
    path.line_to(l + c, b).quad_to(l, b, l, b - c).line_to(l, t + c).quad_to(l, t, l + c, t).close();
    path
}

/// Where everything of a chart goes.
#[derive(Clone, Copy)]
struct Layout {
    font: Font,
    scale: f32,
    pad: f32,
    gap: f32,
    /// Where time 0 is, and the px of one unit of time.
    left: f32,
    unit: f64,
    /// Whether the names are beside the bars, not above them.
    beside: bool,
    /// The heights of a line of words, of a lane and of its bars.
    line: f32,
    row: f32,
    bar: f32,
    /// The width of a time on the axis.
    tick: f32,
}

impl Layout {
    fn new(ui: &mut Ui<'_>, theme: &SegalTheme, chart: &Waterfall<'_>) -> Self {
        let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
        let font = Font::ui(theme.typography.description).tabular_nums();
        let width = ui.available_width();
        let fonts = ui.font_system();
        let (pad, gap) = (12. * scale, 16. * scale);
        let names = chart.lanes.iter().map(|lane| fonts.measure(font, lane.name)).fold(0., f32::max).ceil();
        let line = (font.size * 1.5).round();
        let longest = chart.lanes.iter().filter_map(WaterfallLane::end).max().unwrap_or(0).max(chart.least).max(1);
        let tick = fonts.measure(font, &(chart.format)(longest));
        let left = pad + names + gap;
        let room = width - pad - left;
        let row = line + (10. * scale).round();
        let unit = room.max(1.) as f64 / longest as f64;
        let mut layout = Self { font, scale, pad, gap, left, unit, beside: true, line, row, bar: line, tick };
        // The words after a lane have their room too, so the bars give way. Shorter bars hold
        // fewer words, so this takes a few rounds.
        for _ in 0..4 {
            let mut unit = layout.unit;
            for lane in chart.lanes {
                let words = layout.after(lane, &theme.palette, |words| fonts.measure(font, words));
                let Some(end) = lane.end().filter(|&end| end > 0 && !words.is_empty()) else { continue };
                let wide: f32 = words.iter().map(|(words, _)| fonts.measure(font, words) + gap).sum();
                let taken = 8. * scale + MARK * scale / 2. + wide - gap;
                unit = unit.min((room - taken).max(0.) as f64 / end as f64);
            }
            if unit >= layout.unit {
                break;
            }
            layout.unit = unit;
        }
        if room >= BESIDE * scale && layout.unit * longest as f64 >= (room * LEAST_SHARE) as f64 {
            return layout;
        }
        let bar = (8. * scale).round();
        let unit = (width - 2. * pad).max(1.) as f64 / longest as f64;
        Self { left: pad, unit, beside: false, row: line + bar + (12. * scale).round(), bar, ..layout }
    }

    fn height(&self, lanes: usize) -> f32 {
        self.top(lanes) + self.pad / 2.
    }

    /// The middle of the times of the axis.
    fn axis(&self) -> f32 {
        (self.pad + self.line) / 2.
    }

    /// The top of a lane's row.
    fn top(&self, row: usize) -> f32 {
        self.pad / 2. + self.line + (4. * self.scale).round() + row as f32 * self.row
    }

    /// The middle of a lane's bars.
    fn middle(&self, row: usize) -> f32 {
        let below = if self.beside { self.row / 2. } else { self.row - self.bar / 2. - 5. * self.scale };
        self.top(row) + below
    }

    /// The middle of its name.
    fn name(&self, row: usize) -> f32 {
        if self.beside { self.middle(row) } else { self.top(row) + self.line / 2. + 3. * self.scale }
    }

    /// From where to where the lines of the axis go: all the way down, or beside the bars alone
    /// when there are words between them.
    fn grid(&self, lanes: usize) -> Vec<(f32, f32)> {
        if self.beside {
            return vec![(self.top(0) - 4. * self.scale, self.height(lanes) - self.pad / 2.)];
        }
        let air = self.bar / 2. + 3. * self.scale;
        (0..lanes).map(|row| (self.middle(row) - air, self.middle(row) + air)).collect()
    }

    fn lane(&self, y: f32) -> Option<usize> {
        let y = y - self.top(0);
        (y >= 0.).then(|| (y / self.row) as usize)
    }

    /// Whether a bar has room for its words.
    fn holds(&self, span: &WaterfallSpan<'_>, words: f32) -> bool {
        self.beside && words > 0. && self.wide(span) >= words + 16. * self.scale
    }

    fn wide(&self, span: &WaterfallSpan<'_>) -> f32 {
        (span.end.saturating_sub(span.start) as f64 * self.unit) as f32
    }

    /// The words of a lane that are not on its bars, and those of its mark. Those of a wait are
    /// among them only above the bars, and only when there is some of it to see.
    fn after<'a>(
        &self,
        lane: &WaterfallLane<'a>,
        palette: &SegalPalette,
        measure: impl Fn(&str) -> f32,
    ) -> Vec<(&'a str, Color)> {
        let spans = lane.spans.iter().filter_map(|span| {
            match span.kind {
                SpanKind::Wait => {
                    (!self.beside && self.wide(span) >= 12. * self.scale).then_some(palette.secondary_text)
                }
                _ => (!self.holds(span, measure(span.label))).then_some(palette.secondary_text),
            }
            .map(|color| (span.label, color))
        });
        spans.chain(lane.mark.map(|(_, words)| (words, palette.text))).filter(|(words, _)| !words.is_empty()).collect()
    }
}

/// The least of `steps`, times a power of ten, that `units` does not exceed.
fn round_up(units: u64, steps: &[u64]) -> u64 {
    let mut ten: u64 = 1;
    loop {
        if let Some(round) = steps.iter().map(|n| ten.saturating_mul(*n)).find(|round| *round >= units) {
            return round;
        }
        ten = ten.saturating_mul(10);
    }
}

/// How far apart the times of an axis are: 1, 2 or 5 times a power of ten, for `count` of them at
/// most. It is never past the axis, which would leave only the 0.
fn every(reach: u64, count: u64) -> u64 {
    let reach = reach.max(1);
    let count = count.clamp(1, 12);
    let round = round_up(reach.div_ceil(count), &[1, 2, 5]);
    if round <= reach { round } else { round_up(reach.div_ceil(2 * count), &[1, 2, 5]).min(reach) }
}

/// An axis for the strips of a list, given the longest of them. It grows in steps, so a new row
/// seldom changes the bars of the others. Limit `longest` first, or one very slow row leaves the
/// others nothing: [`waterfall_strip`] breaks off a bar that goes on past the axis.
pub fn shared_axis(longest: u64) -> u64 {
    round_up(longest.max(1), &[10, 15, 20, 30, 50, 70])
}

/// Draws `lanes` as one bar in `rect`, which shows from 0 to `axis`.
///
/// Work of two lanes at the same time shares the height. Say the times in words beside it: the
/// strip has no accessible name of its own.
pub fn waterfall_strip(
    p: &mut Painter<'_>,
    theme: &SegalTheme,
    rect: Rect,
    lanes: &[&[WaterfallSpan<'_>]],
    mark: Option<u64>,
    axis: u64,
) {
    let palette = &theme.palette;
    let scale = (theme.ui_scaling_percent as f32 / 100.).max(1.);
    let radius = (rect.h / 2.).min(3. * scale);
    p.rounded(rect, radius, palette.track.alpha(0.5));
    let (waits, mut spans): (Vec<&WaterfallSpan<'_>>, Vec<&WaterfallSpan<'_>>) =
        lanes.iter().flat_map(|spans| spans.iter()).partition(|span| span.kind == SpanKind::Wait);
    spans.sort_by_key(|span| span.start);
    let axis = axis.max(1);
    let right = rect.x + rect.w;
    let past = spans.iter().map(|span| span.end).chain(mark).max().is_some_and(|end| end > axis);
    // A bar past the axis is broken off: a gap parts the last bit of it from the rest.
    let (gap, stub) = (2. * scale, 3. * scale);
    let limit = if past { right - gap - stub } else { right };
    let x = |units: u64| rect.x + (rect.w as f64 * (units.min(axis) as f64 / axis as f64)) as f32;

    // A wait is a line where no work runs. As a gap it would make a slow row look quick.
    for wait in waits {
        let mut line = |from: u64, to: u64| {
            let (from, to) = (x(from) + scale, (x(to) - 2. * scale).min(limit));
            if to > from {
                let y = rect.y + ((rect.h - 2. * scale) / 2.).round();
                p.rect(Rect::new(from, y, to - from, 2. * scale), palette.description_text.alpha(0.6));
            }
        };
        let mut from = wait.start;
        for span in spans.iter().filter(|span| span.start < wait.end && span.end > wait.start) {
            line(from, span.start.max(from));
            from = from.max(span.end);
        }
        line(from, wait.end.max(from));
    }
    // Spans that run at the same time, one through another, are a group: each has its own height
    // of the bar for all its length.
    let mut at = 0;
    while let Some(first) = spans.get(at) {
        // When each height is free again.
        let mut free: Vec<u64> = Vec::new();
        let mut group = Vec::new();
        let mut end = first.start;
        for span in spans[at..].iter().take_while(|span| {
            let same = span.start < end || span.start == first.start;
            end = end.max(span.end);
            same
        }) {
            let height = free.iter().position(|&free| free <= span.start).unwrap_or(free.len());
            free.resize(free.len().max(height + 1), 0);
            free[height] = span.end;
            group.push((span, height));
        }
        at += group.len();
        let tall = rect.h / free.len() as f32;
        for (span, height) in group {
            // A line of the ground parts it from what comes next, and from what runs below it.
            let (from, to) = (x(span.start), (x(span.end) - scale).min(limit));
            let to = to.max((from + scale).min(right));
            if to <= from || span.start >= axis {
                continue;
            }
            let below = if height + 1 < free.len() { scale.min(tall / 3.) } else { 0. };
            let bar = Rect::new(from, rect.y + height as f32 * tall, to - from, tall - below);
            let color = if span.kind == SpanKind::Estimate { span.color.alpha(FAINT) } else { span.color };
            p.rounded(bar, radius.min(bar.w / 2.).min(bar.h / 2.), color);
        }
    }
    if past {
        let last = spans.iter().max_by_key(|span| span.end).filter(|span| span.end > axis);
        let color = last.map_or(palette.text, |span| span.color);
        p.rounded(Rect::new(right - stub, rect.y, stub, rect.h), scale, color);
    }
    // A mark that no bar leads up to.
    if let Some(at) = mark.filter(|&at| at <= axis && !spans.iter().any(|span| span.start < at && span.end >= at)) {
        let start = (x(at) - 2. * scale).max(rect.x);
        p.rounded(Rect::new(start, rect.y, 2. * scale, rect.h), scale, palette.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::accesskit::Node;
    use cpui::{App, Context, Key, Offscreen};
    use std::time::{Duration, Instant};

    const MS: &dyn Fn(u64) -> String = &|ms| format!("{ms} ms");

    /// A lane as a test writes it: its name, its spans and its mark.
    type Lane = (&'static str, Vec<(SpanKind, u64, u64, &'static str)>, Option<(u64, &'static str)>);

    struct Demo(SegalTheme, Vec<Lane>);
    impl App for Demo {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let color = self.0.palette.primary;
            let spans: Vec<Vec<_>> = self
                .1
                .iter()
                .map(|(_, spans, _)| {
                    spans
                        .iter()
                        .map(|&(kind, start, end, label)| WaterfallSpan { kind, start, end, color, label })
                        .collect()
                })
                .collect();
            let lanes: Vec<_> = self
                .1
                .iter()
                .zip(&spans)
                .map(|((name, _, mark), spans)| WaterfallLane { name, spans, mark: *mark, note: "Off", detail: name })
                .collect();
            Waterfall { label: "Times", lanes: &lanes, least: 100, format: MS }.show(ui, &self.0);
        }
    }

    fn lanes() -> Vec<Lane> {
        use SpanKind::*;
        vec![
            ("Translate", vec![(Wait, 0, 3, "3 ms"), (Work, 3, 271, "268 ms")], None),
            ("Send", vec![(Work, 271, 282, "11 ms")], Some((280, "sent at 280 ms"))),
            (
                "Speak",
                vec![(Wait, 282, 612, "waits 330 ms"), (Work, 612, 1017, "405 ms")],
                Some((1017, "heard at 1017 ms")),
            ),
            ("Change", vec![(Estimate, 1017, 1177, "about 160 ms")], None),
            ("Save", vec![], None),
        ]
    }

    struct Stage(Context, Offscreen, Demo);
    impl Stage {
        fn new(scale: i64, width: f32, lanes: Vec<Lane>) -> Self {
            let theme = SegalTheme::default().with_ui_scaling(scale).with_reduced_motion(true);
            let ctx = Context::new(theme.to_cpui_theme());
            let mut stage = Self(ctx, Offscreen::new(width, 700., 1.).unwrap(), Demo(theme, lanes));
            stage.frame();
            stage
        }
        fn frame(&mut self) {
            for _ in 0..3 {
                self.0.frame(&mut self.1, &mut self.2);
            }
        }
        fn chart(&self) -> Node {
            let nodes = self.0.accessibility().nodes;
            nodes.into_iter().map(|(_, node)| node).find(|node| node.role() == Role::Image).unwrap()
        }
        fn pixels(&mut self) -> Vec<u32> {
            self.1.snapshot().pixels.to_vec()
        }
        /// The columns of the row of pixels at `y` that have `color`: the first and the last.
        fn run(&mut self, y: f32, color: Color) -> Option<(usize, usize)> {
            let shot = self.1.snapshot();
            let byte = |v: f32| (v * 255.).round() as i32;
            let same = |pixel: u32| {
                let [_, r, g, b] = pixel.to_be_bytes();
                [(r, color.r), (g, color.g), (b, color.b)].iter().all(|&(a, b)| (i32::from(a) - byte(b)).abs() <= 2)
            };
            let row = &shot.pixels[y as usize * shot.width as usize..][..shot.width as usize];
            Some((row.iter().position(|&pixel| same(pixel))?, row.iter().rposition(|&pixel| same(pixel))?))
        }
    }

    #[test]
    fn the_chart_names_itself_and_says_every_lane_in_full() {
        let chart = Stage::new(100, 800., lanes()).chart();
        assert_eq!(chart.label(), Some("Times"));
        assert_eq!(chart.description(), Some("Translate\nSend\nSpeak\nChange\nSave"));
    }

    #[test]
    fn a_bar_is_as_long_as_its_time_and_stays_inside_the_chart() {
        for (scale, width) in [(100, 860.), (100, 420.), (100, 240.), (200, 860.), (200, 420.), (40, 420.)] {
            let first = ("Translate", vec![(SpanKind::Work, 0, 400, "400 ms")], None);
            let last = ("Speak", vec![(SpanKind::Work, 400, 1000, "600 ms")], Some((1000, "heard at 1000 ms")));
            let mut stage = Stage::new(scale, width, vec![first, last]);
            let color = stage.2.0.palette.primary;
            let bounds = stage.chart().bounds().unwrap();
            assert!(bounds.x1 <= width as f64, "{scale}% in {width}");
            let bars: Vec<_> = (0..bounds.y1 as usize).filter_map(|y| stage.run(y as f32, color)).collect();
            // The widest line of a bar is its middle.
            let wide = |start: bool| {
                bars.iter().filter(|bar| (bar.0 < bars[0].0 + 8) == start).max_by_key(|bar| bar.1 - bar.0)
            };
            let (first, last) = (wide(true).unwrap(), wide(false).unwrap());
            let long = |bar: &(usize, usize)| (bar.1 - bar.0) as f32;
            assert!(last.0.abs_diff(first.1) < 4 && last.1 < width as usize, "{first:?} {last:?}, {scale}% in {width}");
            // The mark hides the last few px of the second one.
            let hidden = 6. * (scale as f32 / 100.).max(1.) + 2.;
            let expected = long(first) * 1.5;
            assert!(
                (expected - hidden..=expected + 3.).contains(&long(last)),
                "{first:?} {last:?}, {scale}% in {width}"
            );
        }
    }

    #[test]
    fn words_that_a_bar_does_not_hold_go_after_it_and_the_bars_give_way() {
        let theme = SegalTheme::default();
        let color = theme.palette.primary;
        let span = |start, end, label| WaterfallSpan { kind: SpanKind::Work, start, end, color, label };
        let short = [span(0, 10, "a rather long label")];
        let long = [span(0, 1000, "1000 ms")];
        let at = Layout {
            font: Font::ui(12.),
            scale: 1.,
            pad: 12.,
            gap: 16.,
            left: 100.,
            unit: 0.5,
            beside: true,
            line: 18.,
            row: 28.,
            bar: 18.,
            tick: 40.,
        };
        let measure = |words: &str| words.len() as f32 * 6.;
        let after = |spans, mark| {
            let lane = WaterfallLane { spans, mark, ..Default::default() };
            at.after(&lane, &theme.palette, measure).into_iter().map(|(words, _)| words).collect::<Vec<_>>()
        };
        assert_eq!(after(&short, None), ["a rather long label"]);
        assert_eq!(after(&long, None), [""; 0]);
        assert_eq!(after(&short, Some((10, "done"))), ["a rather long label", "done"]);
        let above = Layout { beside: false, ..at };
        let words = |spans| {
            let lane = WaterfallLane { spans, ..Default::default() };
            above.after(&lane, &theme.palette, measure).len()
        };
        let wait = |end| [WaterfallSpan { kind: SpanKind::Wait, ..span(0, end, "waits") }];
        assert_eq!((words(&long), words(&wait(400)), words(&wait(10))), (1, 1, 0), "above the bars it is all of them");

        // The mark of the last lane is at the end of the axis, and its words still show.
        struct Fit(SegalTheme, f64, f64);
        impl App for Fit {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let spans = [WaterfallSpan {
                    kind: SpanKind::Work,
                    start: 0,
                    end: 1000,
                    color: self.0.palette.primary,
                    label: "",
                }];
                let unit = |ui: &mut Ui<'_>, mark| {
                    let lanes = [WaterfallLane { name: "A", spans: &spans, mark, ..Default::default() }];
                    Layout::new(ui, &self.0, &Waterfall { label: "", lanes: &lanes, least: 1, format: MS }).unit
                };
                (self.1, self.2) = (unit(ui, None), unit(ui, Some((1000, "heard at 1000 ms"))));
            }
        }
        let mut fit = Fit(theme, 0., 0.);
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.frame(&mut Offscreen::new(600., 100., 1.).unwrap(), &mut fit);
        assert!(fit.2 < fit.1 && fit.2 > fit.1 * LEAST_SHARE as f64, "{} {}", fit.1, fit.2);
    }

    #[test]
    fn the_names_go_above_the_bars_where_the_words_have_no_room_beside_them() {
        let heights = [860., 300., 240.].map(|width| {
            let bounds = Stage::new(100, width, lanes()).chart().bounds().unwrap();
            bounds.y1 - bounds.y0
        });
        assert!(heights[0] < heights[1] && heights[1] == heights[2], "{heights:?}");
    }

    #[test]
    fn the_pointer_lights_a_lane_and_draws_the_time_under_it() {
        let mut stage = Stage::new(100, 800., lanes());
        let still = stage.pixels();
        stage.0.input.pointer = Some((500., 60.));
        stage.frame();
        let line = stage.2.0.palette.description_text;
        let bounds = stage.chart().bounds().unwrap();
        let bottom = stage.run(bounds.y1 as f32 - 8., line).unwrap();
        assert_eq!(bottom, (500, 500), "a line goes down from the pointer's time");
        let lit = tint_of(&stage.2.0.palette);
        assert!(stage.run(60., lit).is_some(), "the lane under the pointer");
        // Compare with the row as it was: a letter's edge can have the color of the lit lane.
        let y = bounds.y1 as usize - 20;
        let now = stage.pixels();
        let moved: Vec<_> = (0..800).filter(|x| now[y * 800 + x] != still[y * 800 + x]).collect();
        assert_eq!(moved, [500], "and no other: only the line crosses it");
        stage.0.input.pointer = None;
        stage.frame();
        assert!(stage.pixels() == still, "nothing of it stays");
    }

    #[test]
    fn the_tooltip_is_of_the_lane_under_the_pointer_and_with_the_keyboard_of_all_of_them() {
        let mut stage = Stage::new(100, 800., lanes());
        let every = stage.chart().description().unwrap().to_owned();
        let start = Instant::now();
        let shown = |stage: &mut Stage, seconds| {
            stage.0.input.time = Some(start + Duration::from_secs(seconds));
            stage.frame();
            stage.0.input.time = Some(start + Duration::from_secs(seconds + 1));
            stage.frame();
            let nodes = stage.0.accessibility().nodes;
            let tip = nodes.iter().find(|(_, node)| node.role() == Role::Tooltip).map(|(_, tip)| tip)?;
            let words = nodes.iter().filter(|(id, _)| tip.children().contains(id)).find_map(|(_, node)| node.value());
            tip.value().or(words).map(str::to_owned)
        };
        assert_eq!(shown(&mut stage, 0), None);
        stage.0.input.pointer = Some((500., 60.));
        let lane = shown(&mut stage, 2).unwrap();
        assert!(!lane.contains('\n') && every.lines().any(|line| line == lane), "{lane}");
        // The pointer stays where it was.
        stage.0.input.keys.push(Key::Tab);
        stage.0.frame(&mut stage.1, &mut stage.2);
        stage.0.input.keys.clear();
        assert_eq!(shown(&mut stage, 4), Some(every));
    }

    #[test]
    fn times_without_length_and_times_without_end_are_drawn() {
        use SpanKind::*;
        for lanes in [
            vec![],
            vec![("Nothing", vec![], None)],
            vec![("None", vec![(Work, 0, 0, "0 ms")], Some((0, "at 0 ms")))],
            vec![(
                "Forever",
                vec![(Wait, 0, u64::MAX, "waits"), (Work, u64::MAX, u64::MAX, "0 ms")],
                Some((u64::MAX, "at last")),
            )],
        ] {
            for width in [600., 120., 30.] {
                Stage::new(100, width, lanes.clone());
            }
        }
    }

    #[test]
    fn the_axis_has_a_time_beside_the_0() {
        for reach in (1..6_000).step_by(7).chain([u64::MAX]) {
            for count in 0..=14 {
                let every = every(reach, count);
                assert!((1..=reach).contains(&every) && reach / every <= 24, "{every} of {reach}, for {count}");
            }
        }
        assert_eq!((every(450, 2), every(1_177, 6), every(1_177, 1)), (200, 200, 1_000));
    }

    #[test]
    fn the_axis_of_a_list_grows_in_steps() {
        assert_eq!([0, 9, 11, 100, 101, 640, 3_000].map(shared_axis), [10, 10, 15, 100, 150, 700, 3_000]);
        assert_eq!(shared_axis(u64::MAX), u64::MAX);
    }

    #[test]
    fn a_strip_shows_when_work_ran_what_waited_and_what_ran_at_the_same_time() {
        use SpanKind::*;
        struct Strip(SegalTheme, u64);
        impl App for Strip {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let p = self.0.palette;
                let span = |kind, start, end, color| WaterfallSpan { kind, start, end, color, label: "" };
                let first = [span(Work, 0, 500, p.success)];
                let second = [span(Work, 300, 600, p.primary)];
                let third = [span(Wait, 400, 800, p.text), span(Work, 800, self.1, p.speaker_b)];
                ui.canvas(200, 12).paint(|painter| {
                    let lanes: [&[_]; 3] = [&first, &second, &third];
                    waterfall_strip(painter, &self.0, Rect::new(0., 0., 200., 12.), &lanes, None, 1000);
                });
            }
        }
        let theme = SegalTheme::default();
        let run = |end| {
            let mut target = Offscreen::new(200., 12., 1.).unwrap();
            Context::new(theme.to_cpui_theme()).frame(&mut target, &mut Strip(theme, end));
            let (pixels, palette) = (target.snapshot().pixels.to_vec(), theme.palette);
            let rgb = |color: Color| [color.r, color.g, color.b].map(|v| (v * 255.).round() as u8);
            move |x: usize, y: usize| {
                let (pixel, track) = (pixels[y * 200 + x], pixels[2 * 200 + 150]);
                let [_, r, g, b] = pixel.to_be_bytes();
                [("first", palette.success), ("second", palette.primary), ("third", palette.speaker_b)]
                    .into_iter()
                    .find(|(_, color)| rgb(*color) == [r, g, b])
                    .map_or(if pixel == track { "ground" } else { "wait" }, |(name, _)| name)
            }
        };
        let at = run(900);
        // The first runs to 500 ms and the second from 300 to 600 ms, each in its half.
        assert_eq!([at(30, 3), at(30, 9), at(80, 3), at(80, 9)], ["first", "ground", "first", "second"]);
        assert_eq!([at(110, 3), at(110, 9)], ["ground", "second"]);
        // The wait is a line only where nothing runs.
        assert_eq!([at(140, 6), at(140, 2), at(140, 10)], ["wait", "ground", "ground"]);
        assert_eq!([at(170, 1), at(170, 10), at(190, 6)], ["third", "third", "ground"]);
        let at = run(4_000);
        assert_eq!(
            [at(190, 6), at(196, 6), at(198, 6)],
            ["third", "ground", "third"],
            "past the axis it is broken off"
        );
    }
}
