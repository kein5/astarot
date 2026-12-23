//! What stands over the list of workflows in the open sidebar: the search that narrows the list to
//! the names it finds, and the icon that folds the list under its heading. The rail and the page it
//! opens always have every workflow.
use super::rail::Column;
use super::sidebar::{icon_buttons, icon_side};
use crate::drawn_button::drawn_button;
use super::*;
use ng::sidebar as words;

/// The colors and the size of the buttons over the list. They stop growing where those of the rail
/// do: the list needs the height more.
pub(super) fn tool_buttons(ui: &Ui<'_>, theme: &SegalTheme, column: Column) -> cpui::Theme {
    let base = icon_buttons(ui.theme(), icon_side(theme));
    // One that is not pressed is as plain to see as the others.
    cpui::Theme { control_height_sm: column.tool_side(ui), muted_foreground: base.foreground, ..base }
}

/// The room left of the text in the search field.
const FIELD_INSET: f32 = 10.;

#[derive(Debug, Default)]
pub(super) struct ListTools {
    /// What the list is narrowed to, while the search is open.
    query: Option<String>,
    folded: bool,
    focus: Option<Focus>,
    /// Whether the search field had the keyboard when it was last drawn.
    typing: bool,
}

/// Where the keyboard goes once it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Field,
    Button,
}

impl ListTools {
    pub fn folded(&self) -> bool {
        self.folded
    }

    /// Whether the search field is open.
    pub fn searches(&self) -> bool {
        self.query.is_some()
    }

    /// Whether the search field has the keyboard.
    pub fn typing(&self) -> bool {
        self.typing
    }

    /// Whether the list leaves out what the search does not find.
    pub fn narrows(&self) -> bool {
        self.query.as_ref().is_some_and(|query| !query.trim().is_empty())
    }

    pub fn finds(&self, name: &str) -> bool {
        let Some(query) = &self.query else { return true };
        let name = search::normalize_search(name);
        search::normalize_search(query).split_whitespace().all(|word| name.contains(word))
    }

    /// Shows every row again, as for a workflow that is about to be added.
    pub fn show_all(&mut self) {
        *self = Self::default();
    }

