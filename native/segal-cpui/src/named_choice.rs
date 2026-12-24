//! A choice among many that is also found by names it does not show, such as a language by its
//! English name while the list is in Japanese.
//!
//! CPUI's combobox filters its options by the words it shows and tells nobody what is typed, so
//! this one is made of CPUI's text field and list. It takes the same keys and presses, and looks
//! the same. One thing differs: CPUI gives an app no way to say that a field's list is open. The
//! field tells assistive technology the option that the keys are on instead.

use cpui::accesskit::Role;
use cpui::{Color, Key, Place, Rect, Response, Style, Ui, Widget};

/// The tallest the list grows, in logical px before the theme's text size.
const LIST_MAX: f32 = 240.0;
/// Space around the rows, and beside a row's words.
const PAD: f32 = 4.0;
const ROW_PADDING: f32 = 8.0;
/// Space between the field and its list, as CPUI's.
const LIST_GAP: f32 = 4.0;
/// The arrow at the field's end and the check of the chosen option, as CPUI's.
const ARROW: (f32, f32) = (10.0, 6.0);
const CHECK: (f32, f32) = (10.0, 8.0);

/// One option of a [`named_choice`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedOption<V> {
    pub value: V,
    /// What the list and the field show.
    pub label: String,
    /// Other names that find it. The list does not show them.
    pub also: Vec<String>,
}

#[derive(Debug, Default)]
struct State {
    /// The field's text: the chosen option's, until the user types.
    query: String,
    open: bool,
    /// The user typed since the list opened, and the text filters the options.
    typed: bool,
    /// The row the keys are on, among the options found.
    active: usize,
    /// The keys moved to that row, so it is the one to tell.
    moved: bool,
    /// The row still needs scrolling into view.
    reveal: bool,
    /// Whether the field had the keyboard, and where it and its list were, in the frame before.
    focused: bool,
    frame: Option<Rect>,
    list: Option<Rect>,
    /// A press that began on the field or the list goes on. The keyboard stays in the text.
    held: bool,
    /// Where the pointer was: the row follows it only when it moves.
    pointer: Option<(f32, f32)>,
}

/// The text as it is compared: lowercase, with the full-width letters of an input method as the
/// ones they stand for.
fn folded(text: &str) -> String {
    let half = |c: char| match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{3000}' => ' ',
        c => c,
    };
    text.chars().map(half).flat_map(char::to_lowercase).collect()
}

impl State {
    /// The options the typed text finds, by their place among `options`; all of them until
    /// something is typed.
    fn found<V>(&self, options: &[NamedOption<V>]) -> Vec<usize> {
        let query = folded(&self.query);
        if !self.typed || query.is_empty() {
            return (0..options.len()).collect();
        }
        let has = |name: &String| folded(name).contains(&query);
        options.iter().enumerate().filter(|(_, o)| has(&o.label) || o.also.iter().any(has)).map(|(i, _)| i).collect()
    }

    fn open_at(&mut self, chosen: Option<usize>) {
        *self = Self { open: true, active: chosen.unwrap_or(0), reveal: true, pointer: self.pointer, focused: self.focused, frame: self.frame, query: std::mem::take(&mut self.query), ..Self::default() };
    }

    fn close(&mut self) {
        (self.open, self.typed, self.moved, self.list, self.held) = (false, false, false, None, false);
    }
}

/// Lines drawn in the middle of a control. CPUI gives a press on them to the drawing, not to the
/// control around it, so the control asks for it here.
fn mark(ui: &mut Ui<'_>, (w, h): (f32, f32), color: Color, points: [(f32, f32); 3]) -> bool {
    let drawn = ui.canvas(w, h).paint(|p| {
        p.line(points[0], points[1], 1.5, color);
        p.line(points[1], points[2], 1.5, color);
    });
    drawn.clicked()
}

/// A row of the list, told to assistive technology as an option.
struct Row<'a> {
    label: &'a str,
    height: f32,
    active: bool,
    chosen: bool,
    pressed: &'a mut bool,
}

impl Widget for Row<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let t = ui.theme();
        let row = ui.row().w_fill().h(self.height).px(ROW_PADDING).gap(ROW_PADDING).items_center().rounded(t.radius_sm);
        row.when(self.active, |row| row.bg(t.muted)).children_with_response(|ui| {
            ui.text(self.label).w_fill().truncate();
            if self.chosen {
                *self.pressed |= mark(ui, CHECK, t.accent, [(1.0, 4.0), (4.0, 7.0), (9.0, 1.0)]);
            }
        }).1
    }
}

