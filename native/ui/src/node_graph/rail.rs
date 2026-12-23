//! The sidebar folded to a rail of icons, and the buttons that keep their place in one column
//! whether the sidebar is folded or open. The workflows share one icon there. Its mark tells how
//! the workflow that is on does; which one that is, the hint beside the rail says.
use super::*;
use cpui::{Align, Color, FillRule, Painter, Path, Rect, Response, Side};
use crate::drawn_button::drawn_button;
use segal_cpui::{ItemMark, paint_item_mark};

/// How wide the rail is.
pub(super) const WIDTH: f32 = 70.;
/// The rail's own padding.
pub(super) const INSET: f32 = 1.;
/// The room between two buttons of the column.
pub(super) const GAP: f32 = 4.;
/// How many screens have a button at the foot of the column.
pub(super) const PAGES: f32 = 3.;
/// The size of a screen's name beside its icon and of the workflows' heading, that of a workflow's name.
pub(super) const NAME_SIZE: f32 = 14.;
/// The room between the icon and the name, which then starts where those of the workflows do.
const NAME_GAP: f32 = 9.;

/// The column of square buttons in the sidebar. Its middle is the rail's, with the sidebar folded
/// or open, so that folding moves none of the buttons.
#[derive(Clone, Copy)]
pub(super) struct Column {
    /// The side of a button.
    pub side: f32,
    left: f32,
}

impl Column {
    /// The column in a sidebar with this padding. The buttons stop at 40 px: the rail does not grow,
    /// and the open list needs the height more.
    pub fn new(theme: &SegalTheme, padding: f32) -> Self {
        let side = (36. * theme.ui_scaling_percent as f32 / 100.).clamp(36., 40.);
        Self { side, left: (WIDTH - side) / 2. - padding }
    }

    /// The middle of the buttons, from the left edge of what the sidebar holds.
    pub fn center(self) -> f32 {
        self.left + self.side / 2.
    }

    /// The right edge of the buttons, from the same place.
    pub fn end(self) -> f32 {
        self.left + self.side
    }

    pub fn show(self, ui: &mut Ui<'_>, buttons: impl FnOnce(&mut Ui<'_>)) {
        // At a large UI size it starts a little over the open sidebar's padding.
        ui.column().w_fill().ml(self.left.max(0.)).offset(self.left.min(0.), 0.).gap(GAP).children(buttons);
    }

    /// One of the buttons. `face` paints its icon in the color it is given. The button of the screen
    /// that is open has a fill of its own. The hint opens beside the column, never over the button
    /// below.
    pub fn button(
        self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        words: Words<'_>,
        current: bool,
        enabled: bool,
        face: impl FnOnce(&mut Painter<'_>, Color),
    ) -> Response {
        let side = self.side;
        let p = theme.palette;
        let mut style = ui.theme();
        style.control_height_sm = side;
        let mut colors = *theme;
        if !enabled {
            colors.palette.secondary_hover = p.secondary_hover.alpha(0.);
        }
        let ink = if current { p.text } else { p.secondary_text };
        let ink = if enabled { ink } else { ink.alpha(style.disabled_opacity) };
        let radius = style.radius;
        let response = ui.with_theme(style, |ui| {
            let face = |painter: &mut Painter<'_>| {
                if current {
                    paint_ground(painter, theme, radius);
                }
                face(painter, ink);
            };
            drawn_button(ui, &colors, (side.into(), side), face, |ui| {
                let button = ui.button("").small().ghost().w_fill().aria_label(words.name).disabled(!enabled);
                if words.description.is_empty() { button.response() } else { button.aria_description(words.description).response() }
            })
        });
        ui.tooltip_with(&response, words.hint).side(Side::Right).align(Align::Center);
        response
    }

    /// Where the button of the heading's words starts: after that of the icon before them, which is
    /// as wide as the heading is high.
    pub fn heading_start(self, height: f32) -> f32 {
        self.center() + height / 2.
    }

    /// Where the heading's words start: with the names under them, or a hair after those where the
    /// icon's button reaches as far.
    pub fn heading_words(self, theme: &SegalTheme, height: f32) -> f32 {
        self.names(theme).max(self.heading_start(height))
    }

    /// The words over the list, `height` high, which lead to the graph as the buttons of the other
    /// screens do to theirs. They start where the names under them do, and are as large: their
    /// weight makes them a heading.
    pub fn heading(self, ui: &mut Ui<'_>, theme: &SegalTheme, current: bool, height: f32) -> Response {
        let words = ng::sidebar::WORKFLOWS.to_string();
        let selected = if current { ng::sidebar::SELECTED.to_string() } else { String::new() };
        let font = cpui::Font::ui(NAME_SIZE * (theme.ui_scaling_percent as f32 / 100.).max(1.)).weight(FontWeight::SEMIBOLD);
        let base = ui.theme();
        let mut colors = *theme;
        colors.palette.secondary_hover = base.muted;
        let left = self.heading_words(theme, height) - self.heading_start(height);
        ui.with_theme(cpui::Theme { control_height_sm: height, ..base }, |ui| {
            let face = |p: &mut Painter<'_>| {
                let (_, h) = p.size();
                p.text(font, (left, ((h - font.size * 1.35) / 2.).round()), &words, theme.palette.text);
            };
            drawn_button(ui, &colors, (cpui::Sizing::FILL, height), face, |ui| {
                let button = ui.button("").small().ghost().w_fill().aria_label(&words);
                if selected.is_empty() { button.response() } else { button.aria_description(&selected).response() }
            })
        })
    }

    /// The side of the small buttons over the list.
    pub fn tool_side(self, ui: &Ui<'_>) -> f32 {
        self.side.min(ui.theme().control_height_sm)
    }

    /// Where the names beside the icons start, from the left edge of what the sidebar holds.
    pub fn names(self, theme: &SegalTheme) -> f32 {
        self.center() + super::sidebar::icon_side(theme) / 2. + NAME_GAP
    }

    /// The button of a screen in the open sidebar: a row as wide as those of the workflows, with
    /// `icon` where the rail has it and `name` after it. `description` is as in [`Words`].
    pub fn named_button(self, ui: &mut Ui<'_>, theme: &SegalTheme, icon: IconName, name: &str, description: &str, current: bool) -> Response {
        let p = theme.palette;
        let mut style = ui.theme();
        style.control_height_sm = self.side;
        style.radius = theme.radii.control;
        let radius = style.radius;
        let box_side = super::sidebar::icon_side(theme);
        let font = cpui::Font::ui(NAME_SIZE * (theme.ui_scaling_percent as f32 / 100.).max(1.));
        let mut cut = false;
        let response = ui.with_theme(style, |ui| {
            let face = |painter: &mut Painter<'_>| {
                let (w, h) = painter.size();
                if current {
                    painter.rounded(Rect::new(0., 0., w, h), radius, p.selected);
                }
                let at = Rect::new((self.center() - box_side / 2.).round(), ((h - box_side) / 2.).round(), box_side, box_side);
                painter.icon(icon, at, if current { p.text } else { p.secondary_text });
                let x = at.x + at.w + NAME_GAP;
                let shown = segal_cpui::middle_ellipsis(name, (w - x - NAME_GAP).max(0.), |v| painter.measure(font, v));
                cut = shown != name;
                painter.text(font, (x, ((h - font.size * 1.35) / 2.).round()), &shown, p.text);
            };
            // Under the pointer it looks as a workflow's row does.
            let mut colors = *theme;
            colors.palette.secondary_hover = p.surface;
            drawn_button(ui, &colors, (cpui::Sizing::FILL, self.side), face, |ui| {
                let button = ui.button("").small().ghost().w_fill().aria_label(name);
                if description.is_empty() { button.response() } else { button.aria_description(description).response() }
            })
        });
        if cut {
            ui.tooltip_with(&response, name).side(Side::Right).align(Align::Center);
        }
        response
    }
}