    /// The search at the right end of the sidebar's first row: a button that opens to its left into
    /// a field of the same height, and is the end of that field while it is open. The button keeps
    /// its place and the row its height, so that nothing else moves. Returns whether the keyboard is
    /// in it.
    pub fn search(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, column: Column, blocked: bool) -> bool {
        let name = words::FIND.to_string();
        let focus = if blocked { None } else { self.focus.take() };
        let side = column.tool_side(ui);
        let motion = cpui::Motion::new(if theme.motion.reduced { 0. } else { theme.motion.normal });
        let grown = ui.animate_with("find-workflows", f32::from(self.query.is_some()), motion);
        let lit = ui.animate("find-workflows-focus", f32::from(self.typing));
        let mut close = false;
        let mut keys = false;
        ui.row().w_fill().justify_end().children(|ui| {
            let width = side + (ui.available_width() - side).max(0.) * grown;
            let base = ui.theme();
            let (ground, edge) = (theme.palette.surface, theme.palette.field_border.mix(base.accent, lit));
            let shell = ui.row().w(width).h(side).items_center().justify_end().rounded(base.radius).when(grown > 0., |shell| {
                // The ground comes in while it still has the shape of the button.
                let shown = (4. * grown).min(1.);
                let shell = shell.bg(ground.alpha(shown)).border(1., edge.alpha(shown));
                if lit > 0. { shell.ring(3., base.ring.alpha(base.ring.a * lit)) } else { shell }
            });
            let ((field, button), shell) = shell.children_with_response(|ui| {
                let field = self.query.as_mut().map(|query| {
                    // It is cut at the box's edge while the box is narrower than what it holds.
                    ui.column().w_fill().h(side).justify_center().overflow_hidden().pl(FIELD_INSET).children(|ui| {
                        ui.text_input(query).small().unframed().clearable().w_fill().placeholder(&name).aria_label(&name).response()
                    })
                });
                let mut open = field.is_some();
                let mut colors = tool_buttons(ui, theme, column);
                // The field is the ground of the button while it is open.
                colors.secondary = colors.secondary.alpha(0.);
                let button = ui.with_theme(colors, |ui| {
                    ui.toggle(&mut open, "").small().icon(IconName::Search).icon_only().aria_label(&name).tooltip(&name).response()
                });
                (field, button)
            });
            if let Some(field) = field {
                // The field has no room of its own around its text: a press there is one in it.
                if focus == Some(Focus::Field) || (shell.clicked() && !blocked) {
                    ui.focus(&field);
                }
                // CPUI takes the keyboard out of the field on Escape.
                close = !blocked && field.lost_focus() && ui.input().preedit.is_empty() && ui.input().keys.contains(&Key::Escape);
                if field.changed() || field.focused() != self.typing {
                    self.typing = field.focused();
                    ui.request_repaint();
                }
            } else {
                self.typing = false;
            }
            if focus == Some(Focus::Button) {
                ui.focus(&button);
            }
            keys = self.typing || button.focused();
            if button.changed() && !blocked {
                if self.query.is_some() {
                    close = true;
                } else {
                    // What it finds is seen at once, also in a list that was folded.
                    *self = Self { query: Some(String::new()), focus: Some(Focus::Field), ..Self::default() };
                    ui.request_repaint();
                }
            }
        });
        if close {
            (self.query, self.focus) = (None, Some(Focus::Button));
            ui.take_key(Key::Escape);
            ui.request_repaint();
        }
        keys
    }

    /// The icon at the start of the heading, `height` high: the one the rail has for all workflows,
    /// at the same place. A press on it folds the list and opens it again, and one on the words
    /// after it leads to the graph. Returns whether it has the keyboard.
    pub fn fold(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, column: Column, height: f32, blocked: bool) -> bool {
        let name = if self.folded { words::UNFOLD_LIST } else { words::FOLD_LIST }.to_string();
        let (base, side) = (ui.theme(), icon_side(theme));
        let (left, width) = (column.center() - height / 2., column.heading_start(height));
        let mut colors = *theme;
        colors.palette.secondary_hover = base.muted;
        // The key keeps the keyboard on the button when its name changes.
        let button = ui.column().w(width).pl(left).children(|ui| {
            ui.with_theme(cpui::Theme { control_height_sm: height, ..base }, |ui| ui.key("fold-workflows", |ui| {
                let face = |p: &mut cpui::Painter<'_>| p.icon(IconName::List, super::rail::icon_box(p, side), base.foreground);
                drawn_button(ui, &colors, (cpui::Sizing::FILL, height), face, |ui| {
                    ui.button("").small().ghost().w_fill().aria_label(&name).response()
                })
            }))
        });
        ui.tooltip(&button, &name);
        let pressed = button.clicked();
        if pressed && !blocked {
            *self = Self { folded: !self.folded, ..Self::default() };
            ui.request_repaint();
        }
        button.focused()
    }

    /// The line in place of the rows when the search finds none.
    pub fn show_none(ui: &mut Ui<'_>, theme: &SegalTheme, left: f32) {
        ui.column().w_fill().h_fill().pl(left).pt(theme.spacing.small).children(|ui| {
            ui.text(words::FIND_NONE.to_string())
                .text_size(theme.typography.description)
                .text_color(theme.palette.secondary_text);
        });
    }
}

