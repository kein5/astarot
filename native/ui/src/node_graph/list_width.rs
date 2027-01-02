//! How wide the open sidebar is: by itself, or as the user left its right edge. A UI that is
//! enlarged past the room for the names folds it.
use super::rail::{self, Column};
use super::sidebar::{HEADING_OVER_NAMES, LIST_GUTTER, LIST_INSET, TOOLS_GAP, TOOLS_INSET};
use super::*;
use ng::sidebar as words;

/// The least and the most the user can make it at 100%. Under the least the setup's next steps are
/// cut, which stand in the sidebar too.
const LEAST: f32 = 210.;
const MOST: f32 = 480.;
/// The most of the window it takes.
const SHARE: f32 = 0.5;

/// Its own width in a window that is not wide: the name of the default workflow just fits.
const NARROW: f32 = 234.;

/// How far one press of an arrow key moves the edge.
const STEP: f32 = 16.;

/// What the open sidebar has to show, as wide as it is at 100%.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Needs {
    /// The longest name of a workflow.
    pub name: f32,
    /// The word over the list.
    pub heading: f32,
}

/// The width a window gives the open sidebar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fit {
    pub shown: f32,
    pub least: f32,
    pub most: f32,
    /// Whether it shows every name it would show in full at 100%.
    pub names: bool,
}

fn scale(theme: &SegalTheme) -> f32 {
    (theme.ui_scaling_percent as f32 / 100.).max(1.)
}

/// `theme` without the enlarging. A UI made smaller keeps the size of the text.
fn unscaled(theme: &SegalTheme) -> SegalTheme {
    theme.with_ui_scaling(theme.ui_scaling_percent.min(100))
}

/// The width without the user's: the graph beside it keeps its room, so it grows with the UI only
/// where the window is wide.
fn automatic(theme: &SegalTheme, scale: f32, window: f32) -> f32 {
    if window < RIGHT_DRAWER_BREAKPOINT {
        return NARROW;
    }
    // The wide layout adds 28 px at 100% and follows the pane spacing at larger sizes.
    let base = 238. + 2. * pane_inset(theme);
    // Make room for scaled row controls without crowding the canvas.
    (base * scale).min((window * 0.25).max(base))
}

/// The room for a name in a sidebar `side` wide.
fn name_room(theme: &SegalTheme, side: f32) -> f32 {
    let inset = LIST_INSET;
    segal_cpui::item_name_room(theme, side - inset - LIST_GUTTER, Column::new(theme, inset).center())
}

/// The width of the heading with its two buttons.
fn heading_width(theme: &SegalTheme, base: &cpui::Theme, words: f32) -> f32 {
    let inset = LIST_INSET;
    let column = Column::new(theme, inset);
    let tool = column.side.min(base.control_height_sm);
    inset + column.words(theme) + (words * scale(theme)).ceil() + HEADING_OVER_NAMES + 2. * tool + TOOLS_GAP + TOOLS_INSET
}

/// `by_hand` is the width the user chose, at 100%.
pub(super) fn fit(theme: &SegalTheme, base: &cpui::Theme, window: f32, by_hand: Option<f32>, needs: Needs) -> Fit {
    let scale = scale(theme);
    let heading = heading_width(theme, base, needs.heading);
    let most = (MOST * scale).min((window * SHARE).floor()).max(heading);
    let own = automatic(theme, scale, window).clamp(heading, most);
    // Its own width may be less than that with larger text. Moving its edge starts from there.
    let least = (LEAST * scale).min(own).max(heading);
    let shown = by_hand.map_or(own, |width| (width * scale).clamp(least, most));
    // A name that is cut at 100% too may be cut as much: only the larger text folds the list.
    let plain = unscaled(theme);
    let wanted = by_hand.unwrap_or_else(|| automatic(&plain, 1., window));
    let name = needs.name.min(name_room(&plain, wanted));
    Fit { shown, least, most, names: name * scale <= name_room(theme, shown) + 0.5 }
}

/// The width to open the sidebar with where its own shows the names cut: that of 100%, enlarged as
/// the text is.
pub(super) fn opened(theme: &SegalTheme, base: &cpui::Theme, window: f32, by_hand: Option<f32>, needs: Needs) -> Option<f32> {
    let fits = fit(theme, base, window, by_hand, needs);
    if fits.names {
        return by_hand;
    }
    let wanted = by_hand.unwrap_or_else(|| automatic(&unscaled(theme), 1., window));
    Some(wanted.min(fits.most / scale(theme)).floor())
}

