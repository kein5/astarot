//! The heading over the list of workflows: a row that folds the list and opens it again, the "+"
//! that shows on it when it is wanted, and the menu of the list. In the rail the icon of all
//! workflows stands in its place, with the same "+" and the same menu.
use super::list_tools::tool_buttons;
use super::rail::Column;
use super::sidebar::{HEADING_OVER_NAMES, LIST_GUTTER, TOOLS_GAP, TOOLS_INSET};
use super::*;
use cpui::Response;
use ng::sidebar as words;
use segal_cpui::{PointMenu, PointMenuItem, PointMenuResult};
use std::cmp::Ordering;

#[derive(Debug, Default)]
pub(super) struct ListHeading {
    /// Whether the pointer or the keyboard was on it when it was last drawn.
    wanted: bool,
    /// Whether the last input was a key: a press leaves the keyboard on what it was on, without its
    /// ring.
    typed: bool,
    menu: Option<PointMenu>,
    /// The order before the last sort and the one it made.
    sorted: Option<(Vec<u64>, Vec<u64>)>,
}

/// What the menu of the list does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    ByName,
    ByNewest,
    Restore,
    New,
    Import,
}

impl Entry {
    fn label(self) -> String {
        match self {
            Self::ByName => words::SORT_BY_NAME,
            Self::ByNewest => words::SORT_BY_NEWEST,
            Self::Restore => words::RESTORE_ORDER,
            Self::New => ng::stage2::NEW_WORKFLOW,
            Self::Import => ng::share::IMPORT_ITEM,
        }.to_string()
    }
}

impl ListHeading {
    /// How strongly the "+" shows, before the row it is on is drawn.
    pub fn follow(&mut self, ui: &mut Ui<'_>) -> f32 {
        let input = ui.input();
        if input.pressed || input.secondary {
            self.typed = false;
        } else if !input.keys.is_empty() || !input.shortcuts.is_empty() {
            self.typed = true;
        }
        ui.animate("new-workflow", f32::from(self.wanted))
    }

    /// Notes whether the pointer is on the `row` or one of its `buttons`, or the keyboard on one of
    /// those.
    pub fn note(&mut self, ui: &mut Ui<'_>, row: &Response, buttons: [&Response; 2]) {
        let wanted = row.hovered() || buttons.iter().any(|button| button.hovered() || self.typed && button.focused());
        if wanted != self.wanted {
            self.wanted = wanted;
            ui.request_repaint();
        }
    }

    /// What the menu has for the `saved` workflows.
    fn entries(&self, saved: &[Project]) -> Vec<Entry> {
        let mut entries = Vec::new();
        if saved.len() > 1 {
            entries.extend([Entry::ByName, Entry::ByNewest]);
        }
        if self.sorted.as_ref().is_some_and(|(_, after)| ids(saved) == *after) {
            entries.push(Entry::Restore);
        }
        entries.extend([Entry::New, Entry::Import]);
        entries
    }
}

fn ids(saved: &[Project]) -> Vec<u64> {
    saved.iter().map(|project| project.id).collect()
}

/// The order of the `saved` workflows by `entry`. A new workflow gets a higher number than those
/// before it.
fn sorted(saved: &[Project], entry: Entry) -> Vec<u64> {
    let mut rows: Vec<_> = saved.iter().map(|project| (project.id, search::normalize_search(&project.name))).collect();
    match entry {
        Entry::ByName => rows.sort_by(|a, b| by_name(&a.1, &b.1)),
        _ => rows.sort_by_key(|row| std::cmp::Reverse(row.0)),
    }
    rows.into_iter().map(|row| row.0).collect()
}

/// Compares two names, with the numbers in them by their value: "Stream 2" is before "Stream 10".
fn by_name(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    let number = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.len().cmp(&b.len());
        };
        let (m, n) = (number(a), number(b));
        let (order, m, n) = if m > 0 && n > 0 {
            let (x, y) = (a[..m].trim_start_matches('0'), b[..n].trim_start_matches('0'));
            (x.len().cmp(&y.len()).then_with(|| x.cmp(y)), m, n)
        } else {
            (x.cmp(&y), x.len_utf8(), y.len_utf8())
        };
        if order.is_ne() {
            return order;
        }
        (a, b) = (&a[m..], &b[n..]);
    }
}