/// What a button of the column says.
#[derive(Clone, Copy)]
pub(super) struct Words<'a> {
    pub name: &'a str,
    /// What assistive technology reads after the name. Empty when the name says it all.
    pub description: &'a str,
    /// The words beside the button while the pointer rests on it or the keyboard is on it.
    pub hint: &'a str,
}

/// The box of an icon in the middle of a button.
pub(super) fn icon_box(painter: &Painter<'_>, side: f32) -> Rect {
    let (w, h) = painter.size();
    Rect::new(((w - side) / 2.).round(), ((h - side) / 2.).round(), side, side)
}

/// Paints the ground of the button of the screen that is open.
fn paint_ground(painter: &mut Painter<'_>, theme: &SegalTheme, radius: f32) {
    let (w, h) = painter.size();
    painter.rounded(Rect::new(0., 0., w, h), radius, theme.palette.selected);
}

/// Paints the icon all workflows share, with the mark of the one that is on and how far it has
/// turned. The mark stands on a patch of `ground`.
pub(crate) fn paint_workflows(painter: &mut Painter<'_>, theme: &SegalTheme, mark: (ItemMark, f32), ink: Color, ground: Color) {
    let at = icon_box(painter, super::sidebar::icon_side(theme));
    painter.icon(IconName::List, at, ink);
    paint_mark(painter, theme, mark, ground);
}

/// The workflow the mark stands for, in the words its row has in the open list.
pub(super) struct Shown {
    pub mark: ItemMark,
    pub hint: String,
}

/// Paints `mark` over the lower right corner, on a round patch of `ground` that keeps it clear of
/// the icon. In the rail that is the sidebar's own, as the mark reaches over the button's edge.
fn paint_mark(painter: &mut Painter<'_>, theme: &SegalTheme, (mark, turn): (ItemMark, f32), ground: Color) {
    let (w, h) = painter.size();
    let s = (w / 36.).max(1.);
    let (patch, size) = (7. * s, 10. * s);
    let (x, y) = (w - patch, h - patch);
    painter.rounded(Rect::new(x - patch, y - patch, 2. * patch, 2. * patch), patch, ground);
    paint_item_mark(painter, theme, mark, (x - size / 2., y - size / 2.), size, turn);
}