/// The right edge of the sidebar while the user moves it.
#[derive(Debug, Clone, Copy)]
struct Grip {
    /// The pointer and the width at the press.
    pointer: f32,
    width: f32,
    /// The width now, at 100%.
    now: f32,
    moved: bool,
}

#[derive(Debug, Default)]
pub(super) struct ListWidth {
    pub needs: Needs,
    /// The width the user chose, at 100%.
    saved: Option<f32>,
    grip: Option<Grip>,
    hovered: bool,
}

impl ListWidth {
    /// Measures what the list shows this frame.
    pub fn measure<'a>(&mut self, ui: &mut Ui<'_>, names: impl Iterator<Item = &'a str>) {
        let font = cpui::Font::ui(rail::NAME_SIZE);
        let fonts = ui.font_system();
        let name = names.map(|name| fonts.measure(font, name)).fold(0., f32::max);
        let heading = fonts.measure(font.weight(FontWeight::SEMIBOLD), &words::WORKFLOWS.to_string());
        self.needs = Needs { name, heading };
    }

    /// Takes over the saved width. 0 is none.
    pub fn sync(&mut self, saved: i64) {
        self.saved = (saved > 0).then_some(saved as f32);
    }

    fn by_hand(&self) -> Option<f32> {
        self.grip.filter(|grip| grip.moved).map(|grip| grip.now).or(self.saved)
    }

    pub fn fit(&self, theme: &SegalTheme, base: &cpui::Theme, window: f32) -> Fit {
        fit(theme, base, window, self.by_hand(), self.needs)
    }

    /// Changes the width, where it is another one, and has it saved.
    fn set(&mut self, width: Option<f32>, actions: &mut Vec<NodeGraphAction>) {
        if self.saved != width {
            self.saved = width;
            actions.push(NodeGraphAction::SidebarWidth(width.map_or(0, |width| width as i64)));
        }
    }

    /// The user opens the sidebar where its own width would fold it again.
    pub fn open(&mut self, theme: &SegalTheme, base: &cpui::Theme, window: f32, actions: &mut Vec<NodeGraphAction>) {
        let width = opened(theme, base, window, self.saved, self.needs);
        self.set(width, actions);
    }

    /// The right edge of the open sidebar, over the room between it and what stands beside it,
    /// `room` wide and as high as the sidebar. It is seen under the pointer, while it is moved and
    /// with the keyboard on it. Returns whether it has the keyboard.
    pub fn edge(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, window: f32, (room, height): (f32, f32), blocked: bool, actions: &mut Vec<NodeGraphAction>) -> bool {
        let scale = scale(theme);
        let base = ui.theme();
        let fit = self.fit(theme, &base, window);
        let (name, hint) = (words::RESIZE.to_string(), words::RESIZE_HINT.to_string());
        let says = format!("{hint}\n{}", words::RESIZE_KEYS);
        let lit = ui.animate("sidebar-edge", f32::from(self.grip.is_some() || self.hovered));
        let edge = ui.canvas(room, height).keys(&[Key::Left, Key::Right, Key::Home, Key::End, Key::Down])
            .aria_role(cpui::accesskit::Role::Splitter).aria_label(&name).aria_description(&says)
            .aria_range(f64::from(fit.shown), f64::from(fit.least), f64::from(fit.most))
            .paint(|p| {
                let shown = if p.theme().motion_enabled(cpui::MotionEffect::Feedback) {
                    lit
                } else {
                    f32::from(self.grip.is_some() || p.response().hovered())
                };
                let color = base.accent;
                p.rounded(Rect::new((room / 2. - 1.).round(), 0., 2., height), 1., color.alpha(color.a * shown));
            });
        let hovered_now = !blocked && edge.hovered();
        if hovered_now != self.hovered {
            self.hovered = hovered_now;
            if ui.theme().motion_enabled(cpui::MotionEffect::Feedback) {
                ui.request_repaint();
            }
        }
        if blocked {
            self.grip = None;
            return edge.focused();
        }
        if edge.hovered() || self.grip.is_some() {
            ui.set_cursor(cpui::CursorIcon::ResizeHorizontal);
        }
        if self.grip.is_none() {
            segal_cpui::tooltip(ui, theme, &edge, &hint).side(Side::Right).align(Align::Center);
        }
        let at = |width: f32| (width.clamp(fit.least, fit.most) / scale).round();
        match (edge.pressed(), ui.input().pointer, self.grip) {
            (true, Some((x, _)), None) => self.grip = Some(Grip { pointer: x, width: fit.shown, now: 0., moved: false }),
            (true, Some((x, _)), Some(grip)) if grip.moved || x != grip.pointer => {
                let now = at(grip.width + x - grip.pointer);
                self.grip = Some(Grip { now, moved: true, ..grip });
                if now != grip.now {
                    ui.request_repaint();
                }
            }
            (false, _, Some(grip)) => {
                self.grip = None;
                if grip.moved {
                    self.set(Some(grip.now), actions);
                }
                ui.request_repaint();
            }
            _ => {}
        }
        let reset = edge.double_clicked();
        let to = if !edge.focused() {
            None
        } else if ui.take_key(Key::Left) {
            Some(at(fit.shown - STEP))
        } else if ui.take_key(Key::Right) {
            Some(at(fit.shown + STEP))
        } else if ui.take_key(Key::Home) {
            Some(at(fit.least))
        } else if ui.take_key(Key::End) {
            Some(at(fit.most))
        } else {
            None
        };
        if reset || (edge.focused() && ui.input().shift && ui.take_key(Key::Down)) {
            // The sidebar stays open under the pointer, also where its own width would fold it.
            self.set(opened(theme, &base, window, None, self.needs), actions);
            ui.request_repaint();
        } else if let Some(to) = to {
            self.set(Some(to), actions);
            ui.request_repaint();
        }
        edge.focused()
    }
}