/// A field as wide as its container that shows the option of `value`, lists `options` under it
/// and filters them by what is typed: by the words shown and by their other names. `label` names
/// it for assistive technology, and `hint` describes it.
///
/// Up and Down open the list and move through it, Enter chooses, and Escape closes the list and
/// puts the chosen option back in the field, which keeps the keyboard.
pub fn named_choice<V: PartialEq + Clone>(
    ui: &mut Ui<'_>,
    label: &str,
    hint: Option<&str>,
    value: &mut V,
    options: &[NamedOption<V>],
    disabled: bool,
) -> Response {
    let mut state = ui.local_mut("named-choice", State::default, std::mem::take);
    let input = ui.input();
    let composing = !input.preedit.is_empty();
    let pointer = input.pointer;
    let within = |rect: Option<Rect>| rect.zip(pointer).is_some_and(|(r, (x, y))| r.contains(x, y));
    let down = input.down;
    // Nor does a press on the frame beside the text take it.
    let on_frame = input.pressed && within(state.frame) && !disabled;
    state.held |= on_frame || (state.open && input.pressed && within(state.list));
    // Text and keys of the same frame are taken in their order: the keys act on what the text finds.
    let typing = !input.text.is_empty();

    let mut keys = Vec::new();
    if state.focused && !composing && !disabled {
        let taken: &[Key] = if state.open { &[Key::Up, Key::Down, Key::Enter, Key::Escape] } else { &[Key::Up, Key::Down] };
        keys.extend(taken.iter().copied().filter(|key| ui.take_key(*key)));
    }
    let chosen_at = |value: &V| options.iter().position(|o| o.value == *value);
    let mut select_all = false;
    let press = |state: &mut State, value: &mut V, keys: &mut Vec<Key>, select_all: &mut bool| {
        for key in keys.drain(..) {
            let found = state.found(options);
            match key {
                Key::Up | Key::Down if !state.open => {
                    state.open_at(chosen_at(value));
                    *select_all = true;
                }
                Key::Down => (state.active, state.moved, state.reveal) = ((state.active + 1).min(found.len().saturating_sub(1)), true, true),
                Key::Up => (state.active, state.moved, state.reveal) = (state.active.saturating_sub(1), true, true),
                Key::Enter => {
                    if let Some(option) = found.get(state.active).and_then(|i| options.get(*i)) {
                        *value = option.value.clone();
                        state.close();
                        *select_all = true;
                    }
                }
                _ => {
                    state.close();
                    *select_all = true;
                }
            }
        }
    };
    if !typing {
        press(&mut state, value, &mut keys, &mut select_all);
    }
    if !state.typed {
        state.query = chosen_at(value).map_or_else(String::new, |at| options[at].label.clone());
    }
    let told = state.moved.then(|| state.found(options).get(state.active).map(|i| options[*i].label.clone())).flatten();

    // The frame of CPUI's combobox, around the text and the arrow.
    let t = ui.theme();
    let frame = Style::row().w_fill().h(t.control_height).px(t.spacing * 1.5).gap(8.0).items_center().bg(t.surface);
    let frame = frame.border(1.0, t.border).rounded(t.radius).dimmed(&t, disabled);
    let frame = ui.container(frame).disabled(disabled).hover(|s| s.border(1.0, t.border_strong));
    let ((field, arrow), frame) = frame.focus_within(|s| s.border(1.0, t.accent).focus_ring(&t, 1.0)).children_with_response(|ui| {
        let field = ui
            .text_input(&mut state.query)
            .unframed()
            .w_fill()
            .aria_role(Role::ComboBox)
            .aria_label(label)
            .when_some(hint, |field, hint| field.aria_description(hint))
            .when_some(told, |field, told| field.aria_value(told))
            .response();
        let arrow = mark(ui, ARROW, t.muted_foreground, [(1.0, 1.0), (ARROW.0 / 2.0, ARROW.1 - 1.0), (ARROW.0 - 1.0, 1.0)]);
        (field, arrow)
    });
    let beside = frame.clicked() || arrow;
    if field.changed() {
        (state.open, state.typed, state.active, state.moved, state.reveal) = (true, true, 0, false, true);
    }
    press(&mut state, value, &mut keys, &mut select_all);

    let mut focused = field.focused();
    if state.held {
        ui.focus(&field);
        focused = true;
        // The release belongs to the press too.
        state.held = down;
    }
    if disabled {
        state.close();
    } else if (field.clicked() || beside) && !state.open {
        state.open_at(chosen_at(value));
        select_all = true;
    } else if beside {
        // Beside the text, where the arrow is, a press also hides the list.
        state.close();
        select_all = true;
    } else if state.open && !focused {
        state.close();
    }
    state.focused = focused;
    state.frame = Some(frame.rect());

    if state.open {
        let found = state.found(options);
        if let Some(at) = list(ui, &frame, &mut state, options, &found, chosen_at(value)) {
            *value = options[at].value.clone();
            state.close();
            select_all = true;
        }
    }
    if !state.typed {
        // As CPUI's field shows it: the choice in this frame, selected to be typed over.
        let shown = chosen_at(value).map_or("", |at| options[at].label.as_str());
        if state.query != shown {
            state.query = shown.to_owned();
            ui.request_repaint();
        }
        if select_all {
            ui.select_text(&field, 0..shown.len());
        }
    }
    state.pointer = pointer;
    ui.local_mut("named-choice", State::default, |kept| *kept = state);
    field
}