impl NodeGraphViewState {
    /// The heading in the open sidebar: the whole row takes the pointer, and the arrow at its end
    /// the keyboard, as that of the setup does. It goes `over` its row above and below.
    pub(super) fn list_heading(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, column: Column, over: f32, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        let t = cx.theme;
        let shown = self.sidebar.heading.follow(ui);
        let side = column.tool_side(ui);
        let folded = self.sidebar.tools.folded();
        let name = if folded { words::UNFOLD_LIST } else { words::FOLD_LIST }.to_string();
        let hint = format!("{name}\n{}", ng::ROW_ACTIONS);
        let ((add, arrow), row) = ui.row().w_fill().pr(LIST_GUTTER).children(|ui| {
            let line = ui.row().w_fill().h(side + 2. * over).my(-over).pl(column.words(t)).pr(TOOLS_INSET - LIST_GUTTER).gap(TOOLS_GAP);
            let line = line.items_center().rounded(t.radii.control).when(!blocked, |line| line.hover(|style| style.bg(t.palette.surface)));
            line.children_with_response(|ui| {
                // As large as the names under it: its weight makes it a heading.
                let size = super::rail::NAME_SIZE * (t.ui_scaling_percent as f32 / 100.).max(1.);
                let heading_color = if blocked { t.palette.text.alpha(ui.theme().disabled_opacity) } else { t.palette.text };
                ui.row().w_fill().pr(HEADING_OVER_NAMES - TOOLS_GAP).children(|ui| {
                    ui.text(words::WORKFLOWS.to_string()).font_semibold().text_size(size).text_color(heading_color).truncate()
                        .aria_role(cpui::accesskit::Role::Heading);
                });
                let add = self.plus(ui, cx, column, shown, blocked);
                let arrow = ui.with_theme(tool_buttons(ui, t, column), |ui| {
                    // The key keeps the keyboard on the button when its name changes.
                    ui.key("fold-workflows", |ui| {
                        let icon = if folded { IconName::ChevronDown } else { IconName::ChevronUp };
                        ui.button("").icon(icon).icon_only().ghost().disabled(blocked).aria_label(&name).tooltip(&hint).response()
                    })
                });
                (add, arrow)
            })
        });
        if blocked {
            self.sidebar.heading.wanted = false;
        } else {
            self.sidebar.heading.note(ui, &row, [&add, &arrow]);
        }
        self.sidebar.note(&arrow);
        if self.sidebar.page_shows_workflows() {
            self.sidebar.enter_at(arrow);
        }
        if !blocked && !add.hovered() && !arrow.hovered() {
            ui.tooltip(&row, &hint);
        }
        // A press on the "+" that waits is none on the row.
        if (arrow.clicked() || row.clicked()) && !add.clicked() && !add.hovered() && !blocked {
            self.sidebar.tools.turn();
            ui.focus(&arrow);
            ui.request_repaint();
        }
        self.list_menu(ui, cx, [&row, &add, &arrow], &arrow, blocked, actions);
    }

    /// The menu of the list, which the second button opens on each of the `targets` and Shift+F10
    /// with the keyboard on one of them. The keyboard goes back to `home`.
    pub(super) fn list_menu(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, targets: [&Response; 3], home: &Response, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        if blocked || cx.projects.busy {
            self.sidebar.heading.menu = None;
            return;
        }
        let shortcut = targets.iter().any(|target| target.focused())
            && ui.input().preedit.is_empty()
            && ui.input().shift
            && ui.take_key(Key::F10);
        if shortcut || targets.iter().any(|target| target.secondary_clicked()) {
            let r = home.rect();
            let at = ui.input().pointer.filter(|_| !shortcut).unwrap_or((r.x, r.y + r.h));
            self.sidebar.heading.menu = Some(PointMenu::new(at));
            ui.request_repaint();
        }
        let Some(mut menu) = self.sidebar.heading.menu.take() else { return };
        let entries = self.sidebar.heading.entries(&cx.projects.saved);
        let labels: Vec<_> = entries.iter().map(|entry| entry.label()).collect();
        let items: Vec<_> = labels.iter().map(|label| PointMenuItem { label, destructive: false }).collect();
        match menu.show(ui, cx.theme, "list-actions", &items) {
            PointMenuResult::Open => self.sidebar.heading.menu = Some(menu),
            PointMenuResult::Dismiss => {}
            PointMenuResult::Return => ui.focus(home),
            PointMenuResult::Choose(at) => {
                ui.focus(home);
                self.choose(ui, cx, entries[at], actions);
                ui.request_repaint();
            }
        }
    }