#[cfg(test)]
mod tests {
    use super::super::rail::tests::Shown;
    use super::*;
    use cpui::accesskit::{Node, Role};

    /// "既定のワークフロー" and "ワークフロー" at 14 px.
    const NEEDS: Needs = Needs { name: 126., heading: 86. };

    fn at(scale: i64, window: f32, by_hand: Option<f32>, needs: Needs) -> Fit {
        let theme = SegalTheme::lilac().with_ui_scaling(scale);
        fit(&theme, &theme.to_cpui_theme(), window, by_hand, needs)
    }

    #[test]
    fn a_name_is_cut_at_100_percent_and_folds_the_sidebar_once_larger_text_cuts_more_of_it() {
        for window in [680., 870., 959., 960., 1280., 1920.] {
            for name in [0., 60., 126., 200., 900.] {
                let needs = Needs { name, ..NEEDS };
                assert!(at(75, window, None, needs).names && at(100, window, None, needs).names, "{name} in {window}");
                // A width of the user's grows with the text, so it shows as much of the names.
                for by_hand in [200., 260., 320.] {
                    for scale in [125, 150, 200] {
                        let fits = at(scale, window, Some(by_hand), needs);
                        let free = by_hand * scale as f32 / 100. <= fits.most;
                        assert!(fits.names || !free, "{name} in {window} at {scale}%, {by_hand} by hand: {fits:?}");
                    }
                }
            }
        }
        // The window of a new installation: the default workflow's name is as long as this.
        assert!(name_room(&SegalTheme::lilac(), NARROW) >= NEEDS.name);
        assert!(!at(200, 870., None, NEEDS).names && !at(150, 870., None, NEEDS).names);
        // Short names stay for longer.
        assert!(at(150, 870., None, Needs { name: 56., ..NEEDS }).names);
        assert!(at(200, 1920., None, NEEDS).names);
    }

    #[test]
    fn the_width_stays_between_the_heading_and_half_the_window() {
        for scale in [100, 150, 200] {
            for window in [680., 870., 1280., 2560.] {
                let (small, large) = (at(scale, window, Some(100.), NEEDS), at(scale, window, Some(2000.), NEEDS));
                assert_eq!((small.shown, large.shown), (small.least, large.most), "{window} at {scale}%");
                assert!(large.most <= window / 2. && large.most <= MOST * scale as f32 / 100., "{window} at {scale}%: {large:?}");
                assert!(small.least < large.most, "{window} at {scale}%: {small:?}");
            }
        }
        assert_eq!([870., 960., 1280., 1920.].map(|window| at(100, window, None, NEEDS).shown), [234., 262., 262., 262.]);
    }

    #[test]
    fn its_own_width_and_its_limits_grow_with_the_text() {
        // In a wide window the width grows with the text up to a quarter of it. A name that is as
        // long as its room at 100% is what the sidebar has to show.
        assert_eq!([100, 125, 150, 200].map(|scale| at(scale, 1920., None, NEEDS).shown), [262., 335., 405., 480.]);
        assert_eq!([100, 150].map(|scale| at(scale, 1920., None, NEEDS).least), [LEAST, 1.5 * LEAST]);
        assert_eq!([100, 150].map(|scale| at(scale, 1920., None, NEEDS).most), [MOST, 1.5 * MOST]);
    }