/// The options found, under the field. Answers the place of the one pressed.
fn list<V>(
    ui: &mut Ui<'_>,
    field: &Response,
    state: &mut State,
    options: &[NamedOption<V>],
    found: &[usize],
    chosen: Option<usize>,
) -> Option<usize> {
    let t = ui.theme();
    let anchor = field.rect();
    // Without a place yet, the field has nothing to put a list under.
    if anchor.w <= 0.0 {
        ui.request_repaint();
        return None;
    }
    let row_height = t.row_height.max(t.font_size * 1.5);
    let rows = row_height * found.len().max(1) as f32;
    let height = rows.min(LIST_MAX.max(row_height * 4.0));
    let moved = state.pointer != ui.input().pointer;
    let mut pressed = None;
    let panel = Style::column()
        .w(anchor.w)
        .p(PAD)
        .gap(0.0)
        .bg(t.surface)
        .border(1.0, t.border)
        .rounded(t.radius)
        .shadow(16.0, LIST_GAP, t.shadow);
    let (_, area) = ui.overlay_for(field, Place::Below(anchor)).style(panel).children_with_response(|ui| {
        if found.is_empty() {
            let none = ui.locale().no_results;
            ui.row().w_fill().h(row_height).px(ROW_PADDING).items_center().children(|ui| {
                ui.text(none).muted();
            });
            return;
        }
        let rows = ui.list(found.len()).row_height(row_height).h(height).show(|ui, n| {
            let at = found[n];
            let mut on_check = false;
            let row = Row { label: &options[at].label, height: row_height, active: n == state.active, chosen: chosen == Some(at), pressed: &mut on_check };
            let row = ui.key(at, |ui| ui.add(row).aria_role(Role::ListBoxOption).aria_label(&options[at].label).response());
            if row.clicked() || on_check {
                pressed = Some(at);
            }
            if row.hovered() && moved {
                (state.active, state.moved) = (n, false);
            }
        });
        if std::mem::take(&mut state.reveal) {
            ui.scroll_to_row(&rows, state.active);
        }
    });
    state.list = Some(area.rect()).filter(|rect| rect.w > 0.0);
    pressed
}

#[cfg(test)]
mod tests {
    use cpui::accesskit::Node;
    use cpui::{App, Context, Offscreen};

    use super::*;
    use crate::SegalTheme;

    const LANGUAGES: [(&str, &str, &str); 5] = [
        ("ko", "韓国語（韓国）", "Korean (South Korea)"),
        ("ja", "日本語（日本）", "Japanese (Japan)"),
        ("zh", "中国語（簡体字）", "Chinese Simplified (China)"),
        ("de", "ドイツ語（ドイツ）", "German (Germany)"),
        ("en", "英語（イギリス）", "English (United Kingdom)"),
    ];

    struct Desk {
        value: &'static str,
        more: usize,
        disabled: bool,
    }