    fn choose(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, entry: Entry, actions: &mut Vec<NodeGraphAction>) {
        // What it changes is seen at once, also in a list that was folded.
        self.sidebar.tools.show_all();
        let before = ids(&cx.projects.saved);
        let order = match entry {
            Entry::New => return self.open_templates(),
            Entry::Import => return self.ask_for_import(ui),
            Entry::Restore => self.sidebar.heading.sorted.take().map_or_else(|| before.clone(), |(before, _)| before),
            Entry::ByName | Entry::ByNewest => {
                let after = sorted(&cx.projects.saved, entry);
                // Sorted twice, the order to go back to is still the user's own.
                let own = self.sidebar.heading.sorted.take().filter(|(_, after)| *after == before).map_or_else(|| before.clone(), |(own, _)| own);
                self.sidebar.heading.sorted = (own != after).then(|| (own, after.clone()));
                after
            }
        };
        if order != before {
            actions.push(NodeGraphAction::Reorder(order));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rail::tests::Shown;
    use super::*;
    use cpui::accesskit::Role;

    #[test]
    fn names_are_sorted_by_the_value_of_their_numbers() {
        let mut names = ["stream 10", "字幕", "stream", "stream 2", "stream 02b", "a", "stream 2a"];
        names.sort_by(|a, b| by_name(a, b));
        assert_eq!(names, ["a", "stream", "stream 2", "stream 2a", "stream 02b", "stream 10", "字幕"]);
        assert_eq!(by_name("same 7", "same 7"), Ordering::Equal);
    }

    fn open_sidebar(collapsed: bool) -> Shown {
        let mut shown = Shown::new((1280., 720.), 100);
        for (id, name) in [(1, "Stream 10"), (2, "ｓｔｒｅａｍ 9")] {
            shown.0.projects.saved[id - 1].name = name.into();
        }
        let mut third = shown.0.projects.default.duplicate("Chat".into());
        (third.id, third.revision) = (3, 1);
        shown.0.projects.saved.push(third);
        if collapsed { shown.frames(3) } else { shown.open() }
        shown
    }

    fn rows(shown: &Shown) -> usize {
        shown.1.accessibility().nodes.iter().filter(|(_, n)| n.label().is_some_and(|label| label.contains(" / 4  "))).count()
    }

    fn focused(shown: &Shown) -> Option<String> {
        let tree = shown.1.accessibility();
        tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label().map(str::to_owned))
    }

    fn press(shown: &mut Shown, key: Key) {
        shown.1.input.push_key(key);
        shown.frames(3);
    }

    /// The entries of the open menu, from the top.
    fn menu(shown: &Shown) -> Vec<String> {
        let nodes = shown.1.accessibility().nodes;
        nodes.iter().filter(|(_, n)| n.role() == Role::MenuItem).filter_map(|(_, n)| n.label().map(str::to_owned)).collect()
    }

    fn second_press(shown: &mut Shown, (x, y): (f32, f32)) {
        shown.1.input.pointer = Some((x, y));
        shown.1.input.secondary = true;
        shown.frames(1);
        shown.1.input.secondary = false;
        shown.frames(2);
    }

    fn choose(shown: &mut Shown, entry: astarot_i18n::Key) {
        let label = entry.to_string();
        let nodes = shown.1.accessibility().nodes;
        let r = nodes.iter().find(|(_, n)| n.role() == Role::MenuItem && n.label() == Some(&label)).and_then(|(_, n)| n.bounds()).expect("the entry");
        shown.click_at((r.x0 + r.x1) as f32 / 2., (r.y0 + r.y1) as f32 / 2.);
        // The core keeps the order that was asked for.
        for action in std::mem::take(&mut shown.0.done) {
            if let NodeGraphAction::Reorder(ids) = action {
                shown.0.projects.saved.sort_by_key(|project| ids.iter().position(|&id| id == project.id));
            }
        }
        shown.frames(2);
    }

    #[test]
    fn a_press_anywhere_on_the_heading_folds_the_list_and_leads_nowhere() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut shown = open_sidebar(false);
        let (heading, arrow) = (shown.heading(), shown.place(words::FOLD_LIST));
        let y = arrow.y + arrow.h / 2.;
        for page in [None, Some(words::RESOURCES)] {
            if let Some(page) = page {
                shown.click(page);
            }
            // The words, what is between them and the buttons, and the arrow.
            for (x, open) in [(heading.x + 2., 0), (heading.x + heading.w + 4., 4), (arrow.x + arrow.w / 2., 0), (heading.x + 2., 4)] {
                shown.click_at(x, y);
                assert_eq!(rows(&shown), open, "at {x} on {page:?}");
                assert_eq!(shown.0.view.sidebar.shows_resources(), page.is_some(), "at {x}");
                assert_eq!(shown.place(if open == 0 { words::UNFOLD_LIST } else { words::FOLD_LIST }), arrow);
            }
        }
        // A row of the list leads to the graph.
        let nodes = shown.1.accessibility().nodes;
        let row = nodes.iter().find(|(_, n)| n.label().is_some_and(|label| label.starts_with("1 / 4  "))).and_then(|(_, n)| n.bounds()).unwrap();
        shown.click_at(row.x0 as f32 + 60., (row.y0 + row.y1) as f32 / 2.);
        assert!(!shown.0.view.sidebar.shows_resources());
    }