    #[test]
    fn a_saved_width_is_taken_over_and_none_is_its_own() {
        let mut width = ListWidth::default();
        for (saved, by_hand) in [(260, Some(260.)), (1, Some(1.)), (0, None), (-1, None)] {
            width.sync(saved);
            assert_eq!(width.by_hand(), by_hand, "{saved}");
        }
    }

    #[test]
    fn the_heading_and_its_buttons_just_fit_in_the_narrowest_sidebar() {
        for (language, scale) in [("ja", 200), ("en", 200), ("ja", 175)] {
            let _language = astarot_i18n::testing::use_language(language);
            // By hand it can be made as narrow as the words over the list let it.
            let mut shown = Shown::new((870., 720.), scale);
            shown.open();
            shown.0.view.sidebar.width.sync(1);
            shown.0.view.sidebar.width.needs = Needs::default();
            shown.frames(2);
            let theme = shown.0.theme;
            let needs = shown.0.view.sidebar.width.needs.heading;
            let (heading, plus) = (shown.heading(), shown.place(ng::stage2::NEW_WORKFLOW));
            // The words are whole, with room before the button after them.
            assert!(heading.w >= needs * scale as f32 / 100. - 1., "{language} {scale}%: {needs} in {heading:?}");
            let room = plus.x - heading.x - heading.w;
            assert!(room >= HEADING_OVER_NAMES - 1., "{language} {scale}%: {heading:?} {plus:?}");
            // Nor is there more room than that where the heading is what the narrowest width is for.
            let base = theme.to_cpui_theme();
            if shown.0.view.sidebar.width.fit(&theme, &base, 870.).shown == heading_width(&theme, &base, needs) {
                assert!(room <= HEADING_OVER_NAMES + 1., "{language} {scale}%: {heading:?} {plus:?}");
            }
        }
    }

    #[test]
    fn a_line_down_the_middle_of_the_edge_shows_it_under_the_pointer() {
        let mut shown = Shown::new((1280., 720.), 100);
        shown.open();
        let r = edge(&shown).unwrap().1;
        let y = r.y + r.h / 2.;
        let across = |shown: &Shown| (r.x as u32..(r.x + r.w) as u32).map(|x| shown.pixel(x as f32, y)).collect::<Vec<_>>();
        let rest = across(&shown);
        shown.1.input.pointer = Some((r.x + 1., y));
        shown.frames(2);
        let lit = across(&shown);
        let line: Vec<usize> = (0..lit.len()).filter(|&x| lit[x] != rest[x]).collect();
        let middle = (r.w / 2. - 1.).round() as usize;
        assert_eq!(line, [middle, middle + 1], "{r:?}: {rest:?} and {lit:?}");
        let accent = shown.0.theme.to_cpui_theme().accent;
        let accent = [accent.r, accent.g, accent.b].map(|part| (part * 255.).round() as i32);
        for x in line {
            assert!((0..3).all(|i| (i32::from(lit[x][i]) - accent[i]).abs() <= 3), "{:?}, not {accent:?}", lit[x]);
        }
    }

