//! What stands over the list of workflows in the open sidebar: the search that narrows the list to
//! the names it finds, and the button that folds the list under its heading. The rail and the
//! page it opens always have every workflow.
use super::rail::Column;
use super::sidebar::{icon_buttons, icon_side};
use super::*;
use ng::sidebar as words;

/// The colors and the size of the buttons over the list. They stop growing where those of the rail
/// do: the list needs the height more.
pub(super) fn tool_buttons(ui: &Ui<'_>, theme: &SegalTheme, column: Column) -> cpui::Theme {
    let base = icon_buttons(ui.theme(), icon_side(theme));
    // One that is not pressed is as plain to see as the others.
    cpui::Theme { control_height_sm: column.heading_side(ui), muted_foreground: base.foreground, ..base }
}

#[derive(Debug, Default)]
pub(super) struct ListTools {
    /// What the list is narrowed to, while the search is open.
    query: Option<String>,
    folded: bool,
    focus: Option<Focus>,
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

    /// The search at the right end of the sidebar's first row, and its field left of it while it is
    /// open. The row keeps its height, so that nothing under it moves.
    pub fn search(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, column: Column, blocked: bool) {
        let name = words::FIND.to_string();
        let focus = if blocked { None } else { self.focus.take() };
        let mut close = false;
        ui.column().w_fill().children(|ui| {
            let Some(query) = &mut self.query else { return };
            let style = cpui::Theme { control_height_sm: column.heading_side(ui), ..ui.theme() };
            let field = ui.with_theme(style, |ui| ui.text_input(query).small().clearable().w_fill().placeholder(&name).aria_label(&name).response());
            if focus == Some(Focus::Field) {
                ui.focus(&field);
            }
            if field.changed() {
                ui.request_repaint();
            }
            // CPUI takes the keyboard out of the field on Escape.
            close = !blocked && field.lost_focus() && ui.input().preedit.is_empty() && ui.input().keys.contains(&Key::Escape);
        });
        let mut open = self.query.is_some();
        let button = ui.with_theme(tool_buttons(ui, theme, column), |ui| {
            ui.toggle(&mut open, "").small().icon(IconName::Search).icon_only().aria_label(&name).tooltip(&name).response()
        });
        if focus == Some(Focus::Button) {
            ui.focus(&button);
        }
        if button.changed() && !blocked {
            close = !open;
            if open {
                // What it finds is seen at once, also in a list that was folded.
                *self = Self { query: Some(String::new()), folded: false, focus: Some(Focus::Field) };
                ui.request_repaint();
            }
        }
        if close {
            (self.query, self.focus) = (None, Some(Focus::Button));
            ui.take_key(Key::Escape);
            ui.request_repaint();
        }
    }

    /// The button that folds the list, with the way it goes: up to fold it, down to open it.
    pub fn fold(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, column: Column, blocked: bool) {
        let (icon, name) = if self.folded { (IconName::ChevronDown, words::UNFOLD_LIST) } else { (IconName::ChevronUp, words::FOLD_LIST) };
        let name = name.to_string();
        let pressed = ui.with_theme(tool_buttons(ui, theme, column), |ui| {
            // The key keeps the keyboard on the button when its name changes.
            ui.key("fold-workflows", |ui| {
                ui.button("").small().ghost().icon(icon).icon_only().aria_label(&name).tooltip(&name).clicked()
            })
        });
        if pressed && !blocked {
            *self = Self { folded: !self.folded, ..Self::default() };
            ui.request_repaint();
        }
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
        shown.0.view.sidebar.collapsed = false;
        shown.frames(3);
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
    fn the_search_opens_beside_its_button_moves_nothing_and_narrows_the_list() {
        for (language, scale) in [("ja", 100), ("en", 100), ("ja", 150), ("ja", 200)] {
            let _language = astarot_i18n::testing::use_language(language);
            let mut shown = open_sidebar((1280., 900.), scale);
            let keys = [words::COLLAPSE, words::FIND, ng::stage2::NEW_WORKFLOW, words::FOLD_LIST, words::SETTINGS];
            let places = |shown: &Shown| keys.map(|key| shown.place(key));
            let before = places(&shown);
            let default = words::DEFAULT_NAME.to_string();
            assert_eq!(listed(&shown), [default.as_str(), "Plan A", "Stream", "Ｐｌａｎ C"]);
            // Both last buttons end over the switches, and the plus stands left of them.
            assert_eq!((before[1].x, before[1].w), (before[3].x, before[3].w), "{language} {scale}%");
            assert!(before[2].x + before[2].w <= before[3].x, "{language} {scale}%");

            shown.click(words::FIND);
            assert_eq!(places(&shown), before, "{language} {scale}%: the field moves nothing");
            assert_eq!(focused(&shown), Some(words::FIND.to_string()));
            let field = shown.1.accessibility().nodes.iter().find(|(_, n)| n.role() == Role::TextInput).and_then(|(_, n)| n.bounds()).expect("the field");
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

    #[test]
    fn a_row_moved_in_a_narrowed_list_passes_the_rows_that_are_left_out() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = open_sidebar((1280., 720.), 100);
        shown.click(words::FIND);
        write(&mut shown, "plan");
        // From the search button on, Tab leads over the two buttons of the heading to the rows.
        for _ in 0..4 {
            press(&mut shown, Key::Tab);
        }
        assert!(focused(&shown).is_some_and(|name| name.contains("Plan A")), "{:?}", focused(&shown));
        for key in [Key::Space, Key::Down, Key::Enter] {
            press(&mut shown, key);
        }
        let moved: Vec<_> = shown.0.done.iter().filter_map(|action| if let NodeGraphAction::Reorder(ids) = action { Some(ids.clone()) } else { None }).collect();
        assert_eq!(moved, [vec![2, 3, 1]]);
    }
}