/// Where the row `id`, dropped at `to` among the rows `shown`, goes among all of them: the built-in
/// workflow, then the `saved` ones. It lands beside the rows it was dropped between.
pub(super) fn place_among_all(saved: &[u64], shown: &[u64], id: u64, to: usize) -> usize {
    let all: Vec<u64> = std::iter::once(0).chain(saved.iter().copied()).filter(|&row| row != id).collect();
    let place = |row: u64| all.iter().position(|&other| other == row);
    let others: Vec<u64> = shown.iter().copied().filter(|&row| row != id).collect();
    let at = |index: usize| others.get(index).copied().and_then(place);
    at(to).or_else(|| Some(at(to.min(others.len()).checked_sub(1)?)? + 1)).unwrap_or(all.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_found_by_its_words_in_any_width_and_case() {
        let tools = |query: &str| ListTools { query: Some(query.to_owned()), ..Default::default() };
        for (query, name, found) in [
            ("", "字幕だけ", true),
            ("  ", "字幕だけ", true),
            ("字幕", "字幕と読み上げ", true),
            ("ｓｔｒｅａｍ", "Stream 2", true),
            ("ｽﾄﾘｰﾑ", "ストリーム用", true),
            ("2 stream", "Stream 2", true),
            ("ocr", "字幕だけ", false),
        ] {
            assert_eq!(tools(query).finds(name), found, "{query:?} in {name:?}");
        }
        assert!(ListTools::default().finds("字幕だけ"));
        assert!(!tools(" ").narrows() && tools("a").narrows() && !ListTools::default().narrows());
    }

    #[test]
    fn a_row_dropped_in_a_narrowed_list_lands_beside_the_rows_it_was_dropped_between() {
        let saved = [1, 2, 3, 4, 5];
        for (shown, id, to, place) in [
            // With every row shown, nothing changes.
            (&[0, 1, 2, 3, 4, 5][..], 4, 1, 1),
            (&[0, 1, 2, 3, 4, 5], 1, 5, 5),
            (&[0, 1, 2, 3, 4, 5], 3, 0, 0),
            // Before the first row found, between two, and after the last.
            (&[2, 4, 5], 5, 0, 2),
            (&[2, 4, 5], 2, 1, 4),
            (&[1, 3], 1, 1, 3),
            // An unsaved workflow stands after the saved ones.
            (&[1, 3, 90], 1, 1, 3),
            (&[1, 90], 1, 1, 5),
        ] {
            assert_eq!(place_among_all(&saved, shown, id, to), place, "{id} to {to} in {shown:?}");
        }
    }

    use super::rail::tests::Shown;
    use cpui::accesskit::Role;

    /// The sidebar open, with a workflow the search for "plan" leaves out between two it finds.
    fn open_sidebar(size: (f32, f32), scale: i64) -> Shown {
        let mut shown = Shown::new(size, scale);
        let mut third = shown.0.projects.default.duplicate("Ｐｌａｎ C".into());
        (third.id, third.revision) = (3, 1);
        shown.0.projects.saved[1].name = "Stream".into();
        shown.0.projects.saved.push(third);
        shown.open();
        shown
    }

    /// The names in the list, from the top.
    fn listed(shown: &Shown) -> Vec<String> {
        let nodes = shown.1.accessibility().nodes;
        let mut rows: Vec<_> = nodes.iter().filter_map(|(_, n)| {
            let (place, rest) = n.label()?.split_once("  ")?;
            place.split_once(" / ")?.0.parse::<usize>().ok()?;
            Some((n.bounds()?.y0, rest.split("  ").next()?.to_owned()))
        }).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.into_iter().map(|(_, name)| name).collect()
    }

    fn focused(shown: &Shown) -> Option<String> {
        let tree = shown.1.accessibility();
        tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label().map(str::to_owned))
    }

    fn write(shown: &mut Shown, words: &str) {
        shown.1.input.text = words.into();
        shown.frames(1);
        shown.1.input.text.clear();
        shown.frames(2);
    }

    fn press(shown: &mut Shown, key: Key) {
        shown.1.input.push_key(key);
        shown.frames(3);
    }

    #[test]
    fn undo_and_redo_in_the_search_field_are_those_of_its_text() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = open_sidebar((1280., 900.), 100);
        let saved = shown.0.projects.saved[0].name.clone();
        shown.0.view.open_plan(1, &shown.0.projects);
        shown.0.view.rename_current_plan("Edited".into());
        shown.frames(3);
        let name = |shown: &Shown| shown.0.view.current_project(&shown.0.projects).name.clone();
        shown.click(words::FIND);
        write(&mut shown, "stream");
        for (key, rows) in [(Key::Undo, 4), (Key::Redo, 1), (Key::Undo, 4), (Key::Undo, 4)] {
            press(&mut shown, key);
            assert_eq!((listed(&shown).len(), name(&shown).as_str()), (rows, "Edited"));
        }
        // Tab leaves the field open and takes the keyboard to its button: the keys are the graph's.
        press(&mut shown, Key::Tab);
        assert!(field(&shown).is_some() && !shown.0.view.sidebar.tools.typing());
        press(&mut shown, Key::Undo);
        assert_eq!(name(&shown), saved);
        press(&mut shown, Key::Redo);
        assert_eq!(name(&shown), "Edited");
        // Back in the field and undone in one go.
        write(&mut shown, "");
        shown.1.input.shift = true;
        shown.1.input.push_key(Key::Tab);
        shown.1.input.push_key(Key::Undo);
        shown.frames(1);
        shown.1.input.shift = false;
        shown.frames(2);
        assert!(shown.0.view.sidebar.tools.typing());
        assert_eq!(name(&shown), "Edited");
    }

    #[test]
    fn the_search_opens_beside_its_button_moves_nothing_and_narrows_the_list() {
        for (language, scale) in [("ja", 100), ("en", 100), ("ja", 150), ("ja", 200)] {
            let _language = astarot_i18n::testing::use_language(language);
            let mut shown = open_sidebar((1280., 900.), scale);
            let keys = [words::COLLAPSE, words::FIND, ng::stage2::NEW_WORKFLOW, words::FOLD_LIST, words::SETTINGS];
            let places = |shown: &Shown| keys.map(|key| shown.place(key));
            let before = places(&shown);
            let default = words::DEFAULT_NAME.to_string();
            assert_eq!(listed(&shown), [default.as_str(), "Plan A", "Stream", "Ｐｌａｎ C"]);
            // Both last buttons end over the switches, and the one that folds the list is the first.
            assert_eq!((before[1].x, before[1].w), (before[2].x, before[2].w), "{language} {scale}%");
            assert_eq!(before[3].x + before[3].w / 2., before[0].x + before[0].w / 2., "{language} {scale}%");

            shown.click(words::FIND);
            assert_eq!(places(&shown), before, "{language} {scale}%: the field moves nothing");
            assert_eq!(focused(&shown), Some(words::FIND.to_string()));
            let field = field(&shown).expect("the field");
            assert!(field.x0 as f32 >= before[0].x + before[0].w && field.x1 as f32 <= before[1].x, "{language} {scale}%: {field:?}");

            write(&mut shown, "plan");
            assert_eq!(listed(&shown), ["Plan A", "Ｐｌａｎ C"]);
            write(&mut shown, "x");
            assert!(listed(&shown).is_empty());
            let none = words::FIND_NONE.to_string();
            let says = |shown: &Shown| shown.1.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(&none));
            assert!(says(&shown));
            assert_eq!(places(&shown), before, "{language} {scale}%: nothing found");

            press(&mut shown, Key::Escape);
            assert_eq!(listed(&shown).len(), 4);
            assert!(!says(&shown) && shown.1.accessibility().nodes.iter().all(|(_, n)| n.role() != Role::TextInput));
            assert_eq!(focused(&shown), Some(words::FIND.to_string()), "back on the button");
            // The rail opens a page with every workflow, whatever was searched for.
            shown.click(words::FIND);
            write(&mut shown, "stream");
            assert_eq!(listed(&shown), ["Stream"]);
            shown.0.view.sidebar.collapsed = true;
            shown.frames(3);
            shown.click(words::WORKFLOWS);
            assert_eq!(listed(&shown).len(), 4);
        }
    }

    #[test]
    fn the_list_folds_under_its_heading_and_opens_for_a_search_and_for_a_new_workflow() {
        let _language = astarot_i18n::testing::use_language("ja");
        for size in [(1280., 720.), (1280., 440.)] {
            let mut shown = open_sidebar(size, 100);
            let keys = [words::FIND, ng::stage2::NEW_WORKFLOW, words::SETTINGS];
            let before = keys.map(|key| shown.place(key));
            let at = shown.place(words::FOLD_LIST);
            shown.click(words::FOLD_LIST);
            assert!(listed(&shown).is_empty(), "{size:?}");
            assert_eq!(shown.place(words::UNFOLD_LIST), at);
            assert_eq!(keys.map(|key| shown.place(key)), before, "{size:?}");
            assert!(shown.button(words::FOLD_LIST).is_none());
            press(&mut shown, Key::Enter);
            assert_eq!(listed(&shown).len(), 4, "the keyboard stays on the button");

            shown.click(words::FOLD_LIST);
            shown.click(words::FIND);
            assert_eq!(listed(&shown).len(), 4);
            write(&mut shown, "stream");
            // Folding ends the search, so that opening the list again shows all of it.
            shown.click(words::FOLD_LIST);
            shown.click(words::UNFOLD_LIST);
            assert_eq!(listed(&shown).len(), 4);
            shown.click(words::FOLD_LIST);
            shown.click(ng::stage2::NEW_WORKFLOW);
            assert!(!shown.0.view.sidebar.tools.folded());
        }
    }

    /// The icon and the words beside it are two buttons: one folds the list and leads nowhere, the
    /// other leads to the graph and folds nothing.
    #[test]
    fn the_icon_folds_the_list_and_the_words_beside_it_lead_to_the_graph() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = open_sidebar((1280., 720.), 100);
        shown.click(words::RESOURCES);
        let press_at = |shown: &mut Shown, x: f32, y: f32| {
            shown.1.input.pointer = Some((x, y));
            (shown.1.input.pressed, shown.1.input.down) = (true, true);
            shown.frames(1);
            (shown.1.input.pressed, shown.1.input.down, shown.1.input.released) = (false, false, true);
            shown.frames(1);
            shown.1.input.released = false;
            shown.frames(2);
        };
        let (icon, heading) = (shown.place(words::FOLD_LIST), shown.place(words::WORKFLOWS));
        let y = icon.y + icon.h / 2.;
        // Up to its last pixel the icon's button folds, and on another screen that screen stays.
        for (x, rows) in [(icon.x + 1., 0), (icon.x + icon.w / 2., 4), (icon.x + icon.w - 1., 0)] {
            press_at(&mut shown, x, y);
            assert_eq!(listed(&shown).len(), rows, "at {x}");
            assert!(shown.0.view.sidebar.shows_resources(), "at {x}");
        }
        // From their first pixel the words lead to the graph, and the list stays as it is.
        press_at(&mut shown, heading.x + 1., y);
        assert!(!shown.0.view.sidebar.shows_resources() && listed(&shown).is_empty());
        shown.click(words::UNFOLD_LIST);
        shown.click(words::RESOURCES);
        press_at(&mut shown, heading.x + 1., y);
        assert!(!shown.0.view.sidebar.shows_resources() && listed(&shown).len() == 4);
    }

    /// Open or folded, the list has the icon the rail has for it, at the same place.
    #[test]
    fn the_icon_that_folds_the_list_is_the_one_the_rail_has_for_it() {
        let _language = astarot_i18n::testing::use_language("ja");
        for scale in [100, 200] {
            let mut shown = open_sidebar((1280., 900.), scale);
            // Every pixel of the icon, by how far it is from the ground, clear of the rail's mark.
            let ink = |shown: &Shown, key: astarot_i18n::Key| {
                let at = shown.place(key);
                let (cx, cy) = ((at.x + at.w / 2.) as u32, (at.y + at.h / 2.) as u32);
                let ground = shown.pixel(cx as f32 - 12., cy as f32 - 12.);
                let differs = |x: u32, y: u32| shown.pixel(x as f32, y as f32).iter().zip(ground).any(|(a, b)| a.abs_diff(b) > 60);
                (cx - 10..cx).flat_map(|x| (0..12u32).map(move |y| (x, y))).filter(|&(x, y)| differs(x, cy - 10 + y)).collect::<Vec<_>>()
            };
            let open = ink(&shown, words::FOLD_LIST);
            assert!(open.len() > 12, "{scale}%: {open:?}");
            shown.click(words::FOLD_LIST);
            assert_eq!(ink(&shown, words::UNFOLD_LIST), open, "{scale}%");
            shown.0.view.sidebar.collapsed = true;
            shown.frames(3);
            assert_eq!(ink(&shown, words::WORKFLOWS), open, "{scale}%");
        }
    }

    #[test]
    fn a_row_moved_in_a_narrowed_list_passes_the_rows_that_are_left_out() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = open_sidebar((1280., 720.), 100);
        shown.click(words::FIND);
        write(&mut shown, "plan");
        // From the search button on, Tab leads over the heading and its two buttons to the rows.
        for _ in 0..5 {
            press(&mut shown, Key::Tab);
        }
        assert!(focused(&shown).is_some_and(|name| name.contains("Plan A")), "{:?}", focused(&shown));
        for key in [Key::Space, Key::Down, Key::Enter] {
            press(&mut shown, key);
        }
        let moved: Vec<_> = shown.0.done.iter().filter_map(|action| if let NodeGraphAction::Reorder(ids) = action { Some(ids.clone()) } else { None }).collect();
        assert_eq!(moved, [vec![2, 3, 1]]);
    }

    #[test]
    fn the_icons_over_the_list_are_small_on_buttons_that_are_not_and_end_over_the_switches() {
        let _language = astarot_i18n::testing::use_language("ja");
        for (scale, most, side) in [(100, 16., 32.), (125, 20., 40.), (200, 20., 40.)] {
            let mut shown = open_sidebar((1280., 900.), scale);
            // What is drawn on a button without a ground: its left and right end, and its height. The
            // edge is left out, as the last button stands in the rounded end of the heading's ground.
            let ink = |shown: &Shown, key: astarot_i18n::Key| {
                let at = shown.place(key);
                let at = Rect::new(at.x + 4., at.y + 4., at.w - 8., at.h - 8.);
                let ground = shown.pixel(at.x + 1., at.y + 1.);
                let spots = (at.y as u32..(at.y + at.h) as u32).flat_map(|y| (at.x as u32..(at.x + at.w) as u32).map(move |x| (x, y)));
                let drawn: Vec<_> = spots.filter(|&(x, y)| shown.pixel(x as f32, y as f32) != ground).collect();
                let (xs, ys) = (drawn.iter().map(|p| p.0), drawn.iter().map(|p| p.1));
                (xs.clone().min().unwrap() as f32, xs.max().unwrap() as f32 + 1., (ys.clone().max().unwrap() - ys.min().unwrap()) as f32 + 1.)
            };
            for key in [words::FIND, ng::stage2::NEW_WORKFLOW, words::FOLD_LIST] {
                let (left, right, height) = ink(&shown, key);
                assert!(right - left <= most && height <= most, "{scale}% {key}: {left} to {right}, {height} high");
                let at = shown.place(key);
                assert!((at.w, at.h) == (side, side), "{scale}% {key}: {at:?}");
            }
            let nodes = shown.1.accessibility().nodes;
            let switch = nodes.iter().find(|(_, n)| n.role() == Role::Switch).and_then(|(_, n)| n.bounds()).expect("a switch");
            // CPUI's room after the track is part of the switch.
            let end = switch.x0 as f32 + switch.width() as f32 * 36. / 44.;
            let right = ink(&shown, words::FIND).1;
            assert!((right - end).abs() <= 1.5, "{scale}%: the magnifier ends at {right} over {end}");
            // The button that folds the sidebar shows the same icon at the same place in the rail.
            let open = ink(&shown, words::COLLAPSE);
            assert!(open.1 - open.0 <= most, "{scale}%: {open:?}");
            shown.0.view.sidebar.collapsed = true;
            shown.frames(3);
            assert_eq!(ink(&shown, words::EXPAND), open, "{scale}%");
        }
    }

    /// The heading differs from the names under it by its weight alone.
    #[test]
    fn the_heading_is_as_large_as_the_names_under_it() {
        for language in ["ja", "en"] {
            let _language = astarot_i18n::testing::use_language(language);
            for (size, scale) in [((1280., 900.), 75), ((1280., 900.), 100), ((1280., 900.), 125), ((1280., 900.), 200), ((1280., 440.), 100)] {
                let mut shown = open_sidebar(size, scale);
                // A workflow with the same word as its name.
                let word = words::WORKFLOWS.to_string();
                shown.0.projects.saved[0].name = word.clone();
                shown.frames(3);
                let at = shown.place(words::WORKFLOWS);
                let at = cpui::accesskit::Rect::new(at.x.into(), at.y.into(), (at.x + at.w).into(), (at.y + at.h).into());
                let row = shown.1.accessibility().nodes.iter().find_map(|(_, n)| n.label()?.contains(&format!("  {word}  ")).then(|| n.bounds()).flatten()).expect("its row");
                // The columns with ink, over the ground at the start.
                let ink = |from: f64, to: f64, (top, bottom): (f64, f64)| {
                    let ground = shown.pixel(from as f32, (top + bottom) as f32 / 2.);
                    let inked = |x: u32| (top as u32..bottom as u32).any(|y| shown.pixel(x as f32, y as f32) != ground);
                    (from as u32..to as u32).filter(|&x| inked(x)).collect::<Vec<_>>()
                };
                let title = ink(at.x0 - 1., f64::from(shown.place(ng::stage2::NEW_WORKFLOW).x), (at.y0 + 4., at.y1 - 4.));
                let mut name = ink(row.x0 + 4., row.x1, (row.y0 + 4., row.y1 - 4.));
                // The mark comes first, as one run of columns.
                let mark = name.windows(2).position(|pair| pair[1] > pair[0] + 1).expect("the name after the mark");
                name.drain(..=mark);
                let width = |columns: &[u32]| (columns[columns.len() - 1] - columns[0]) as f32;
                let (title, name) = (width(&title), width(&name));
                assert!(title >= name - 1.5 && title <= name * 1.12 + 1.5, "{language} {size:?} {scale}%: {word} is {title} px wide over {name} px");
            }
        }
    }

    fn field(shown: &Shown) -> Option<cpui::accesskit::Rect> {
        shown.1.accessibility().nodes.iter().find(|(_, n)| n.role() == Role::TextInput).and_then(|(_, n)| n.bounds())
    }

    /// Where the box around the search button begins: looked for to the left of the button, over
    /// the line of the text.
    fn left_edge(shown: &Shown) -> f32 {
        let button = shown.place(words::FIND);
        let rail = shown.0.theme.palette.rail;
        let ground = [rail.r, rail.g, rail.b].map(|v| (v * 255.).round() as u8);
        let mut x = button.x + button.w / 2.;
        while shown.pixel(x - 1., button.y + 4.) != ground {
            x -= 1.;
        }
        x
    }

    #[test]
    fn the_search_button_grows_to_its_left_into_the_field_it_is_the_end_of() {
        let _language = astarot_i18n::testing::use_language("ja");
        for (scale, reduced) in [(100, false), (100, true), (200, false)] {
            let mut shown = open_sidebar((1280., 900.), scale);
            shown.0.theme = shown.0.theme.with_reduced_motion(reduced);
            shown.1.set_theme(shown.0.theme.to_cpui_theme());
            let button = shown.place(words::FIND);
            let turn = |shown: &mut Shown| {
                shown.1.input.pointer = Some((button.x + button.w / 2., button.y + button.h / 2.));
                (shown.1.input.pressed, shown.1.input.down) = (true, true);
                shown.frames(1);
                (shown.1.input.pressed, shown.1.input.down, shown.1.input.released) = (false, false, true);
                shown.frames(1);
                (shown.1.input.released, shown.1.input.pointer) = (false, None);
                let mut edges = Vec::new();
                for _ in 0..12 {
                    shown.frames(1);
                    assert_eq!(shown.place(words::FIND), button, "{scale}%: the button keeps its place");
                    edges.push(left_edge(shown));
                }
                edges
            };
            let opened = turn(&mut shown);
            let start = opened[11];
            assert!(opened.windows(2).all(|pair| pair[1] <= pair[0]), "{scale}%: {opened:?}");
            assert_eq!(opened[0] > start, !reduced, "{scale}%: {opened:?}");
            let fold = shown.place(words::COLLAPSE);
            assert!(start >= fold.x + fold.w && start < button.x - 100., "{scale}%: {opened:?}");
            // One box holds the text and the button.
            let at = field(&shown).expect("the field");
            assert!(at.x0 as f32 > start && at.x1 as f32 <= button.x, "{scale}%: {at:?} from {start}");
            assert!(((at.y0 + at.y1) as f32 / 2. - (button.y + button.h / 2.)).abs() <= 1., "{scale}%: {at:?} and {button:?}");

            // The words in it are seen, before and after they are written.
            let ink = |shown: &Shown| {
                let at = field(shown).expect("the field");
                let ground = shown.pixel(at.x0 as f32 - 2., button.y + 4.);
                let spots = (at.x0 as u32..at.x0 as u32 + 60).flat_map(|x| (at.y0 as u32 + 1..at.y1 as u32 - 1).map(move |y| (x, y)));
                spots.filter(|&(x, y)| shown.pixel(x as f32, y as f32) != ground).count()
            };
            assert!(ink(&shown) > 60, "{scale}%: {} px of the placeholder", ink(&shown));
            write(&mut shown, "plan");
            assert!(ink(&shown) > 60, "{scale}%: {} px of the text", ink(&shown));

            // A press beside the text is one in the field.
            press(&mut shown, Key::Tab);
            assert_ne!(field(&shown).map(|_| shown.0.view.sidebar.tools.typing), Some(true));
            shown.1.input.pointer = Some((start + 4., button.y + button.h - 5.));
            (shown.1.input.pressed, shown.1.input.down) = (true, true);
            shown.frames(1);
            (shown.1.input.pressed, shown.1.input.down, shown.1.input.released) = (false, false, true);
            shown.frames(1);
            (shown.1.input.released, shown.1.input.pointer) = (false, None);
            write(&mut shown, " c");
            assert_eq!(listed(&shown), ["Ｐｌａｎ C"], "{scale}%");

            let closed = turn(&mut shown);
            assert!(field(&shown).is_none());
            assert!(closed.windows(2).all(|pair| pair[1] >= pair[0]), "{scale}%: {closed:?}");
            assert!(closed[11] >= button.x && (closed[0] < button.x) != reduced, "{scale}%: {closed:?}");
            assert_eq!(listed(&shown).len(), 4);
        }
    }
}