    #[test]
    fn the_plus_shows_with_the_pointer_or_the_keyboard_on_the_heading_and_moves_nothing() {
        let _language = astarot_i18n::testing::use_language("ja");
        for collapsed in [false, true] {
            let mut shown = open_sidebar(collapsed);
            let plus = shown.place(ng::stage2::NEW_WORKFLOW);
            let home = if collapsed { words::WORKFLOWS } else { words::FOLD_LIST };
            let at = shown.place(home);
            let drawn = |shown: &Shown| {
                let ground = shown.pixel(plus.x + 6., plus.y + 6.);
                (plus.x as u32 + 6..(plus.x + plus.w) as u32 - 6).any(|x| shown.pixel(x as f32, plus.y + plus.h / 2.) != ground)
            };
            assert!(!drawn(&shown), "{collapsed}: at rest");
            // On another part of it, and on itself.
            for (x, y) in [(at.x + 2., at.y + at.h / 2.), (plus.x + 2., plus.y + plus.h / 2.)] {
                shown.1.input.pointer = Some((x, y));
                shown.frames(3);
                assert!(drawn(&shown), "{collapsed}: at {x}, {y}");
                assert_eq!((shown.place(ng::stage2::NEW_WORKFLOW), shown.place(home)), (plus, at), "{collapsed}");
                shown.1.input.pointer = None;
                shown.frames(3);
                assert!(!drawn(&shown), "{collapsed}: after {x}, {y}");
            }
            // A press leaves the keyboard on it, which does not keep the "+".
            for _ in 0..2 {
                shown.click_at(at.x + at.w / 2., at.y + at.h / 2.);
            }
            assert!(!drawn(&shown), "{collapsed}: after a press");
            let own = [home, ng::stage2::NEW_WORKFLOW].map(|key| key.to_string());
            let mut passed = Vec::new();
            for _ in 0..40 {
                press(&mut shown, Key::Tab);
                let name = focused(&shown).unwrap_or_default();
                assert_eq!(drawn(&shown), own.contains(&name), "{collapsed}: with the keyboard on {name}");
                passed.push(name);
            }
            assert!(own.iter().all(|name| passed.contains(name)), "{collapsed}: {passed:?}");
        }
    }

    #[test]
    fn the_menu_of_the_list_sorts_it_puts_it_back_and_adds_workflows() {
        let _language = astarot_i18n::testing::use_language("ja");
        let [by_name, by_newest, restore] = [words::SORT_BY_NAME, words::SORT_BY_NEWEST, words::RESTORE_ORDER];
        let [new, import] = [ng::stage2::NEW_WORKFLOW, ng::share::IMPORT_ITEM];
        let said = |keys: &[astarot_i18n::Key]| keys.iter().map(ToString::to_string).collect::<Vec<_>>();
        for collapsed in [false, true] {
            let mut shown = open_sidebar(collapsed);
            let home = if collapsed { words::WORKFLOWS } else { words::FOLD_LIST };
            let at = shown.place(home);
            let spot = (at.x + 4., at.y + at.h / 2.);
            let order = |shown: &Shown| ids(&shown.0.projects.saved);
            assert_eq!(order(&shown), [1, 2, 3]);
            for (entry, sorted) in [(by_name, [3, 2, 1]), (by_newest, [3, 2, 1]), (restore, [1, 2, 3])] {
                second_press(&mut shown, spot);
                let offers = if entry == by_name { said(&[by_name, by_newest, new, import]) } else { said(&[by_name, by_newest, restore, new, import]) };
                assert_eq!(menu(&shown), offers, "{collapsed}: before {entry}");
                choose(&mut shown, entry);
                assert_eq!(order(&shown), sorted, "{collapsed}: {entry}");
                assert!(menu(&shown).is_empty());
            }
            // An order the user made after a sort is not the one to go back from.
            second_press(&mut shown, spot);
            choose(&mut shown, by_newest);
            shown.0.projects.saved.swap(0, 1);
            shown.frames(2);
            // By keyboard, and Escape puts it back where it was.
            for _ in 0..2 {
                shown.click_at(at.x + at.w / 2., at.y + at.h / 2.);
            }
            shown.1.input.shift = true;
            press(&mut shown, Key::F10);
            shown.1.input.shift = false;
            assert_eq!(menu(&shown), said(&[by_name, by_newest, new, import]), "{collapsed}");
            assert_eq!(focused(&shown), Some(by_name.to_string()));
            press(&mut shown, Key::Escape);
            assert!(menu(&shown).is_empty());
            assert_eq!(focused(&shown), Some(shown.button(home).unwrap().label().unwrap().to_owned()), "{collapsed}");
            second_press(&mut shown, spot);
            choose(&mut shown, new);
            assert!(shown.0.view.template_dialog.open, "{collapsed}");
            press(&mut shown, Key::Escape);
            second_press(&mut shown, spot);
            choose(&mut shown, import);
            assert!(shown.button(ng::share::IMPORT).is_some(), "{collapsed}");
        }
    }
}