    impl App for Desk {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let more = (0..self.more).map(|_| NamedOption { value: "", label: "ほかの言語".into(), also: Vec::new() });
            let options: Vec<_> = LANGUAGES
                .iter()
                .map(|(id, name, english)| NamedOption { value: *id, label: (*name).into(), also: vec![(*english).into()] })
                .chain(more)
                .collect();
            ui.column().w_fill().gap(8.0).p(8.0).children(|ui| {
                ui.key("choice", |ui| named_choice(ui, "言語", Some("説明"), &mut self.value, &options, self.disabled));
                ui.button("次");
            });
        }
    }

    struct Stage {
        ctx: Context,
        target: Offscreen,
        app: Desk,
    }

    impl Stage {
        fn new(more: usize) -> Self {
            let mut ctx = Context::new(SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme());
            ctx.set_window_focused(true);
            let target = Offscreen::new(320.0, 480.0, 1.0).expect("offscreen");
            let mut stage = Self { ctx, target, app: Desk { value: "ja", more, disabled: false } };
            stage.frames(3);
            stage
        }

        fn frames(&mut self, count: usize) {
            for _ in 0..count {
                let _ = self.ctx.frame(&mut self.target, &mut self.app);
            }
        }

        fn key(&mut self, key: Key) {
            self.ctx.input.push_key(key);
            self.frames(2);
        }

        fn typed(&mut self, text: &str) {
            self.ctx.input.text.push_str(text);
            self.frames(2);
        }

        fn nodes(&self, role: Role) -> Vec<Node> {
            self.ctx.accessibility().nodes.into_iter().map(|(_, n)| n).filter(|n| n.role() == role).collect()
        }

        fn shown(&self) -> String {
            self.nodes(Role::ComboBox)[0].value().unwrap_or_default().to_owned()
        }

        fn listed(&self) -> Vec<String> {
            self.nodes(Role::ListBoxOption).iter().map(|n| n.label().unwrap_or_default().to_owned()).collect()
        }

        fn focused(&self) -> Option<Role> {
            let tree = self.ctx.accessibility();
            tree.nodes.into_iter().find(|(id, _)| *id == tree.focus).map(|(_, n)| n.role())
        }

        fn click(&mut self, role: Role, label: &str) {
            let node = self.nodes(role).into_iter().find(|n| n.label() == Some(label)).unwrap_or_else(|| panic!("no {label}"));
            let b = node.bounds().expect("bounds");
            self.click_at((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        }

        fn click_at(&mut self, x: f32, y: f32) {
            self.ctx.input.pointer = Some((x, y));
            self.frames(1);
            (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
            self.frames(1);
            (self.ctx.input.released, self.ctx.input.down) = (true, false);
            self.frames(2);
        }
    }

    #[test]
    fn an_option_is_found_by_the_name_shown_and_by_the_ones_that_are_not() {
        for (text, found) in [
            ("Korean", vec!["韓国語（韓国）"]),
            ("ｋｏｒｅａ", vec!["韓国語（韓国）"]),
            ("韓国", vec!["韓国語（韓国）"]),
            ("chi", vec!["中国語（簡体字）"]),
            ("zzz", vec![]),
        ] {
            let mut stage = Stage::new(0);
            stage.key(Key::Tab);
            stage.typed(text);
            assert_eq!(stage.listed(), found, "{text}");
        }
    }

    #[test]
    fn the_english_name_chooses_and_the_field_shows_the_name_of_the_screen() {
        let mut stage = Stage::new(0);
        stage.key(Key::Tab);
        stage.typed("korean");
        stage.key(Key::Enter);
        assert_eq!((stage.app.value, stage.shown().as_str()), ("ko", "韓国語（韓国）"));
        assert!(stage.listed().is_empty(), "the list closes");
        assert_eq!(stage.focused(), Some(Role::ComboBox));
        // The name is typed over, not added to.
        stage.typed("German");
        assert_eq!(stage.listed(), ["ドイツ語（ドイツ）"]);
    }

    #[test]
    fn text_and_enter_of_the_same_frame_choose_what_the_text_finds() {
        let mut stage = Stage::new(0);
        stage.key(Key::Tab);
        stage.typed("e");
        stage.ctx.input.text.push_str("nglish");
        stage.ctx.input.push_key(Key::Enter);
        stage.frames(2);
        assert_eq!((stage.app.value, stage.shown().as_str()), ("en", "英語（イギリス）"));
    }

    #[test]
    fn the_keys_open_the_list_at_the_choice_move_and_leave_it_alone_on_escape() {
        let mut stage = Stage::new(0);
        stage.key(Key::Tab);
        stage.key(Key::Down);
        assert_eq!(stage.listed().len(), LANGUAGES.len(), "all of them until something is typed");
        stage.key(Key::Down);
        assert_eq!(stage.shown(), "中国語（簡体字）", "the option the keys are on is told");
        stage.key(Key::Escape);
        assert_eq!((stage.app.value, stage.shown().as_str()), ("ja", "日本語（日本）"));
        assert!(stage.listed().is_empty());
        assert_eq!(stage.focused(), Some(Role::ComboBox), "the field keeps the keyboard");
        stage.typed("zzz");
        stage.key(Key::Enter);
        assert_eq!(stage.app.value, "ja", "nothing is found, so nothing is chosen");
        stage.key(Key::Tab);
        assert!(stage.listed().is_empty(), "Tab goes on and closes the list");
        assert_eq!((stage.focused(), stage.shown().as_str()), (Some(Role::Button), "日本語（日本）"));
    }

    #[test]
    fn a_press_opens_the_list_chooses_from_it_and_closes_it_beside_it() {
        let mut stage = Stage::new(0);
        stage.click(Role::ComboBox, "言語");
        assert_eq!(stage.listed().len(), LANGUAGES.len());
        stage.click(Role::ListBoxOption, "ドイツ語（ドイツ）");
        assert_eq!((stage.app.value, stage.shown().as_str()), ("de", "ドイツ語（ドイツ）"));
        assert!(stage.listed().is_empty());
        assert_eq!(stage.focused(), Some(Role::ComboBox), "and the keyboard stays in the field");

        stage.click(Role::ComboBox, "言語");
        let row = stage.nodes(Role::ListBoxOption)[3].bounds().expect("bounds");
        stage.click_at(row.x1 as f32 - 13.0, (row.y0 + row.y1) as f32 / 2.0);
        assert!(stage.listed().is_empty(), "a press on the check is one on its row");

        stage.click(Role::ComboBox, "言語");
        assert!(!stage.listed().is_empty());
        stage.click_at(310.0, 470.0);
        assert!(stage.listed().is_empty(), "a press beside it closes it");
        assert_eq!(stage.app.value, "de");

        let field = stage.nodes(Role::ComboBox)[0].bounds().expect("bounds");
        let arrow = (field.x1 as f32 + 14.0, (field.y0 + field.y1) as f32 / 2.0);
        stage.click_at(arrow.0, arrow.1);
        assert!(!stage.listed().is_empty(), "the arrow shows the list");
        stage.click_at(arrow.0, arrow.1);
        assert!(stage.listed().is_empty(), "and hides it");
    }

    /// Beside the other fields of a page, it has to be the same field.
    #[test]
    fn it_is_drawn_as_cpuis_combobox() {
        struct One {
            own: bool,
            value: &'static str,
        }
        impl App for One {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().w_fill().p(8.0).children(|ui| {
                    if self.own {
                        let options = LANGUAGES.map(|(id, name, _)| NamedOption { value: id, label: name.into(), also: Vec::new() });
                        named_choice(ui, "言語", None, &mut self.value, &options, false);
                    } else {
                        let options = LANGUAGES.map(|(id, name, _)| (id, name));
                        ui.combobox(&mut self.value, &options).w_fill();
                    }
                });
            }
        }
        let shots = [true, false].map(|own| {
            let mut ctx = Context::new(SegalTheme::lilac().with_reduced_motion(true).to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(320.0, 320.0, 1.0).expect("offscreen");
            let mut app = One { own, value: "ja" };
            let mut shots = Vec::new();
            for key in [None, Some(Key::Tab), Some(Key::Down)] {
                if let Some(key) = key {
                    ctx.input.push_key(key);
                }
                for _ in 0..4 {
                    let _ = ctx.frame(&mut target, &mut app);
                }
                shots.push(target.snapshot().pixels.clone());
            }
            shots
        });
        for (step, (own, cpui)) in ["at rest", "with the keyboard", "with its list"].iter().zip(shots[0].iter().zip(&shots[1])) {
            let differ = own.iter().zip(cpui).enumerate().filter(|(_, (a, b))| a != b).map(|(at, _)| (at % 320, at / 320)).collect::<Vec<_>>();
            assert!(differ.is_empty(), "{step}: {} px differ, from {:?} to {:?}", differ.len(), differ.first(), differ.last());
        }
    }

    #[test]
    fn a_long_list_scrolls_to_the_option_the_keys_are_on() {
        let mut stage = Stage::new(60);
        stage.key(Key::Tab);
        stage.key(Key::Down);
        assert!(stage.listed().len() < 40, "only what is near view is built: {}", stage.listed().len());
        for _ in 0..30 {
            stage.key(Key::Down);
        }
        let first = stage.nodes(Role::ListBoxOption)[0].label().unwrap_or_default().to_owned();
        assert_eq!(first, "ほかの言語", "the start of the list is out of view");
    }

    #[test]
    fn a_field_that_takes_no_change_opens_no_list() {
        let mut stage = Stage::new(0);
        stage.app.disabled = true;
        stage.frames(2);
        stage.click(Role::ComboBox, "言語");
        assert!(stage.listed().is_empty());
        assert!(stage.nodes(Role::ComboBox)[0].is_disabled());
    }
}