    #[test]
    fn a_press_on_the_edge_that_does_not_move_it_saves_nothing() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((1280., 720.), 100);
        shown.open();
        let before = width(&shown);
        drag(&mut shown, 0.);
        assert_eq!(width(&shown), before);
        // Down sets it back only with Shift.
        shown.0.view.sidebar.width.sync(300);
        shown.frames(2);
        shown.1.input.push_key(Key::Down);
        shown.frames(2);
        assert_eq!(width(&shown).0, 300.);
    }

    #[test]
    fn a_sidebar_opened_by_hand_is_wide_enough_for_the_names() {
        for scale in [100, 125, 150, 175, 200] {
            let theme = SegalTheme::lilac().with_ui_scaling(scale);
            let base = theme.to_cpui_theme();
            for window in [680., 870., 1280., 1920.] {
                for name in [60., 126., 900.] {
                    let needs = Needs { name, ..NEEDS };
                    for by_hand in [None, Some(200.), Some(480.)] {
                        let width = opened(&theme, &base, window, by_hand, needs);
                        assert!(fit(&theme, &base, window, width, needs).names, "{name} in {window} at {scale}%: {by_hand:?} to {width:?}");
                        if fit(&theme, &base, window, by_hand, needs).names {
                            assert_eq!(width, by_hand, "one that fits stays");
                        }
                    }
                }
            }
        }
    }

    fn edge(shown: &Shown) -> Option<(Node, Rect)> {
        let nodes = shown.1.accessibility().nodes;
        let node = nodes.into_iter().map(|(_, n)| n).find(|n| n.role() == Role::Splitter)?;
        let r = node.bounds()?;
        Some((node, Rect::new(r.x0 as f32, r.y0 as f32, r.width() as f32, r.height() as f32)))
    }

    /// The width of the open sidebar, as assistive technology has it, and the last one to save.
    fn width(shown: &Shown) -> (f32, Option<i64>) {
        let saved = shown.0.done.iter().rev().find_map(|action| if let NodeGraphAction::SidebarWidth(width) = action { Some(*width) } else { None });
        (edge(shown).unwrap().0.numeric_value().unwrap() as f32, saved)
    }

    fn drag(shown: &mut Shown, by: f32) {
        let r = edge(shown).unwrap().1;
        let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
        shown.1.input.pointer = Some((x, y));
        shown.frames(1);
        (shown.1.input.pressed, shown.1.input.down) = (true, true);
        shown.frames(1);
        shown.1.input.pressed = false;
        for part in [0.5, 1.] {
            shown.1.input.pointer = Some((x + by * part, y));
            shown.frames(2);
        }
        (shown.1.input.down, shown.1.input.released) = (false, true);
        shown.frames(1);
        shown.1.input.released = false;
        shown.1.input.pointer = None;
        shown.frames(2);
    }

    #[test]
    fn the_right_edge_changes_the_width_by_a_drag_and_by_keys_and_goes_back_to_its_own() {
        let _language = astarot_i18n::testing::use_language("ja");
        for (scale, window) in [(100, 1280.), (150, 1280.), (100, 870.)] {
            let factor = scale as f32 / 100.;
            let mut shown = Shown::new((window, 720.), scale);
            assert!(edge(&shown).is_none(), "the rail has one width");
            shown.open();
            let own = width(&shown);
            let (node, place) = edge(&shown).unwrap();
            // Over the room beside the sidebar, on none of its buttons and rows.
            let last = shown.place(words::FOLD_LIST);
            assert!(place.x >= last.x + last.w && place.w >= 8. && place.h > 600., "{place:?}");
            assert_eq!(node.label(), Some(words::RESIZE.to_string()).as_deref());

            drag(&mut shown, 60. * factor);
            let wide = width(&shown);
            // It is kept in whole pixels at 100%.
            assert_eq!(wide.1, Some((own.0 / factor + 60.).round() as i64), "{scale}%");
            assert!((wide.0 - own.0 - 60. * factor).abs() <= factor / 2., "{scale}%: {wide:?} from {own:?}");
            assert!((edge(&shown).unwrap().1.x - place.x - 60. * factor).abs() <= factor / 2. + 0.5, "{scale}%");
            // It stops at its limits and saves once a drag.
            drag(&mut shown, -2000.);
            let least = width(&shown).0;
            let words = shown.0.view.sidebar.width.needs.heading * factor;
            assert!(least < own.0 && shown.heading().w >= words - 1., "{scale}%: {least}, {words} in {:?}", shown.heading());
            let saves = shown.0.done.iter().filter(|action| matches!(action, NodeGraphAction::SidebarWidth(_))).count();
            drag(&mut shown, -30.);
            assert_eq!(shown.0.done.iter().filter(|action| matches!(action, NodeGraphAction::SidebarWidth(_))).count(), saves);

            // The press left the keyboard on the edge.
            shown.1.input.push_key(Key::Right);
            shown.frames(2);
            assert!((width(&shown).0 - least - STEP).abs() <= 2., "{scale}%: {:?} from {least}", width(&shown));
            shown.1.input.push_key(Key::End);
            shown.frames(2);
            let most = width(&shown).0;
            assert!(most > wide.0 && most <= window / 2., "{scale}%: {most}");
            shown.1.input.push_key(Key::Left);
            shown.frames(2);
            assert!((most - STEP - width(&shown).0).abs() <= 2., "{scale}%");
            shown.1.input.push_key(Key::Home);
            shown.frames(2);
            assert!((width(&shown).0 - least).abs() <= 2., "{scale}%");
            shown.1.input.shift = true;
            shown.1.input.push_key(Key::Down);
            shown.frames(2);
            shown.1.input.shift = false;
            assert_eq!(width(&shown).0, own.0, "{scale}%");
        }
    }

    #[test]
    fn large_text_folds_the_sidebar_and_its_button_opens_it_wide_enough() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = Shown::new((870., 654.), 100);
        shown.open();
        assert!(edge(&shown).is_some());
        for scale in [200, 150] {
            shown.0.theme = SegalTheme::lilac().with_ui_scaling(scale).with_reduced_motion(true);
            shown.frames(3);
            assert!(edge(&shown).is_none() && shown.button(words::EXPAND).is_some(), "{scale}%");
        }
        // Nothing is saved for that: with the text back at its size the sidebar is as it was.
        assert!(!shown.0.done.iter().any(|action| matches!(action, NodeGraphAction::Collapse(true) | NodeGraphAction::SidebarWidth(_))));
        shown.click(words::EXPAND);
        assert!(edge(&shown).is_some());
        assert_eq!(width(&shown), (351., Some(234)));
        // Shorter names need no other width.
        let mut shown = Shown::new((870., 654.), 100);
        shown.open();
        assert!(!shown.0.done.iter().any(|action| matches!(action, NodeGraphAction::SidebarWidth(_))));
    }

    #[test]
    fn every_name_is_whole_in_an_open_sidebar_with_larger_text() {
        // As the rows cut their names: against the room they really have.
        for language in ["ja", "en"] {
            let _language = astarot_i18n::testing::use_language(language);
            for (window, scale) in [(870., 100), (870., 125), (870., 200), (1280., 125), (1280., 200), (1920., 150)] {
                let mut shown = Shown::new((window, 720.), scale);
                shown.open();
                let nodes = shown.1.accessibility().nodes;
                let row = nodes.iter().find_map(|(_, n)| n.label()?.starts_with("1 / 3  ").then(|| n.bounds()).flatten()).expect("the first row");
                let theme = shown.0.theme;
                let start = Column::new(&theme, LIST_INSET).names(&theme);
                let room = name_room(&theme, width(&shown).0);
                // Where the name starts differs by a pixel or two: the mark is on whole pixels.
                assert!((row.width() as f32 - start - room).abs() <= 3., "{language} {window} {scale}%: {} beside {room}", row.width() as f32 - start);
                let name = shown.0.view.sidebar.width.needs.name * scale as f32 / 100.;
                assert!(name <= room + 0.5, "{language} {window} {scale}%: {name} in {room}");
            }
        }
    }

    #[test]
    fn sidebar_edge_hover_eases_with_feedback_motion_and_snaps_when_reduced() {
        use cpui::{App, Context, Offscreen};
        use std::time::{Duration, Instant};

        struct EdgeApp {
            theme: SegalTheme,
            width: ListWidth,
            actions: Vec<NodeGraphAction>,
        }
        impl App for EdgeApp {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let _ = self.width.edge(ui, &self.theme, 1000., (10., 200.), false, &mut self.actions);
            }
        }

        let start = Instant::now();
        for reduced in [false, true] {
            let theme = SegalTheme::lilac().with_reduced_motion(reduced);
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(20., 200., 1.).unwrap();
            let mut app = EdgeApp { theme, width: ListWidth::default(), actions: Vec::new() };
            let mut ms = 0_u64;
            let mut step = |ctx: &mut Context, app: &mut EdgeApp, delta_ms: u64| {
                ms += delta_ms;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                ctx.frame(&mut target, app)
            };
            step(&mut ctx, &mut app, 0);
            step(&mut ctx, &mut app, 16);

            ctx.input.pointer = Some((5., 100.));
            let first = step(&mut ctx, &mut app, 16);
            assert!(app.width.hovered, "reduced={reduced}");
            assert_eq!(first.repaint, !reduced, "reduced={reduced}");
            if !reduced {
                let mid = step(&mut ctx, &mut app, 32);
                assert!(mid.repaint, "still easing mid-hover");
                for _ in 0..4 {
                    step(&mut ctx, &mut app, 48);
                }
                let settled = step(&mut ctx, &mut app, 48);
                assert!(!settled.repaint, "settles after hover ease-in");
            }

            ctx.input.pointer = None;
            let leave = step(&mut ctx, &mut app, 16);
            assert!(!app.width.hovered, "reduced={reduced}");
            assert_eq!(leave.repaint, !reduced, "reduced={reduced}");
        }
    }
}