/// Paints how far the setup is: a disc in as many parts as it has steps, or a check when all are
/// done. The words beside it name the next step.
pub(super) fn paint_setup(painter: &mut Painter<'_>, theme: &SegalTheme, icon: f32, (done, total): (usize, usize), ink: Color) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let at = icon_box(painter, icon);
    if done >= total {
        painter.icon(IconName::Check, at, ink);
        return;
    }
    // Clear, so that the parts left to do also show on the fill under the pointer.
    let left = theme.palette.secondary_text.alpha(0.3);
    let (x, y) = (at.x + at.w / 2., at.y + at.h / 2.);
    // As large as the line icons look in the same box.
    let r = icon * 0.4;
    let part = TAU / total as f32;
    for step in 0..total {
        let (from, to) = (step as f32 * part - FRAC_PI_2, (step + 1) as f32 * part - FRAC_PI_2);
        let middle = from + part / 2.;
        // Each part steps out of the middle, which leaves an even gap.
        let (ox, oy) = (x + middle.cos() * 1.2, y + middle.sin() * 1.2);
        let k = 4. / 3. * (part / 4.).tan() * r;
        let at = |angle: f32| (ox + angle.cos() * r, oy + angle.sin() * r);
        let ((sx, sy), (ex, ey)) = (at(from), at(to));
        let mut path = Path::new();
        path.move_to(ox, oy)
            .line_to(sx, sy)
            .cubic_to(sx - from.sin() * k, sy + from.cos() * k, ex + to.sin() * k, ey - to.cos() * k, ex, ey)
            .close();
        painter.fill_path(&path, FillRule::NonZero, if step < done { theme.palette.primary_hover } else { left });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::setup_progress::{SetupInputs, SetupProgress, StepStatus, evaluate};
    use cpui::accesskit::{Node, Role};
    use cpui::{App, Context, Offscreen};
    use ng::sidebar as words;
    use segal_cpui::node_card::{INACTIVE_OPACITY, STATUS_ACTIVE_GREEN};
    use std::time::Duration;

    pub(in crate::node_graph) struct Stage {
        pub view: NodeGraphView,
        pub projects: Projects,
        pub audience: LiveAudienceSummary,
        pub theme: SegalTheme,
        pub size: (f32, f32),
        pub done: Vec<NodeGraphAction>,
    }

    impl App for Stage {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let cx = NodeGraphContext {
                theme: &self.theme,
                projects: &self.projects,
                voice: &VoiceState::default(),
                voice_ready: true,
                audience: &self.audience,
                width: self.size.0,
                height: self.size.1,
            };
            self.done.extend(self.view.show(ui, &cx));
        }
    }

    /// The workspace with its sidebar folded, and what has been drawn of it.
    pub(in crate::node_graph) struct Shown(pub Stage, pub Context, Offscreen, Instant);

    impl Shown {
        pub fn new(size: (f32, f32), scale: i64) -> Self {
            let theme = SegalTheme::lilac().with_ui_scaling(scale).with_reduced_motion(true);
            let mut view = NodeGraphView::new();
            view.sidebar.collapsed = true;
            let projects = super::super::tests::sample_projects();
            let stage = Stage { view, projects, audience: LiveAudienceSummary::default(), theme, size, done: Vec::new() };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut shown = Self(stage, ctx, Offscreen::new(size.0, size.1, 1.).unwrap(), Instant::now());
            shown.frames(3);
            shown
        }

        pub fn frames(&mut self, count: usize) {
            for _ in 0..count {
                self.3 += Duration::from_millis(400);
                self.1.input.time = Some(self.3);
                let _ = self.1.frame(&mut self.2, &mut self.0);
            }
        }

        /// Opens the sidebar with its button, which makes it wide enough for the names.
        pub fn open(&mut self) {
            self.click(words::EXPAND);
            self.0.view.sidebar.collapsed = false;
            self.frames(3);
        }

        pub fn button(&self, key: astarot_i18n::Key) -> Option<Node> {
            let name = key.to_string();
            let nodes = self.1.accessibility().nodes;
            nodes.into_iter().map(|(_, n)| n).find(|n| n.role() == Role::Button && n.label() == Some(&name))
        }

        pub fn place(&self, key: astarot_i18n::Key) -> Rect {
            let r = self.button(key).and_then(|n| n.bounds()).unwrap_or_else(|| panic!("no {key}"));
            Rect::new(r.x0 as f32, r.y0 as f32, r.width() as f32, r.height() as f32)
        }

        pub fn click(&mut self, key: astarot_i18n::Key) {
            let r = self.place(key);
            self.1.input.pointer = Some((r.x + r.w / 2., r.y + r.h / 2.));
            (self.1.input.pressed, self.1.input.down) = (true, true);
            self.frames(1);
            (self.1.input.pressed, self.1.input.down, self.1.input.released) = (false, false, true);
            self.frames(1);
            self.1.input.released = false;
            self.1.input.pointer = None;
            self.frames(3);
        }

        /// The words of the hint that opens on the button.
        pub fn hint(&mut self, key: astarot_i18n::Key) -> (String, Rect) {
            let r = self.place(key);
            self.1.input.pointer = Some((r.x + r.w / 2., r.y + r.h / 2.));
            self.frames(4);
            let nodes = self.1.accessibility().nodes;
            let (_, tip) = nodes.iter().find(|(_, n)| n.role() == Role::Tooltip).expect("a hint");
            let text = nodes.iter().find(|(id, _)| tip.children().contains(id)).and_then(|(_, n)| n.value()).expect("its words").to_owned();
            let at = tip.bounds().expect("its place");
            self.1.input.pointer = None;
            self.frames(2);
            (text, Rect::new(at.x0 as f32, at.y0 as f32, at.width() as f32, at.height() as f32))
        }

        pub fn pixel(&self, x: f32, y: f32) -> [u8; 3] {
            let shot = self.2.snapshot();
            let argb = shot.pixels[y as usize * shot.width as usize + x as usize];
            [16, 8, 0].map(|shift| (argb >> shift) as u8)
        }
    }

    #[test]
    fn the_one_icon_and_the_row_tell_how_the_workflow_that_is_on_does() {
        let _language = astarot_i18n::testing::use_language("ja");
        let ground = SegalTheme::lilac().palette.rail;
        for (mark, state) in [
            (ItemMark::Off, None),
            (ItemMark::Stopped, Some("  0/")),
            (ItemMark::Running, Some("収音中  ")),
            (ItemMark::Attention, Some("別の版が動作中")),
            (ItemMark::Failed, Some("状態不明")),
        ] {
            let mut shown = Shown::new((1000., 600.), 100);
            let plan = shown.0.projects.saved[0].clone();
            shown.0.projects.active = Some(plan.clone());
            match mark {
                ItemMark::Off => {}
                ItemMark::Stopped => shown.0.view.sidebar.running = Some(plan),
                ItemMark::Running => {
                    shown.0.audience.mic_live = true;
                    shown.0.view.sidebar.running = Some(plan);
                }
                ItemMark::Attention => {
                    let mut older = plan;
                    older.graph.nodes.pop();
                    shown.0.view.sidebar.running = Some(older);
                }
                ItemMark::Failed => shown.0.projects.last_stop = Some((1, false)),
                ItemMark::Starting => unreachable!("the graph's own tests have it"),
            }
            shown.frames(2);
            // The graph on the screen is another one: the hint names only the one that is on.
            assert_eq!(shown.0.view.current_plan_id(), 0);
            let (hint, _) = shown.hint(words::WORKFLOWS);
            let says = shown.button(words::WORKFLOWS).unwrap().description().unwrap().to_owned();
            if let Some(state) = state {
                let (name, detail) = hint.split_once('\n').expect("two lines");
                assert_eq!(name, "Plan A", "{mark:?}");
                assert!(detail.lines().next().unwrap().contains(state), "{mark:?}: {hint}");
                assert_eq!(says, format!("{}\n{hint}", words::SELECTED), "{mark:?}");
            } else {
                assert_eq!(hint, words::WORKFLOWS.to_string());
                assert_eq!(says, words::SELECTED.to_string());
            }
            let r = shown.place(words::WORKFLOWS);
            let (x, y) = (r.x + r.w - 7., r.y + r.h - 7.);
            let p = shown.0.theme.palette;
            let (at, color) = match mark {
                ItemMark::Off => ((x + 4., y), segal_cpui::tint_over(p.secondary_text.alpha(INACTIVE_OPACITY), ground)),
                ItemMark::Stopped => ((x + 4., y), p.state_warning),
                ItemMark::Starting => ((x + 4., y), p.state_active),
                ItemMark::Running => ((x + 4., y), STATUS_ACTIVE_GREEN),
                ItemMark::Attention => ((x, y - 2.), p.state_warning),
                ItemMark::Failed => ((x, y), p.state_failed),
            };
            let near = |a: [u8; 3], b: Color| a.iter().zip([b.r, b.g, b.b]).all(|(a, b)| (f32::from(*a) - b * 255.).abs() < 40.);
            assert!(near(shown.pixel(at.0, at.1), color), "{mark:?}: {:?}, not {color:?}", shown.pixel(at.0, at.1));
            // Round it the ground of the sidebar shows, also on the fill of the open screen.
            assert!(near(shown.pixel(x - 5.5, y), ground), "{mark:?}: {:?}", shown.pixel(x - 5.5, y));

            // The row in the open list has the same mark in the column of the icons, and says the
            // same words. Under its name it draws a line, unless it is off.
            shown.0.view.sidebar.collapsed = false;
            shown.frames(3);
            let nodes = shown.1.accessibility().nodes;
            let (label, row) = nodes.iter()
                .find_map(|(_, n)| Some((n.label()?.to_owned(), n.bounds()?)).filter(|(label, _)| label.starts_with("2 / 3  Plan A  ")))
                .expect("its row");
            assert!(label.contains(state.unwrap_or("オフ")), "{mark:?}: {label}");
            let (cx, cy) = (WIDTH / 2., (row.y0 + row.y1) as f32 / 2.);
            let (dx, dy) = match mark {
                ItemMark::Attention => (0., -2.),
                ItemMark::Running | ItemMark::Failed => (0., 0.),
                _ => (6.5, 0.),
            };
            assert!(near(shown.pixel(cx + dx, cy + dy), color), "{mark:?}: {:?}, not {color:?}", shown.pixel(cx + dx, cy + dy));
            let drawn = |mut lines: std::ops::Range<u32>| lines.any(|y| (row.x0 as u32 + 1..row.x1 as u32).any(|x| !near(shown.pixel(x as f32, y as f32), ground)));
            let (top, middle, bottom) = (row.y0 as u32 + 1, cy as u32, row.y1 as u32);
            assert!(!drawn(top..top + 8) && !drawn(bottom - 8..bottom), "{mark:?}");
            assert_eq!([drawn(top..middle - 10), drawn(middle + 11..bottom)], [mark != ItemMark::Off; 2], "{mark:?}");
        }
    }

    #[test]
    fn the_heading_leads_to_the_graph_with_the_same_word_at_every_width() {
        for (language, word) in [("ja", "ワークフロー"), ("en", "Workflows")] {
            let _language = astarot_i18n::testing::use_language(language);
            for (size, scale) in [((1280., 720.), 75), ((1280., 720.), 100), ((800., 600.), 100), ((1920., 1080.), 200), ((1280., 440.), 100)] {
                let mut shown = open_wide(size, scale);
                assert_eq!(words::WORKFLOWS.to_string(), word);
                let heading = shown.place(words::WORKFLOWS);
                // Its word is not cut: there is ink up to its end, and room after that.
                let font = cpui::Font::ui(NAME_SIZE * (scale as f32 / 100.).max(1.)).weight(FontWeight::SEMIBOLD);
                let long = shown.0.view.sidebar.width.needs.heading * font.size / NAME_SIZE;
                let column = Column::new(&shown.0.theme, pane_inset(&shown.0.theme));
                let start = column.heading_words(&shown.0.theme, heading.h) - column.heading_start(heading.h);
                assert!(heading.w >= start + long, "{language} {size:?} {scale}%: {} px for {long} after {start}", heading.w);
                let ground = shown.pixel(heading.x + heading.w - 1., heading.y + 4.);
                let inked = |x: f32| (heading.y as u32 + 2..(heading.y + heading.h) as u32 - 2).any(|y| shown.pixel(x, y as f32) != ground);
                let columns: Vec<u32> = (heading.x as u32..(heading.x + heading.w) as u32).filter(|&x| inked(x as f32)).collect();
                let (first, last) = (columns[0] as f32 - heading.x - start, columns[columns.len() - 1] as f32 - heading.x - start);
                assert!(first <= 4. && (last - long).abs() <= 4., "{language} {size:?} {scale}%: {first} to {last} of {long}");
                // And it stands in the middle of its height.
                let lines: Vec<u32> = (heading.y as u32..(heading.y + heading.h) as u32)
                    .filter(|&y| columns.iter().any(|&x| shown.pixel(x as f32, y as f32) != ground))
                    .collect();
                let middle = (lines[0] + lines[lines.len() - 1] + 1) as f32 / 2.;
                assert!((middle - heading.y - heading.h / 2.).abs() <= font.size / 7., "{language} {size:?} {scale}%: {lines:?} in {heading:?}");
                let selected = |shown: &Shown| shown.button(words::WORKFLOWS).unwrap().description() == Some(&words::SELECTED.to_string());
                assert!(selected(&shown));
                for page in [words::RESOURCES, words::LOG] {
                    shown.click(page);
                    assert!(!selected(&shown));
                    shown.click(words::WORKFLOWS);
                    assert!(selected(&shown) && !shown.0.view.sidebar.shows_resources(), "{language} {size:?} {scale}% {page}");
                }
            }
        }
    }

    fn open_wide(size: (f32, f32), scale: i64) -> Shown {
        let mut shown = Shown::new(size, scale);
        shown.open();
        shown
    }

    #[test]
    fn the_folded_sidebar_has_the_icon_of_the_list_alone_where_the_heading_is() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = open_wide((1280., 720.), 100);
        let open = [words::FOLD_LIST, words::WORKFLOWS, ng::stage2::NEW_WORKFLOW].map(|key| shown.place(key));
        shown.click(words::COLLAPSE);
        shown.0.view.sidebar.collapsed = true;
        shown.frames(3);
        let icon = shown.place(words::WORKFLOWS);
        // One square button in the column, in the line of the heading.
        assert_eq!((icon.x + icon.w / 2., icon.w), (WIDTH / 2., icon.h));
        assert!((icon.y + icon.h / 2. - (open[0].y + open[0].h / 2.)).abs() <= 4., "{icon:?} for {:?}", open[0]);
        let keys = [words::FOLD_LIST, words::UNFOLD_LIST, words::FIND];
        assert!(keys.iter().all(|&key| shown.button(key).is_none()));
        assert!(shown.place(ng::stage2::NEW_WORKFLOW).y >= icon.y + icon.h, "nothing else is in its line");
    }

    /// The icon that folds the list, the words and the plus stand on one ground with the edges of the
    /// rows. The icon stands where the rail has it and the words where the names under them do.
    #[test]
    fn the_heading_is_one_thing_in_line_with_the_rows() {
        let _language = astarot_i18n::testing::use_language("ja");
        let theme = SegalTheme::lilac();
        let near = |a: [u8; 3], b: Color| a.iter().zip([b.r, b.g, b.b]).all(|(a, b)| (f32::from(*a) - b * 255.).abs() < 4.);
        for (size, scale) in [((1280., 720.), 100), ((1280., 720.), 125), ((1280., 720.), 150), ((1280., 720.), 200), ((1280., 440.), 200)] {
            let shown = &mut open_wide(size, scale);
            let nodes = shown.1.accessibility().nodes;
            let row = nodes.iter().find_map(|(_, n)| n.label()?.starts_with("1 / 3  ").then(|| n.bounds()).flatten()).expect("the first row");
            let switch = nodes.iter().find(|(_, n)| n.role() == Role::Switch).and_then(|(_, n)| n.bounds()).expect("its switch");
            let [fold, heading, plus] = [words::FOLD_LIST, words::WORKFLOWS, ng::stage2::NEW_WORKFLOW].map(|key| shown.place(key));
            let middle = plus.y + plus.h / 2.;
            // Along the top of the heading, over all that stands on it.
            let top = plus.y + 1.;
            let (left, right) = (row.x0 as f32, plus.x + plus.w);
            for x in left as u32 + 10..right as u32 - 10 {
                assert!(near(shown.pixel(x as f32, top), theme.palette.selected), "{size:?} {scale}%: at {x}");
            }
            // It ends where the grounds of the rows do.
            let first = |y: f32| (0..left as u32 + 20).find(|&x| !near(shown.pixel(x as f32, y), theme.palette.rail)).unwrap();
            let last = |y: f32| (left as u32..switch.x1 as u32 + 30).take_while(|&x| !near(shown.pixel(x as f32, y), theme.palette.rail)).last().unwrap();
            let line = (row.y0 + row.y1) as f32 / 2.;
            assert_eq!((first(middle), last(middle)), (first(line), last(line)), "{size:?} {scale}%");
            // From the left end: the icon, the words right after it, and the plus.
            assert!((heading.x - fold.x - fold.w).abs() <= 1., "{size:?} {scale}%: {fold:?} {heading:?}");
            assert!((heading.x + heading.w - plus.x).abs() <= 1., "{size:?} {scale}%: {heading:?} {plus:?}");
            let column = Column::new(&shown.0.theme, pane_inset(&shown.0.theme));
            assert!((fold.x + fold.w / 2. - left - column.center()).abs() <= 1., "{size:?} {scale}%: {fold:?} from {left}");
            let inked = |x: &u32| (heading.y as u32 + 4..(heading.y + heading.h) as u32 - 4).any(|y| !near(shown.pixel(*x as f32, y as f32), theme.palette.selected));
            let words = (heading.x as u32..plus.x as u32).find(inked).expect("the words") as f32;
            let names = column.names(&shown.0.theme) + left;
            // A letter starts a little after its place.
            assert!((-1. ..=NAME_SIZE * scale as f32 / 700. + 1.).contains(&(words - names)), "{size:?} {scale}%: {words} for {names}");
            // On another screen it is plain, as the buttons of the screens are.
            shown.0.view.sidebar.show_resources();
            shown.frames(3);
            assert!(near(shown.pixel(right - 20., top), theme.palette.rail), "{size:?} {scale}%");
        }
    }

    /// All but the one that is off, which is dim everywhere.
    #[test]
    fn every_mark_of_a_workflow_that_is_on_can_be_seen_on_the_rail() {
        let theme = SegalTheme::lilac();
        for mark in [ItemMark::Stopped, ItemMark::Attention, ItemMark::Starting, ItemMark::Running, ItemMark::Failed] {
            let ground = theme.palette.rail;
            let contrast = segal_cpui::contrast_ratio(mark.color(&theme), ground);
            assert!(contrast >= 3., "{mark:?}: {contrast}");
        }
    }

    #[test]
    fn the_heading_stays_on_one_line_over_the_list() {
        for language in ["ja", "en"] {
            let _language = astarot_i18n::testing::use_language(language);
            for size in [(700., 600.), (800., 600.), (1000., 700.), (1280., 720.), (1920., 1080.)] {
                for scale in [100, 125, 140, 150, 200] {
                    let shown = open_wide(size, scale);
                    let plus = shown.place(ng::stage2::NEW_WORKFLOW);
                    let row = shown.1.accessibility().nodes.iter()
                        .find_map(|(_, n)| n.label()?.starts_with("1 / 3  ").then(|| n.bounds()).flatten())
                        .expect("the first row");
                    let gap = row.y0 as f32 - (plus.y + plus.h);
                    assert!((0. ..=4.5).contains(&gap), "{language} {size:?} {scale}%: {gap} px between {plus:?} and {row:?}");
                }
            }
        }
    }

    #[test]
    fn unsaved_changes_are_a_dot_after_the_name_and_words_in_the_hint() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((1280., 720.), 100);
        shown.0.view.sidebar.collapsed = false;
        let row = |shown: &Shown, start: &str| {
            shown.1.accessibility().nodes.iter()
                .find_map(|(_, n)| Some((n.label()?.to_owned(), n.bounds()?)).filter(|(label, _)| label.starts_with(start)))
                .unwrap_or_else(|| panic!("no row {start}"))
        };
        // The last ink of a name, as its column and its color.
        let end = |shown: &Shown, row: cpui::accesskit::Rect| {
            let y = (row.y0 + row.y1) as f32 / 2.;
            let ground = shown.pixel(row.x0 as f32 + 6., y);
            (row.x0 as u32..row.x1 as u32).rev().map(|x| (x, shown.pixel(x as f32, y))).find(|(_, color)| *color != ground).unwrap()
        };
        shown.0.view.open_plan(1, &shown.0.projects);
        shown.frames(3);
        let (label, at) = row(&shown, "2 / 3  Plan A  ");
        assert!(!label.contains(&ng::STATE_DRAFT.to_string()), "{label}");
        let saved = end(&shown, at);
        let id = shown.0.projects.saved[0].graph.nodes[0].id.clone();
        shown.0.view.session.as_mut().unwrap().project.graph.nodes.iter_mut().find(|n| n.id == id).unwrap().xy[0] += 40;
        shown.frames(3);
        let (label, now) = row(&shown, "2 / 3  Plan A  ");
        assert!(label.starts_with(&format!("2 / 3  Plan A  {} · ", ng::STATE_DRAFT)), "{label}");
        assert_eq!(now, at);
        let (x, color) = end(&shown, now);
        let dot = shown.0.theme.palette.secondary_text;
        assert!((10..=14).contains(&(x - saved.0)), "{x} after {}", saved.0);
        let near = color.iter().zip([dot.r, dot.g, dot.b]).all(|(a, b)| (f32::from(*a) - b * 255.).abs() < 90.);
        assert!(near, "{color:?}");
    }

    #[test]
    fn output_cards_say_who_gets_it_and_go_on_saying_it_while_other_changes_are_unsaved() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((1280., 720.), 100);
        shown.0.theme = SegalTheme::lilac();
        // The sample keeps the chatbox off until its sending is allowed.
        let graph = &mut shown.0.projects.saved[0].graph;
        graph.nodes.iter_mut().find(|node| node.kind == "core.chatbox").unwrap().confirm_consent();
        graph.set_node_enabled("out.chatbox", true).unwrap();
        shown.0.projects.active = Some(shown.0.projects.saved[0].clone());
        shown.0.view.open_plan(1, &shown.0.projects);
        shown.0.audience = LiveAudienceSummary {
            mic_live: true,
            translation_live: true,
            mic_chatbox_live: true,
            listening_live: true,
            tts_live: true,
            virtual_mic_live: true,
            ..Default::default()
        };
        // Which cards say that they run, and how the outputs among them go on.
        let says = |shown: &Shown| {
            let nodes = shown.1.accessibility().nodes;
            let running = format!("{}  ", ng::STATE_RUNNING);
            let cards: Vec<_> = nodes.iter().filter(|(_, n)| n.role() == Role::Button).filter_map(|(_, n)| n.label()?.split_once(&running)).collect();
            let told = [words::CHAT, words::VOICE, words::CAPTIONS].map(|key| cards.iter().filter(|(_, rest)| rest.starts_with(&format!("{key} ・ "))).count());
            (cards.len(), told)
        };
        let flows = |shown: &mut Shown| {
            shown.3 += Duration::from_millis(400);
            shown.1.input.time = Some(shown.3);
            shown.1.frame(&mut shown.2, &mut shown.0).wake.is_some()
        };
        shown.frames(3);
        let (count, told) = says(&shown);
        assert!(count > 3);
        assert_eq!(told, [1, 1, 1]);
        assert!(flows(&mut shown));

        // A card moved, not saved: the same cards run. The wires on the screen are not what runs.
        let edit = |shown: &mut Shown, change: &dyn Fn(&mut Project)| {
            change(&mut shown.0.view.session.as_mut().unwrap().project);
            shown.frames(3);
        };
        edit(&mut shown, &|project| project.graph.nodes[0].xy[0] += 40);
        assert!(shown.0.view.has_unsaved_edits());
        assert_eq!(says(&shown), (count, told));
        assert!(!flows(&mut shown));

        // A card that would do something else does not claim to run.
        edit(&mut shown, &|project| {
            let node = project.graph.nodes.iter_mut().find(|node| node.kind == "core.output").unwrap();
            node.settings.insert("test".into(), true.into());
        });
        assert_eq!(says(&shown), (count - 1, [1, 0, 1]));
        // Another workflow on the screen: none of its cards runs.
        shown.0.view.open_plan(2, &shown.0.projects);
        shown.frames(3);
        assert_eq!(says(&shown), (0, [0, 0, 0]));
    }

    #[test]
    fn the_icon_opens_the_list_and_leads_back_to_the_graph() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((1000., 600.), 100);
        let rows = |shown: &Shown| shown.1.accessibility().nodes.iter().filter(|(_, n)| n.label().is_some_and(|l| l.contains(" / 3  "))).count();
        let open = |shown: &Shown, key: astarot_i18n::Key| {
            shown.button(key).unwrap().description().is_some_and(|d| d.contains(&words::SELECTED.to_string()))
        };
        let before = [words::WORKFLOWS, ng::stage2::NEW_WORKFLOW, words::RESOURCES].map(|key| shown.place(key));
        assert_eq!(rows(&shown), 0);
        shown.click(words::WORKFLOWS);
        assert_eq!(rows(&shown), 3);
        assert!(open(&shown, words::WORKFLOWS));
        // The icon keeps its place over the list, and leads back.
        assert_eq!([words::WORKFLOWS, ng::stage2::NEW_WORKFLOW, words::RESOURCES].map(|key| shown.place(key)), before);
        shown.click(words::WORKFLOWS);
        assert_eq!(rows(&shown), 0);
        assert!(open(&shown, words::WORKFLOWS) && !open(&shown, words::RESOURCES));
        shown.click(words::RESOURCES);
        assert!(open(&shown, words::RESOURCES) && !open(&shown, words::WORKFLOWS));
        // From another screen it opens the list, as before.
        shown.click(words::WORKFLOWS);
        assert_eq!(rows(&shown), 3);
    }

    fn setup(done: usize) -> SetupProgress {
        let mut progress = evaluate(&SetupInputs::default());
        for (at, step) in progress.steps.iter_mut().enumerate() {
            step.status = if at < done { StepStatus::Ready } else { StepStatus::NeedsSetup };
        }
        progress.completed = done;
        progress.total = 4;
        progress.original_captions = false;
        progress
    }

    #[test]
    fn folding_moves_none_of_the_buttons_of_the_column() {
        let _language = astarot_i18n::testing::use_language("ja");
        for scale in [100, 125, 150, 200] {
            let mut shown = Shown::new((1280., 900.), scale);
            shown.0.view.guidance(Some(setup(2)), None);
            shown.frames(2);
            let column = [words::CHECKLIST, words::RESOURCES, words::SETTINGS];
            let folded = column.map(|key| shown.place(key));
            let fold = shown.place(words::EXPAND);
            let order = [fold, shown.place(words::WORKFLOWS), shown.place(ng::stage2::NEW_WORKFLOW), folded[0], folded[1], folded[2]];
            for pair in order.windows(2) {
                assert!(pair[1].y >= pair[0].y + pair[0].h, "{scale}%: {order:?}");
            }
            for r in order {
                let side = if scale == 100 { 36. } else { 40. };
                assert_eq!((r.x + r.w / 2., r.w, r.h), (WIDTH / 2., side, side), "{scale}%: {order:?}");
            }
            shown.open();
            // The setup's row is as high as the disc, and stands in its place.
            let row = shown.1.accessibility().nodes.iter().find_map(|(_, n)| (n.role() == Role::ProgressIndicator).then(|| n.bounds()).flatten()).expect("the setup's bar");
            assert!(((row.y0 + row.y1) as f32 / 2. - folded[0].y - folded[0].h / 2.).abs() <= 0.5, "{scale}%: {row:?} {folded:?}");
            let open = [words::RESOURCES, words::SETTINGS].map(|key| shown.place(key));
            for (open, folded) in open.iter().zip(&folded[1..]) {
                // The names join the icons, which stay where they are.
                assert!((open.y, open.h) == (folded.y, folded.h) && open.x <= folded.x + 1. && open.w > 200., "{scale}%: {open:?} {folded:?}");
            }
            assert_eq!(shown.place(words::COLLAPSE), fold, "{scale}%");
        }
    }

    #[test]
    fn the_disc_names_the_next_step_without_numbers() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((1000., 600.), 100);
        for done in [0, 2, 4] {
            shown.0.view.guidance(Some(setup(done)), None);
            shown.frames(2);
            let (hint, at) = shown.hint(words::CHECKLIST);
            assert!(hint.starts_with(&format!("{}\n", ng::SETUP_SHORT)) && !hint.contains(|c: char| c.is_ascii_digit()), "{hint}");
            // Assistive technology reads the numbers the disc draws.
            let says = shown.button(words::CHECKLIST).unwrap().description().unwrap().to_owned();
            assert!(says.contains(&done.to_string()) && says.ends_with(hint.split_once('\n').unwrap().1), "{says}");
            // Beside the button, not over the one below.
            let button = shown.place(words::CHECKLIST);
            assert!(at.x >= button.x + button.w && at.y < button.y + button.h && at.y + at.h > button.y, "{at:?} {button:?}");
            // The upper right part is the first step, the upper left one the last.
            let (x, y) = (button.x + button.w / 2., button.y + button.h / 2.);
            let p = shown.0.theme.palette;
            let bright = |shown: &Shown, dx: f32| u32::from(shown.pixel(x + dx, y - 3.)[0]) > ((p.border.r + p.primary_hover.r) / 2. * 255.) as u32;
            if done < 4 {
                assert_eq!((bright(&shown, 3.), bright(&shown, -3.)), (done > 0, false), "{done}");
                // Also under the pointer a part left to do stands out from the fill round the disc.
                shown.1.input.pointer = Some((x, y));
                shown.frames(1);
                assert_ne!(shown.pixel(x - 3., y - 3.), shown.pixel(x - 12., y - 3.), "{done}");
                shown.1.input.pointer = None;
            }
        }
    }

    #[test]
    fn a_file_recording_adds_no_button_to_the_sidebar_and_ends_with_stop_all() {
        let _language = astarot_i18n::testing::use_language("ja");
        for (size, collapsed) in [((1280., 720.), false), ((1280., 720.), true), ((640., 480.), false), ((400., 300.), false)] {
            let mut shown = Shown::new(size, 100);
            shown.0.view.sidebar.collapsed = collapsed;
            shown.frames(2);
            // The bottom bar says that files are being saved, so only what is over it is compared.
            let foot = f64::from(size.1 - super::super::sidebar::bar_height(&shown.0.theme));
            let buttons = |shown: &Shown| -> Vec<_> {
                shown.1.accessibility().nodes.iter().filter(|(_, n)| n.role() == Role::Button)
                    .filter_map(|(_, n)| n.bounds()).filter(|b| b.y1 <= foot).map(|b| (b.x0, b.y0, b.x1, b.y1)).collect()
            };
            let before = buttons(&shown);
            shown.0.audience.recording_files = Some(7);
            shown.frames(2);
            assert_eq!(buttons(&shown), before, "{size:?} {collapsed}");
            shown.click(astarot_i18n::keys::io_flow::STOP_ALL);
            assert!(shown.0.done.iter().any(|action| matches!(action, NodeGraphAction::StopAll)), "{size:?} {collapsed}");
        }
    }
}
