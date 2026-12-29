//! Fixed-height item lists and pinned status actions. Place the list and card
//! as siblings in a bounded column. Only the list consumes spare height.
//! See `cargo run --example items` for the confirmation and persistence boundary.
use crate::point_menu::{PointMenu, PointMenuItem, PointMenuResult};
use crate::state_mark::{ItemMark, mark_turn, paint_item_mark};
use crate::{SegalPalette, SegalTheme, SwitchOptions, scaled_switch};
use cpui::{Color, Font, IconName, Key, Painter, Rect, Sizing, Ui, accesskit::Role};
use std::collections::HashSet;
use std::hash::Hash;

// The text floor and fixed switch track also apply below 100%.
fn scale(theme: &SegalTheme) -> f32 {
    (theme.ui_scaling_percent as f32 / 100.).max(1.)
}

// Keep the two lines together. The text grows at large scales, while
// the outer insets stay bounded so four workflows still fit at 200%.
const ROW_INSET_Y: f32 = 8.;
const ROW_INSET_X: f32 = 12.;
const TITLE_HEIGHT: f32 = 20.;
const DETAIL_HEIGHT: f32 = 16.;
// The mark's box is the same for every state, so a change of state moves nothing.
const MARK_SIZE: f32 = 15.;
const MARK_GAP: f32 = 9.;
const UNSAVED_SIZE: f32 = 6.;
const UNSAVED_GAP: f32 = 6.;
/// The space between the name of a row and its switch.
const ROW_CONTROL_GAP: f32 = 4.;
/// The space after the switch. CPUI 0.4.2 adds an 8 px gap after an unlabeled one.
const ROW_END: f32 = ROW_INSET_X - 8.;
/// The space between the boxes of two rows. A press there still reaches the name.
const ROW_GAP: f32 = 4.;
/// How much of the selection's color the ground of the selected row has. In full it is too light for
/// the groove of a switch that is off.
const SELECTED_GROUND: f32 = 0.65;

/// The ground of the selected row, over the color the list stands on.
pub(crate) fn selected_ground(palette: &SegalPalette) -> Color {
    palette.selected.alpha(SELECTED_GROUND)
}

fn row_height(scale: f32) -> f32 {
    (TITLE_HEIGHT + DETAIL_HEIGHT) * scale + 2. * ROW_INSET_Y
}

/// Use distinct, stable IDs. The switch always reflects the committed value.
#[derive(Clone, Copy)]
pub struct ItemRow<'a, Id, Action> {
    pub id: Id,
    pub name: &'a str,
    pub detail: &'a str,
    pub on: bool,
    /// Set while another control has a request in flight for this item.
    pub busy: bool,
    /// Some disables only the switch. Keep the original detail even during
    /// a pending request. Supply a localized explanation for assistive
    /// technology and the row hint, and use a short reason in `detail`.
    pub toggle_disabled_reason: Option<&'a str>,
    /// Only these commands appear after Reorder. Use an empty slice for none.
    pub commands: &'a [ItemCommand<'a, Action>],
}

/// How one row shows its state. The mark keeps its place whether or not a second line is
/// drawn, and its words stay in the row's accessible name and tooltip. A row with a mark draws a
/// second line only for the note, or for the line that takes its place. It keeps its other words
/// in the tooltip and the accessible name: the detail, the reason of a switch that cannot be used
/// and the notice of a pending request. Without a mark the row keeps no room for one, and
/// writes a pending request on its second line.
#[derive(Debug, Clone, Copy, Default)]
pub struct ItemFace<'a> {
    /// Replaces the switch while the caller waits for a second press.
    pub confirmation: Option<&'a dyn ItemConfirmation>,
    pub mark: Option<ItemMark>,
    pub note: Option<&'a str>,
    /// Drawn in place of the note. What it shows belongs in the detail too, in words.
    pub line: Option<&'a dyn ItemLine>,
    /// The item has changes that no file holds: a dot follows its name.
    pub unsaved: bool,
}

/// An inline confirmation for a row toggle. A click repeats the toggle request.
pub trait ItemConfirmation: std::fmt::Debug {
    fn show(&self, ui: &mut Ui<'_>, theme: &SegalTheme) -> cpui::Response;
}

/// What a row draws under its name in place of words, such as a line of small icons.
pub trait ItemLine: std::fmt::Debug {
    /// Paint in `at`, which is as high as a line of words of `size`.
    fn paint(&self, p: &mut Painter<'_>, theme: &SegalTheme, at: Rect, size: f32);
}

/// Labels for the list trigger, accessible states and reorder instructions.
#[derive(Clone, Copy)]
pub struct ItemLabels<'a> {
    pub open: &'a str,
    pub selected: &'a str,
    pub pending: &'a str,
    pub menu: &'a str,
    pub reorder: &'a str,
    pub moving: &'a str,
}

/// A caller-defined command. Destructive styling does not imply confirmation.
#[derive(Clone, Copy)]
pub struct ItemCommand<'a, Action> {
    pub action: Action,
    pub label: &'a str,
    pub destructive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEvent<Id, Action> {
    Open,
    Select(Id),
    Toggle {
        id: Id,
        on: bool,
    },
    /// Final zero-based index after removing the source.
    Move {
        id: Id,
        to: usize,
    },
    Command {
        id: Id,
        action: Action,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Name,
    Switch,
    Menu,
}

/// Keep one state per list. The caller owns order, selection and confirmation.
pub struct ItemList<Id> {
    context: bool,
    popup: Option<RowMenu<Id>>,
    viewport: Option<(f32, f32, f32)>,
    page: usize,
    drag: Option<cpui::Id>,
    pending: Vec<Id>,
    selected: Option<Id>,
    focus: Option<(Id, Part)>,
    request: Option<(Id, Part)>,
    /// Whether the last input was a key and not a press.
    typed: bool,
    /// What a key moved the focus to. CPUI rings only what Tab reaches: the list takes the other
    /// keys itself, a pass before the focus moves.
    keyed: Option<(Id, Part)>,
    compact: bool,
    moving: Option<(Id, usize)>,
    locked: bool,
    mark_center: Option<f32>,
    /// The rows the last frame had. Rows slide only while the list has the same rows.
    ids: HashSet<Id>,
}

impl<Id> Default for ItemList<Id> {
    fn default() -> Self {
        Self {
            context: false,
            popup: None,
            viewport: None,
            page: 1,
            drag: None,
            pending: vec![],
            selected: None,
            focus: None,
            request: None,
            typed: false,
            keyed: None,
            compact: false,
            moving: None,
            locked: false,
            mark_center: None,
            ids: HashSet::new(),
        }
    }
}

/// The menu of the row `id`: reordering it, then its commands.
struct RowMenu<Id> {
    id: Id,
    menu: PointMenu,
}

impl<Id: Hash + Copy> RowMenu<Id> {
    fn show<A>(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, labels: ItemLabels<'_>, commands: &[ItemCommand<'_, A>]) -> PointMenuResult {
        let reorder = PointMenuItem { label: labels.reorder, destructive: false };
        let commands = commands.iter().map(|command| PointMenuItem { label: command.label, destructive: command.destructive });
        let items: Vec<_> = std::iter::once(reorder).chain(commands).collect();
        self.menu.show(ui, theme, ("row-actions", self.id), &items)
    }
}

struct Drag<Id>(Id, cpui::Id);

impl<Id: Copy + Eq + Hash + 'static> ItemList<Id> {
    /// Replace the visible menu button with secondary click, long press and Shift+F10.
    /// Include the shortcut in the localized menu hint.
    pub fn context_actions(&mut self) {
        self.context = true;
    }

    /// Draw every switch disabled while the caller ignores the list's events, as behind a
    /// dialog. The rows keep their lines, their state and their place.
    pub fn lock_switches(&mut self, locked: bool) {
        self.locked = locked;
    }

    /// Call after acceptance, rejection or failure, including dialog cancellation.
    /// Supply the committed value on the next frame.
    pub fn finish_toggle(&mut self, id: Id) {
        self.pending.retain(|&item| item != id);
    }

    /// Notes whether the last input was a key or a press.
    fn follow_input(&mut self, ui: &Ui<'_>) {
        let input = ui.input();
        if input.pressed || input.secondary {
            (self.typed, self.keyed) = (false, None);
        } else if !input.keys.is_empty() || !input.shortcuts.is_empty() {
            self.typed = true;
        }
    }

    /// Reveal and focus a row after an external dialog or navigation. The row has a ring if the
    /// last input was a key.
    pub fn focus_row(&mut self, id: Id) {
        self.request = Some((id, Part::Name));
    }

    /// Restore focus after a confirmation dialog. Finish the request first.
    /// A busy or disabled switch falls back to its row.
    pub fn focus_switch(&mut self, id: Id) {
        self.request = Some((id, Part::Switch));
    }

    /// Show details in the tooltip and accessible name. Keep disabled reasons and pending state visible.
    /// Enter selects. Space starts a move, arrows preview it, Enter commits
    /// and Escape cancels. The menu offers the same move without a shortcut.
    /// Call under a stable UI key when rendering multiple lists.
    pub fn show<Action: Copy>(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        rows: &[ItemRow<'_, Id, Action>],
        selected: Option<Id>,
        compact: bool,
        labels: ItemLabels<'_>,
    ) -> Option<ItemEvent<Id, Action>> {
        self.show_with_details(ui, theme, rows, selected, compact, labels, |_| false)
    }

    /// Call in a frame that shows `button` in the list's place, such as the icon of a rail. The
    /// button takes the keyboard from the row that had it, and `first` gets it when the button
    /// opens the list again. Returns whether it asks for the list.
    pub fn folded(&mut self, ui: &mut Ui<'_>, button: &cpui::Response, first: Option<Id>) -> bool {
        self.follow_input(ui);
        let changed = !std::mem::replace(&mut self.compact, true);
        self.popup = None;
        self.moving = None;
        if changed && self.focus.is_some() {
            ui.focus(button);
        }
        if !changed && !button.focused() && !button.clicked() {
            self.focus = None;
        }
        if button.clicked() && self.focus.is_none() {
            self.request = first.map(|id| (id, Part::Name));
        }
        button.clicked()
    }

    /// Choose which source rows need a visible second line. A row whose switch cannot be used
    /// always has one, and says why in the short words of its detail. All details remain
    /// available to assistive technology and in the tooltip.
    #[allow(clippy::too_many_arguments)]
    pub fn show_with_details<'a, Action: Copy>(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        rows: &[ItemRow<'a, Id, Action>],
        selected: Option<Id>,
        compact: bool,
        labels: ItemLabels<'_>,
        show_detail: impl Fn(usize) -> bool,
    ) -> Option<ItemEvent<Id, Action>> {
        let face = |index: usize| {
            let row = &rows[index];
            let explain = show_detail(index) || row.toggle_disabled_reason.is_some();
            ItemFace { note: explain.then_some(row.detail), ..ItemFace::default() }
        };
        self.show_with_faces(ui, theme, rows, selected, compact, labels, face)
    }

    /// Put the middle of the leading marks `x` from the left edge of the rows, in line with what
    /// stands over and under the list. With none a mark starts where the name of a row without
    /// one does. Aligned lists use the switch's own padding at the right edge.
    pub fn align_marks(&mut self, x: Option<f32>) {
        self.mark_center = x;
    }

    /// Whether one of the controls of its rows, or the menu of a row, had the keyboard when it was
    /// last drawn.
    pub fn has_keyboard(&self) -> bool {
        self.focus.is_some() || self.popup.is_some()
    }

    /// Give each source row a face: a leading mark for its state, a note for its second line and
    /// a dot after the name for unsaved changes. Beside a mark, the note is all the second line
    /// shows. The whole detail stays in the accessible name and the tooltip, with the reason of a
    /// switch that cannot be used and the notice of a pending request.
    #[allow(clippy::too_many_arguments)]
    pub fn show_with_faces<'a, Action: Copy>(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        rows: &[ItemRow<'a, Id, Action>],
        selected: Option<Id>,
        compact: bool,
        labels: ItemLabels<'_>,
        face: impl Fn(usize) -> ItemFace<'a>,
    ) -> Option<ItemEvent<Id, Action>> {
        if compact {
            let open = ui
                .button("")
                .ghost()
                .icon(IconName::List)
                .icon_only()
                .disabled(self.locked)
                .aria_label(labels.open)
                .tooltip(labels.open)
                .response();
            let first = selected.or_else(|| rows.first().map(|r| r.id));
            return self.folded(ui, &open, first).then_some(ItemEvent::Open);
        }
        if self.locked {
            self.popup = None;
            self.moving = None;
        }
        self.follow_input(ui);
        let index = |id| rows.iter().position(|r| r.id == id);
        let changed = std::mem::take(&mut self.compact);
        if changed {
            self.request = self.request.or(self.focus);
        }
        if self.request.is_some_and(|(id, _)| index(id).is_none()) {
            self.request = selected
                .filter(|&id| index(id).is_some())
                .or_else(|| rows.first().map(|r| r.id))
                .map(|id| (id, Part::Name));
        }
        let mut reveal = (self.selected != selected || changed).then_some(selected).flatten().and_then(index);
        self.selected = selected;
        // The row the keyboard or a drop is placing: the one with the focus, or about to get it.
        let placed = self.request.or(self.focus).map(|(id, _)| id);
        // A row added or removed moves the others without a change of order: those do not slide.
        // Nor do they when a row leaves as another comes, which keeps the count, so the rows are
        // compared and not counted.
        let reordered = self.ids.len() == rows.len() && rows.iter().all(|row| self.ids.contains(&row.id));
        if !reordered {
            self.ids = rows.iter().map(|row| row.id).collect();
        }
        self.focus = None;
        let mut event = None;
        let scale = scale(theme);
        let height = row_height(scale);
        let last = rows.len().saturating_sub(1);
        let moving = self.moving.and_then(|(id, to)| Some((index(id)?, to.min(last))));
        if moving.is_none() {
            self.moving = None;
        }
        let source = |i| match moving {
            Some((from, to)) if i == to => from,
            Some((from, to)) if from <= i && i < to => i + 1,
            Some((from, to)) if to < i && i <= from => i - 1,
            _ => i,
        };
        // A row that changed places slides there from the old one: one row in `fast`, and larger
        // jumps (such as sorting the whole list) capped to `normal` instead of scaling linearly
        // with distance. The placed row does not slide: it and its focus ring are where it was put
        // at once, and the rows it passed show the move. Every row is asked for its place, in view
        // or not, so that a row the move brings into view comes from its old place too.
        let reorder_motion = !theme.motion.reduced && ui.theme().motion_enabled(cpui::MotionEffect::Reorder);
        let dragged = ui.drag_payload::<Drag<Id>>().and_then(|drag| (self.drag == Some(drag.1)).then_some(drag.0));
        let slides: Vec<(f32, f32)> = (0..rows.len())
            .map(|i| {
                let id = rows[source(i)].id;
                let picked = moving.is_some_and(|(_, to)| to == i);
                let snap = picked || dragged == Some(id) || placed == Some(id) || !reordered || !reorder_motion;
                let span = ui.local_mut(("row-slot-span", id), || (i, 1.0_f32), |(prev, span)| {
                    if snap {
                        (*prev, *span) = (i, 1.0);
                    } else if *prev != i {
                        *span = (i as f32 - *prev as f32).abs().max(1.0);
                        *prev = i;
                    }
                    *span
                });
                if snap {
                    ui.animate_with(("row-slot", id), i as f32, cpui::Motion::new(0.0));
                    (0., height)
                } else {
                    let motion = if span > 1.0 {
                        cpui::Motion::new(theme.motion.effective_normal() / span)
                    } else {
                        theme.motion.fast_motion()
                    };
                    let offset = (ui.animate_with(("row-slot", id), i as f32, motion) - i as f32) * height;
                    (offset, height * span)
                }
            })
            .collect();
        // Remap only the visible indices. Escape discards the mapping without
        // touching the caller's order, and keyed controls travel with their IDs.
        let list = ui
            .list(rows.len())
            .row_height(height)
            .fill()
            .scrollbar(cpui::Scrollbar::Auto)
            .scrollbar_gutter()
            .row_key(|i| rows[source(i)].id)
            .show(|ui, i| {
                let source_index = source(i);
                let row = rows[source_index];
                let id = row.id;
                let active = selected == Some(id);
                let picked = moving.is_some_and(|(_, to)| to == i);
                let dragging =
                    ui.drag_payload::<Drag<Id>>().is_some_and(|drag| drag.0 == id && self.drag == Some(drag.1));
                let busy = row.busy || self.pending.contains(&id);
                let disabled = busy || row.toggle_disabled_reason.is_some() || self.locked;
                let face = face(source_index);
                let mark = face.mark;
                // A mark keeps the row to one line, so only a row without one writes the notice.
                let visible = face.note.or((busy && mark.is_none()).then_some(labels.pending));
                let view = RowView {
                    context: self.context,
                    row,
                    active,
                    disabled,
                    end_padding: if self.mark_center.is_some() { 0. } else { ROW_END },
                    locked: self.locked,
                    busy,
                    keyed: self.keyed.filter(|&(row, _)| row == id).map(|(_, part)| part),
                    face: RowFace {
                        confirmation: face.confirmation.filter(|_| !disabled),
                        picked: picked || dragging,
                        visible,
                        line: face.line,
                        mark: mark.map(|mark| (mark, mark_left(scale, self.mark_center))),
                        unsaved: face.unsaved,
                        slide: slides[i].0,
                        slide_range: slides[i].1,
                    },
                };
                let (name, switch, menu) = view.controls(ui, theme, labels, i, rows.len());
                let toggled = if face.confirmation.is_some() { switch.clicked() } else { switch.changed() };
                if toggled && !disabled {
                    self.pending.push(id);
                    event = Some(ItemEvent::Toggle { id, on: !row.on });
                }
                for (part, resp) in [(Part::Name, &name), (Part::Switch, &switch)]
                    .into_iter()
                    .chain(menu.as_ref().map(|m| (Part::Menu, m)))
                {
                    if self.request == Some((id, part)) {
                        let name_instead = part == Part::Switch && disabled;
                        ui.focus(if name_instead { &name } else { resp });
                        self.request = None;
                        self.keyed = self.typed.then_some((id, if name_instead { Part::Name } else { part }));
                        reveal = Some(i);
                    }
                    if resp.focused() {
                        self.focus = Some((id, part));
                    }
                }
                if !self.locked && self.context && moving.is_none() && !busy {
                    let shortcut = (name.focused() || switch.focused())
                        && ui.input().preedit.is_empty()
                        && ui.input().shift
                        && ui.take_key(Key::F10);
                    if shortcut || name.secondary_clicked() || switch.secondary_clicked() {
                        let r = name.rect();
                        let at =
                            if shortcut { (r.x + 12., r.y + r.h) } else { ui.input().pointer.unwrap_or((r.x, r.y)) };
                        self.popup = Some(RowMenu { id, menu: PointMenu::new(at) });
                        ui.request_repaint();
                    }
                }
                if !self.locked && let Some(menu) = menu {
                    ui.dropdown_menu(&menu).children(|ui| {
                        if ui.menu_item(labels.reorder).icon(IconName::GripVertical).clicked() {
                            self.moving = Some((id, i));
                            self.focus_row(id);
                        }
                        for cmd in row.commands {
                            if ui.menu_item(cmd.label).when(cmd.destructive, |b| b.danger()).clicked() {
                                event = Some(ItemEvent::Command { id, action: cmd.action });
                            }
                        }
                    });
                }
                if self.locked || self.popup.is_some() {
                    return;
                }
                // The grip is painted inside the name. While reordering, only
                // the picked row can start a drag, but every row can receive it.
                if (moving.is_none() || picked) && ui.drag_source(&name, || Drag(id, name.id())) {
                    self.drag = Some(name.id());
                }
                let mut target = ui.drop_target::<Drag<Id>>(&name);
                if let Some(Drag(from, key)) = target.drop()
                    && self.drag == Some(key)
                    && let Some(original) = index(from)
                {
                    self.moving = None;
                    self.focus_row(from);
                    // The keyboard preview may already have remapped the rows.
                    if original != i {
                        event = Some(ItemEvent::Move { id: from, to: i });
                    }
                }
                if moving.is_none() && name.clicked() {
                    event = Some(ItemEvent::Select(id));
                }
                if picked && name.lost_focus() {
                    self.moving = None;
                }
                if !name.focused() || !ui.input().preedit.is_empty() {
                    return;
                }
                let next = destination(ui, i, last, self.page);
                if picked {
                    let cancel = ui.take_key(Key::Escape);
                    if cancel || ui.take_key(Key::Enter) || ui.take_key(Key::Space) {
                        self.moving = None;
                        self.focus_row(id);
                        if !cancel && source(i) != i {
                            event = Some(ItemEvent::Move { id, to: i });
                        }
                    } else if next != i {
                        self.moving = Some((id, next));
                        reveal = Some(next);
                    }
                } else if next != i {
                    self.focus_row(rows[next].id);
                } else if ui.take_key(Key::Space) {
                    self.moving = Some((id, i));
                } else if ui.take_key(Key::Enter) {
                    event = Some(ItemEvent::Select(id));
                }
            });
        if let Some(mut popup) = self.popup.take()
            && let Some(i) = index(popup.id)
            && !rows[i].busy
            && !self.pending.contains(&popup.id)
        {
            let id = popup.id;
            match popup.show(ui, theme, labels, rows[i].commands) {
                PointMenuResult::Open => self.popup = Some(popup),
                PointMenuResult::Dismiss => {}
                PointMenuResult::Return => self.focus_row(id),
                PointMenuResult::Choose(0) => {
                    self.moving = Some((id, i));
                    self.focus_row(id);
                }
                PointMenuResult::Choose(entry) => {
                    self.focus_row(id);
                    event = Some(ItemEvent::Command { id, action: rows[i].commands[entry - 1].action });
                }
            }
        }
        if let Some(metrics) = ui.scroll_metrics(&list) {
            // Template creation can resize the list after selection has changed.
            // The previous extent cannot include a newly appended last row.
            let layout = (metrics.viewport, metrics.extent, height);
            if self.viewport.replace(layout) != Some(layout) && moving.is_none() {
                reveal = reveal.or_else(|| selected.and_then(index));
            }
            self.page = (metrics.viewport / height).floor().max(1.) as usize;
        } else {
            self.viewport = None;
        }
        if let Some(&Drag(id, key)) = ui.drag_payload::<Drag<Id>>()
            && self.drag == Some(key)
            && let Some(i) = index(id)
        {
            ui.drag_preview(|ui| {
                ui.text(rows[i].name);
            });
        }
        if let Some((id, _)) = self.request {
            reveal = index(id);
            ui.request_repaint();
        }
        if let Some(i) = reveal {
            ui.scroll_to_row(&list, i);
        }
        event
    }
}

struct RowView<'a, Id, Action> {
    end_padding: f32,
    context: bool,
    row: ItemRow<'a, Id, Action>,
    active: bool,
    busy: bool,
    disabled: bool,
    locked: bool,
    /// The part of the row a key moved the focus to.
    keyed: Option<Part>,
    face: RowFace<'a>,
}

/// What is painted of a row beside its name.
#[derive(Clone, Copy)]
struct RowFace<'a> {
    confirmation: Option<&'a dyn ItemConfirmation>,
    picked: bool,
    /// The second line.
    visible: Option<&'a str>,
    /// What takes the place of its words.
    line: Option<&'a dyn ItemLine>,
    /// The mark and its left edge.
    mark: Option<(ItemMark, f32)>,
    unsaved: bool,
    /// How far below its place the row is drawn while it slides there.
    slide: f32,
    /// Full travel distance used to normalize fade-in opacity during a slide.
    slide_range: f32,
}

impl<Id: Copy, Action: Copy> RowView<'_, Id, Action> {
    fn controls(
        self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        labels: ItemLabels<'_>,
        i: usize,
        count: usize,
    ) -> (cpui::Response, cpui::Response, Option<cpui::Response>) {
        let Self { row, active, disabled, locked, context, busy, keyed, face, end_padding } = self;
        let picked = face.picked;
        let detail = row.detail;
        let reason = row.toggle_disabled_reason.filter(|&text| text != detail);
        let mut full = format!("{} / {}  {}  {}", i + 1, count, row.name, detail);
        for state in [
            busy.then_some(labels.pending),
            context.then_some(labels.menu),
            reason,
            active.then_some(labels.selected),
            picked.then_some(labels.moving),
        ]
        .into_iter()
        .flatten()
        {
            full.push_str("  ");
            full.push_str(state);
        }
        let scale = scale(theme);
        let height = row_height(scale);
        let selection = ui.animate("row-selection", f32::from(active));
        let turn = face.mark.map_or(0., |(mark, _)| mark_turn(ui, theme, mark));
        // A row is plain, and the selected one stands on the theme's color, from its mark to its
        // switch. The keyboard adds a ring and leaves the color, and a press adds none, so the row
        // just opened looks like any selected one. The name is higher than the box of its row and
        // takes the gap to the next one.
        let selected = selected_ground(&theme.palette);
        let plain = selected.alpha(0.);
        // The ring around the row is the one of the name too, which would have its own higher one.
        let base = ui.theme();
        let ringless = cpui::Theme { ring: base.ring.alpha(0.), ..base };
        let (slide, slide_range) = (face.slide, face.slide_range.max(height));
        // On its way the row crosses the one that was placed, so it starts unseen and shows as it
        // comes clear of that row.
        let place = ui.row().w_fill().h(height).items_center();
        place.when(slide != 0., |r| r.offset(0., slide).opacity(1. - (slide.abs() / slide_range).min(1.))).children(|ui| ui.row()
            .w_fill()
            .h(height - ROW_GAP)
            .items_center()
            .gap(ROW_CONTROL_GAP * scale)
            .pr(end_padding)
            .rounded(theme.radii.control)
            .bg(plain.mix(selected, selection))
            .when(picked && !active, |r| r.bg(theme.palette.surface_elevated))
            .when(!locked && !picked && !active, |r| r.hover(|r| r.bg(theme.palette.surface)))
            .when(!locked, |r| r.active(|r| r.bg(theme.palette.primary_active)))
            .children(|ui| {
                let name = ui.column()
                    .w_fill()
                    .my(-ROW_GAP / 2.)
                    .disabled(locked)
                    .when(locked, |c| c.opacity(base.disabled_opacity))
                    .children(|ui| ui.with_theme(ringless, |ui| ui
                    .canvas(Sizing::FILL, height)
                    .rounded(theme.radii.control)
                    .keys(&[
                        Key::Enter,
                        Key::Space,
                        Key::Up,
                        Key::Down,
                        Key::Home,
                        Key::End,
                        Key::PageUp,
                        Key::PageDown,
                        Key::F10,
                        Key::Escape,
                    ])
                    .aria_role(Role::Button)
                    .aria_label(&full)
                    .paint(|p| paint_name(p, theme, i, row.name, face, turn))));
                if !locked && !ui.is_dragging() {
                    let mut hint = format!("{}\n{}", row.name, detail);
                    if context {
                        hint.push('\n');
                        hint.push_str(labels.menu);
                    }
                    for extra in
                        [busy.then_some(labels.pending), reason, picked.then_some(labels.moving)].into_iter().flatten()
                    {
                        hint.push('\n');
                        hint.push_str(extra);
                    }
                    ui.tooltip(&name, hint);
                }
                // CPUI settles input with a second pass before drawing.
                // Discard the proposal and pass the committed value again.
                let buttons = |ui: &mut Ui| {
                    let switch = if let Some(confirmation) = face.confirmation {
                        confirmation.show(ui, theme)
                    } else {
                        let mut value = row.on;
                        scaled_switch(
                            ui,
                            theme,
                            &mut value,
                            "",
                            SwitchOptions {
                                disabled,
                                name: Some(row.name),
                                description: Some(row.toggle_disabled_reason.unwrap_or(detail)),
                                at_row_end: true,
                                ..SwitchOptions::default()
                            },
                        )
                    };
                    let menu = (!context).then(|| {
                        ui.button("")
                            .small()
                            .ghost()
                            .icon(IconName::More)
                            .icon_only()
                            .disabled(locked)
                            .aria_label(format!("{} {}", labels.menu, row.name))
                            .tooltip(labels.menu)
                            .response()
                    });

                    (switch, menu)
                };
                let (switch, menu) = buttons(ui);
                let by_key = match keyed {
                    Some(Part::Name) => name.focused(),
                    Some(Part::Switch) => switch.focused(),
                    _ => false,
                };
                // A picked row has its ring at once, and keeps it as it is put down.
                let ring = ui.animate("row-ring", f32::from(picked || by_key || name.focus_ring() > 0.));
                let ring = if picked { 1. } else { ring };
                if ring > 0. {
                    let color = theme.palette.focus;
                    ui.row().absolute().inset(0.).rounded(theme.radii.control).ring(2., color.alpha(color.a * ring));
                }
                (name, switch, menu)
            }))
    }
}

fn destination(ui: &mut Ui<'_>, i: usize, last: usize, page: usize) -> usize {
    if ui.take_key(Key::Down) {
        (i + 1).min(last)
    } else if ui.take_key(Key::Up) {
        i.saturating_sub(1)
    } else if ui.take_key(Key::Home) {
        0
    } else if ui.take_key(Key::End) {
        last
    } else if ui.take_key(Key::PageUp) {
        i.saturating_sub(page)
    } else if ui.take_key(Key::PageDown) {
        (i + page).min(last)
    } else {
        i
    }
}

/// The title of a row without a mark. Pass an empty position outside a move. Only a move
/// reserves grip space.
pub fn item_title(p: &Painter<'_>, s: f32, name: &str, position: &str) -> String {
    fit_title(p, s, name, name_width(p, s, ROW_INSET_X, position))
}

fn fit_title(p: &Painter<'_>, s: f32, name: &str, width: f32) -> String {
    let title = Font::ui(14. * s);
    crate::middle_ellipsis(name, width, |v| p.measure(title, v))
}

/// How large the marks and their gaps are in text of scale `s`. They stop growing before the text
/// does, which leaves the room of large text to the name.
fn mark_scale(s: f32) -> f32 {
    s.min(4. / 3.)
}

/// The left edge of a mark whose middle the caller may have set, on a whole pixel.
fn mark_left(s: f32, center: Option<f32>) -> f32 {
    center.map_or(ROW_INSET_X, |x| (x - MARK_SIZE * mark_scale(s) / 2.).max(0.).round())
}

/// Where the two lines start.
fn name_start(s: f32, mark_left: Option<f32>) -> f32 {
    mark_left.map_or(ROW_INSET_X, |left| left + ((MARK_SIZE + MARK_GAP) * mark_scale(s)).round())
}

/// The room a row `width` wide leaves to its name where [`ItemList::align_marks`] puts the middle
/// of its mark at `mark_center`, for a host that picks the width of the list by its names.
pub fn item_name_room(theme: &SegalTheme, width: f32, mark_center: f32) -> f32 {
    let s = scale(theme);
    let start = name_start(s, Some(mark_left(s, Some(mark_center))));
    (width - start - ROW_CONTROL_GAP * s - crate::widgets::switch_width(theme)).max(0.)
}

fn name_width(p: &Painter<'_>, s: f32, start: f32, position: &str) -> f32 {
    let reserve = if position.is_empty() { 0. } else { p.measure(Font::ui(12. * s), position).max(16. * s) + 4. * s };
    (p.size().0 - start - reserve).max(0.)
}

fn paint_name(p: &mut Painter<'_>, theme: &SegalTheme, i: usize, name: &str, face: RowFace<'_>, turn: f32) {
    let RowFace { picked, visible: detail, line, mark, unsaved, .. } = face;
    let s = scale(theme);
    let (w, h) = p.size();
    let c = theme.palette;
    let small = Font::ui(12. * s);
    let title = Font::ui(14. * s);
    let position = if picked { format!("#{}", i + 1) } else { String::new() };
    let second = ROW_INSET_Y + TITLE_HEIGHT * s;
    if picked {
        let grip = DETAIL_HEIGHT * s;
        p.text(small, (w - p.measure(small, &position), ROW_INSET_Y), &position, c.secondary_text);
        p.icon(IconName::GripVertical, Rect::new(w - grip, second, grip, grip), c.focus);
    }
    if let Some((mark, left)) = mark {
        // The mark stays at the row's middle with one line or two, on whole pixels.
        let size = MARK_SIZE * mark_scale(s);
        paint_item_mark(p, theme, mark, (left, ((h - size) / 2.).round()), size, turn);
    }
    // Paint the leading inset inside the canvas to keep the full name target.
    let y = if detail.is_some() || line.is_some() { ROW_INSET_Y } else { (h - TITLE_HEIGHT * s) / 2. };
    let x = name_start(s, mark.map(|(_, left)| left));
    let width = name_width(p, s, x, &position);
    let dot = if unsaved { (UNSAVED_GAP + UNSAVED_SIZE) * mark_scale(s) } else { 0. };
    let shown = fit_title(p, s, name, (width - dot).max(0.));
    p.text(title, (x, y), &shown, c.text);
    if unsaved {
        let size = UNSAVED_SIZE * mark_scale(s);
        let left = x + p.measure(title, &shown) + UNSAVED_GAP * mark_scale(s);
        p.rounded(Rect::new(left, y + (TITLE_HEIGHT * s - size) / 2., size, size), size / 2., c.secondary_text);
    }
    if let Some(line) = line {
        line.paint(p, theme, Rect::new(x, second, width, DETAIL_HEIGHT * s), 12. * s);
    } else if let Some(text) = detail {
        let line = crate::sentence_prefix(text, width, |v| p.measure(small, v));
        p.text(small, (x, second), line, c.secondary_text);
    }
}

#[cfg(test)]
mod tests {
    use cpui::accesskit::Rect as Bounds;
    use cpui::{App, Context, Offscreen};

    use super::*;
    use crate::node_card::STATUS_ACTIVE_GREEN;

    const NAMES: [&str; 2] = ["字幕だけ", "配信用"];

    /// A caller that accepts every change at once, and can stop taking the list's events.
    struct Rows {
        theme: SegalTheme,
        list: ItemList<usize>,
        on: [bool; 2],
        locked: bool,
        /// The first row has a request in flight elsewhere.
        busy: bool,
        /// Why the second row's switch cannot be used.
        reason: Option<&'static str>,
        /// Every change the list asked for, taken or not.
        asked: u32,
        changes: u32,
    }

    impl Rows {
        fn new(theme: SegalTheme) -> Self {
            let list = ItemList::default();
            Self { theme, list, on: [true, false], locked: false, busy: false, reason: None, asked: 0, changes: 0 }
        }
    }

    impl App for Rows {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            let rows = [0, 1].map(|id| ItemRow::<usize, ()> {
                id,
                name: NAMES[id],
                detail: "2 ノード",
                on: self.on[id],
                busy: self.busy && id == 0,
                toggle_disabled_reason: self.reason.filter(|_| id == 1),
                commands: &[],
            });
            let labels =
                ItemLabels { open: "一覧", selected: "表示中", pending: "処理中", menu: "操作", reorder: "並べ替え", moving: "移動中" };
            self.list.lock_switches(self.locked);
            ui.column().fill().children(|ui| {
                let event = self.list.show(ui, &theme, &rows, Some(0), false, labels);
                if let Some(ItemEvent::Toggle { id, on }) = event {
                    self.asked += 1;
                    if !self.locked {
                        self.on[id] = on;
                        self.list.finish_toggle(id);
                        self.changes += 1;
                    }
                }
            });
        }
    }

    /// Each row's switch as (disabled, bounds) and each row's name as (label, bounds).
    type Seen = (Vec<(bool, Bounds)>, Vec<(String, Bounds)>);

    fn seen(ctx: &Context) -> Seen {
        let tree = ctx.accessibility();
        let part = |role: Role, name: &str| {
            let found = tree.nodes.iter().find(|(_, n)| n.role() == role && n.label().is_some_and(|label| label.contains(name)));
            found.unwrap_or_else(|| panic!("no {role:?} for {name}")).1.clone()
        };
        let switches = NAMES.map(|name| part(Role::Switch, name)).map(|n| (n.is_disabled(), n.bounds().unwrap()));
        let names = NAMES.map(|name| part(Role::Button, name)).map(|n| (n.label().unwrap().to_owned(), n.bounds().unwrap()));
        (switches.to_vec(), names.to_vec())
    }

    /// A caller whose rows lead with marks, as the workflow list does. The first row is selected
    /// and stays off. The second is one at rest, and its face is the one under test.
    struct Marked {
        theme: SegalTheme,
        list: ItemList<usize>,
        face: ItemFace<'static>,
        /// Why the second row's switch cannot be used.
        reason: Option<&'static str>,
        /// The second row has a request in flight elsewhere.
        busy: bool,
    }

    impl Marked {
        fn new(theme: SegalTheme, mark: ItemMark) -> Self {
            let face = ItemFace { mark: Some(mark), ..ItemFace::default() };
            Self { theme, list: ItemList::default(), face, reason: None, busy: false }
        }
    }

    impl App for Marked {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            let rows = [0, 1].map(|id| ItemRow::<usize, ()> {
                id,
                name: NAMES[id],
                detail: "収音中  2/2 ノードが動作中",
                on: true,
                busy: self.busy && id == 1,
                toggle_disabled_reason: self.reason.filter(|_| id == 1),
                commands: &[],
            });
            let labels = ItemLabels {
                open: "一覧",
                selected: "表示中",
                pending: "処理中",
                menu: "操作",
                reorder: "並べ替え",
                moving: "移動中",
            };
            let off = ItemFace { mark: Some(ItemMark::Off), ..ItemFace::default() };
            let face = self.face;
            ui.column().fill().children(|ui| {
                self.list.show_with_faces(ui, &theme, &rows, Some(0), false, labels, |index| [off, face][index]);
            });
        }
    }

    fn rgb(color: Color) -> u32 {
        let channel = |v: f32| (v * 255.0).round() as u32;
        (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
    }

    /// The side of a mark's box at 100% and at 200%, where it has stopped growing.
    fn mark_box(scale: u32) -> u32 {
        [15, 20][scale as usize - 1]
    }

    /// The name of the row, and whether something is drawn on the row's ground at a pixel. The gap
    /// to the next row and the rounded corners at the row's left are none of it.
    fn inked(ctx: &Context, target: &Offscreen, row: usize) -> (cpui::accesskit::Rect, impl Fn(u32, u32) -> Option<u32>) {
        let name = seen(ctx).1[row].1;
        let shot = target.snapshot();
        let gap = (ROW_GAP / 2.) as u32;
        let (left, top, bottom) = (name.x0 as u32, name.y0 as u32 + gap, name.y1 as u32 - gap);
        let pixel = move |x: u32, y: u32| shot.pixels[(y * shot.width + x) as usize] & 0x00ff_ffff;
        let ground = pixel(left + 6, (top + bottom) / 2);
        let corner = ROW_INSET_X as u32;
        let inked = move |x: u32, y: u32| {
            let inside = (top..bottom).contains(&y) && (x >= left + corner || (top + corner..bottom - corner).contains(&y));
            Some(pixel(x, y)).filter(|&color| inside && color != ground)
        };
        (name, inked)
    }

    /// What is drawn in the second row before its name, and where the name starts. The first
    /// is each pixel that is not the ground, as (x, y, color) from the corner of the
    /// mark's box, 12 px in from the row's left, at the row's middle. The second is the first column with ink past the box, counted from the row's left.
    fn lead(ctx: &Context, target: &Offscreen, scale: u32) -> (Vec<(i32, i32, u32)>, Option<u32>) {
        let (name, inked) = inked(ctx, target, 1);
        let (left, top, bottom) = (name.x0 as u32, name.y0 as u32, name.y1 as u32);
        let box_top = ((name.y0 + name.y1) / 2.0 - f64::from(mark_box(scale)) / 2.0).round() as i32;
        // Two more columns than the box, so that a mark too wide is seen.
        let past = left + 12 + mark_box(scale) + 2;
        let mut ink = Vec::new();
        for y in top..bottom {
            for x in left..past {
                if let Some(color) = inked(x, y) {
                    ink.push((x as i32 - left as i32 - 12, y as i32 - box_top, color));
                }
            }
        }
        let text = (past..name.x1 as u32).find(|&x| (top..bottom).any(|y| inked(x, y).is_some()));
        (ink, text.map(|x| x - left))
    }

    /// Where the ink of the second row's name begins, as (column, line) from the row's corner.
    /// It looks past `from` columns, the room of a mark.
    fn name_ink(ctx: &Context, target: &Offscreen, from: u32) -> (u32, u32) {
        name_ink_of(ctx, target, 1, from)
    }

    fn name_ink_of(ctx: &Context, target: &Offscreen, row: usize, from: u32) -> (u32, u32) {
        let (name, inked) = inked(ctx, target, row);
        let (left, right, top, bottom) = (name.x0 as u32, name.x1 as u32, name.y0 as u32, name.y1 as u32);
        let column = (left + from..right).find(|&x| (top..bottom).any(|y| inked(x, y).is_some())).expect("the row has a name");
        let line = (top..bottom).find(|&y| (left + from..right).any(|x| inked(x, y).is_some())).expect("the row has a name");
        (column - left, line - top)
    }

    /// The color of the selected row as it shows on the canvas.
    fn selected_on_canvas(theme: &SegalTheme) -> u32 {
        rgb(crate::tokens::tint_over(selected_ground(&theme.palette), theme.palette.canvas))
    }

    /// Whether two colors are a rounding step apart at most.
    fn near(a: u32, b: u32) -> bool {
        (0..3).all(|n| ((a >> (8 * n)) & 0xff).abs_diff((b >> (8 * n)) & 0xff) <= 2)
    }

    #[test]
    fn every_mark_is_one_ring_in_one_box_and_a_second_line_moves_neither_it_nor_the_row() {
        let green = rgb(STATUS_ACTIVE_GREEN);
        for (step, scale) in [1u32, 2].into_iter().enumerate() {
            let theme = SegalTheme::lilac().with_ui_scaling(100 * i64::from(scale)).with_reduced_motion(true);
            let (amber, red, violet) = (rgb(theme.palette.state_warning), rgb(theme.palette.state_failed), rgb(theme.palette.state_active));
            // Each mark with whether something stands inside its ring, and its color. The pale
            // ring is a blend.
            let marks = [
                (ItemMark::Off, false, None),
                (ItemMark::Stopped, false, Some(amber)),
                (ItemMark::Starting, false, Some(violet)),
                (ItemMark::Running, true, Some(green)),
                (ItemMark::Attention, true, Some(amber)),
                (ItemMark::Failed, true, Some(red)),
            ];
            let side = mark_box(scale) as i32;
            let mut app = Marked::new(theme, ItemMark::Off);
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
            let mut place = None;
            let mut shapes = Vec::new();
            let mut starts = Vec::new();
            for (mark, filled, color) in marks {
                let mut drawn = Vec::new();
                let mut lines = Vec::new();
                for note in [None, Some("理由")] {
                    app.face = ItemFace { mark: Some(mark), note, ..ItemFace::default() };
                    for _ in 0..3 {
                        let _ = ctx.frame(&mut target, &mut app);
                    }
                    let (ink, text) = lead(&ctx, &target, scale);
                    let (xs, ys) = (ink.iter().map(|p| p.0), ink.iter().map(|p| p.1));
                    let found = (xs.clone().min(), ys.clone().min(), xs.max(), ys.max());
                    let whole = (Some(0), Some(0), Some(side - 1), Some(side - 1));
                    assert_eq!(found, whole, "{mark:?} at {scale}x: {ink:?}");
                    // Each mark has its color where its line covers a whole pixel, and no other's.
                    for known in [amber, green, red, violet] {
                        let has = ink.iter().any(|&(.., drawn)| near(drawn, known));
                        assert_eq!(has, color == Some(known), "{mark:?} at {scale}x: {ink:?}");
                    }
                    // The name starts past the box, at the same column whatever the mark. A second
                    // line has its own first letter, so the name is measured alone.
                    if note.is_none() {
                        starts.push(text.expect("the row has a name"));
                    }
                    lines.push(name_ink(&ctx, &target, 12 + mark_box(scale) + 2).1);
                    // The rows and their switches stand where they did for every mark and line.
                    let rows = seen(&ctx);
                    let bounds = (
                        rows.0.iter().map(|s| s.1).collect::<Vec<_>>(),
                        rows.1.iter().map(|n| n.1).collect::<Vec<_>>(),
                    );
                    assert_eq!(place.get_or_insert(bounds.clone()), &bounds, "{mark:?} {note:?}");
                    drawn.push(ink);
                }
                assert_eq!(drawn[0], drawn[1], "{mark:?} moves when the second line appears");
                // A name alone on its line stands at the row's middle: 20 px of the row's height
                // at 100% are the line's, and a name above a second line is 8 px from the top.
                let height = seen(&ctx).1[1].1.height().round() as u32;
                assert_eq!(lines[0] - lines[1], (height - 20 * scale) / 2 - 8, "{mark:?} at {scale}x: {lines:?}");
                let inside = drawn[0].iter().filter(|&&(x, y, _)| {
                    let (dx, dy) = (x as f32 + 0.5 - side as f32 / 2., y as f32 + 0.5 - side as f32 / 2.);
                    dx.hypot(dy) < side as f32 * 0.3
                });
                assert_eq!(inside.count() > 0, filled, "{mark:?} at {scale}x: {:?}", drawn[0]);
                let mut shape: Vec<_> = drawn.remove(0).into_iter().map(|(x, y, _)| (x, y)).collect();
                shape.sort_unstable();
                shapes.push(shape);
            }
            // Every state has its own shape, except the two empty rings: off and none of it runs.
            assert_eq!(shapes[0], shapes[1], "{scale}x");
            let [_, _, _, running, attention, failed] = &shapes[..] else { panic!("six marks") };
            assert!(running != attention && attention != failed && running != failed, "{scale}x");

            // A row without a mark keeps no room for one: its name starts at the row's inset.
            app.face = ItemFace::default();
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let start = name_ink(&ctx, &target, 0).0;
            assert!(start >= 12, "{scale}x: {start}");
            // A mark and its gap take 24 px at 100% from the name, whatever the font's own margin.
            assert_eq!(starts, vec![start + [24, 32][step]; starts.len()], "{scale}x");
        }
    }

    #[test]
    fn a_marked_row_writes_only_its_note_and_a_row_without_a_mark_says_why_it_waits() {
        use std::time::{Duration, Instant};
        const DETAIL: &str = "収音中  2/2 ノードが動作中";
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
        // The line the second row's name starts at, whether its switch is disabled, what a
        // reader hears and what the tooltip shows when the pointer rests on the row.
        let mut marked = |reason: Option<&'static str>, note: Option<&'static str>, busy: bool| {
            let mut app = Marked::new(theme, ItemMark::Attention);
            (app.reason, app.face.note, app.busy) = (reason, note, busy);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let (switches, names) = seen(&ctx);
            let line = name_ink(&ctx, &target, 12 + mark_box(1) + 2).1;
            let mut now = Instant::now();
            ctx.input.pointer = Some((names[1].1.x0 as f32 + 15., names[1].1.y0 as f32 + 15.));
            for _ in 0..12 {
                now += Duration::from_millis(60);
                ctx.input.time = Some(now);
                let _ = ctx.frame(&mut target, &mut app);
            }
            // The tooltip is open, and its words are the ones a reader has as the description.
            let tree = ctx.accessibility();
            assert_eq!(tree.nodes.iter().filter(|(_, n)| n.role() == Role::Tooltip).count(), 1);
            let mut hints = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Label).filter_map(|(_, n)| n.value());
            let hint = hints.next().expect("the row has a tooltip").to_owned();
            assert_eq!(hints.next(), None);
            let row = tree.nodes.iter().find(|(_, n)| n.label() == Some(names[1].0.as_str())).expect("the row");
            assert_eq!(row.1.description(), Some(hint.as_str()));
            (ctx.input.pointer, ctx.input.time) = (None, None);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            (line, switches[1].0, names[1].0.clone(), hint)
        };
        let alone = marked(None, None, false);
        let disabled = marked(Some("読み取り専用"), None, false);
        let waiting = marked(None, None, true);
        let noted = marked(Some("読み取り専用"), Some("下書き"), true);
        // The mark stands for the state. The name keeps the row's middle, and the words go to
        // the reader and the tooltip: the detail, the reason and the notice of a request.
        assert_eq!(disabled.0, alone.0, "a reason alone draws no second line beside a mark");
        assert_eq!(waiting.0, alone.0, "a request alone draws no second line beside a mark");
        assert_eq!((alone.1, disabled.1, waiting.1), (false, true, true));
        for words in [&alone.2, &alone.3, &disabled.2, &disabled.3, &waiting.2, &waiting.3, &noted.2, &noted.3] {
            assert!(words.contains(NAMES[1]) && words.contains(DETAIL), "{words}");
        }
        for (said, reason, pending) in [(&alone, false, false), (&disabled, true, false), (&waiting, false, true)] {
            for words in [&said.2, &said.3] {
                assert_eq!(words.contains("読み取り専用"), reason, "{words}");
                assert_eq!(words.contains("処理中"), pending, "{words}");
            }
        }
        // A note takes the second line, and the rest of the words stay where they were.
        assert!(noted.0 < alone.0, "a note takes the second line");
        for words in [&noted.2, &noted.3] {
            assert!(words.contains("読み取り専用") && words.contains("処理中"), "{words}");
        }

        // What is drawn in place of a note takes its line, and the row stays as high.
        #[derive(Debug)]
        struct Bar;
        impl ItemLine for Bar {
            fn paint(&self, p: &mut Painter<'_>, theme: &SegalTheme, at: Rect, size: f32) {
                assert_eq!((at.h, size), (16., 12.));
                p.rect(at, theme.palette.state_failed);
            }
        }
        let mut lined = |line: Option<&'static dyn ItemLine>| {
            let mut app = Marked::new(theme, ItemMark::Running);
            app.face.line = line;
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let row = seen(&ctx).1[1].1;
            let shot = target.snapshot();
            let bar = rgb(theme.palette.state_failed);
            let lines: Vec<_> = (0..shot.height).filter(|y| (0..shot.width).any(|x| shot.pixels[(y * shot.width + x) as usize] & 0x00ff_ffff == bar)).collect();
            (name_ink(&ctx, &target, 12 + mark_box(1) + 2).1, row, lines)
        };
        let (bare, drawn) = (lined(None), lined(Some(&Bar)));
        assert_eq!((bare.0, drawn.0), (alone.0, noted.0));
        assert_eq!(bare.1, drawn.1);
        let top = drawn.1.y0 as u32 + 28;
        assert_eq!((bare.2, drawn.2), (Vec::new(), (top..top + 16).collect()));

        // Without marks, a row says on its second line why its switch cannot be used: a reason
        // on the second row, a request in flight on the first.
        let mut plain = |reason: Option<&'static str>, busy: bool| {
            let mut app = Rows::new(theme);
            (app.reason, app.busy) = (reason, busy);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            // Look from the row's inset.
            [0, 1].map(|row| name_ink_of(&ctx, &target, row, 12).1)
        };
        let (free, explained, pending) = (plain(None, false), plain(Some("読み取り専用"), false), plain(None, true));
        assert_eq!(free[0], free[1]);
        assert!(explained[1] < free[1] && explained[0] == free[0], "{explained:?} and {free:?}");
        assert!(pending[0] < free[0] && pending[1] == free[1], "{pending:?} and {free:?}");
    }

    #[test]
    fn a_name_keeps_both_ends_and_gives_a_mark_its_width_at_every_scale() {
        const LONG: &str = "workflow-0123456789-abcdefghijklmnopqrstuvwxyz-end";
        /// The titles of a short and a long name in a row whose text has 148 px at 100%:
        /// without a mark, with one, and with one during a move. Then the room the name has in
        /// each case, with a short position and a long one, and how wide those two are.
        struct Probe(f32, Vec<String>, Vec<f32>);
        impl App for Probe {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let scale = self.0;
                ui.canvas(ROW_INSET_X + 148. * scale, 52. * scale).paint(|p| {
                    let start = name_start(scale, Some(mark_left(scale, None)));
                    let room = |position: &str| name_width(p, scale, start, position);
                    self.1 = vec![
                        item_title(p, scale, "abc", ""),
                        fit_title(p, scale, "abc", room("")),
                        item_title(p, scale, LONG, ""),
                        fit_title(p, scale, LONG, room("")),
                        fit_title(p, scale, LONG, room("12 / 12")),
                    ];
                    let small = Font::ui(12. * scale);
                    self.2 = vec![
                        name_width(p, scale, name_start(scale, None), ""),
                        room(""),
                        room("1"),
                        room("12 / 12"),
                        p.measure(small, "1"),
                        p.measure(small, "12 / 12"),
                    ];
                });
            }
        }
        let mut counts = Vec::new();
        for scale in [1., 2.] {
            let mut probe = Probe(scale, Vec::new(), Vec::new());
            let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
            let mut target = Offscreen::new(400.0, 120.0, 1.0).expect("offscreen");
            for _ in 0..2 {
                let _ = ctx.frame(&mut target, &mut probe);
            }
            let [short, short_marked, plain, marked, moving] = &probe.1[..] else { panic!("{:?}", probe.1) };
            assert_eq!((short.as_str(), short_marked.as_str()), ("abc", "abc"));
            let shown = |title: &String| title.replace('…', "").chars().count();
            for title in [plain, marked, moving] {
                assert!(title.starts_with("wo") && title.ends_with("nd") && title.contains('…'), "{title}");
            }
            // The mark takes room from the name, and the position shown during a move takes more.
            assert!(shown(marked) < shown(plain) && shown(moving) < shown(marked), "{:?}", probe.1);
            counts.push([plain, marked, moving].map(shown));
            // The mark and its gap take 24 px at 100% and 32 px at 200%. A move keeps the position's width, or 16 px
            // for a short one, and a 4 px gap before it.
            let [plain, marked, short_move, long_move, short, long] = probe.2[..] else { panic!("{:?}", probe.2) };
            assert!(short < 16. * scale && long > 16. * scale, "{:?}", probe.2);
            let marked_room = 148. * scale - if scale == 1. { 24. } else { 32. };
            let rooms = [148. * scale, marked_room, marked_room - 20. * scale, marked_room - 4. * scale - long];
            for (found, room) in [plain, marked, short_move, long_move].into_iter().zip(rooms) {
                assert!((found - room).abs() < 0.01, "{scale}x: {:?} and {rooms:?}", probe.2);
            }
        }
        // The letters and their room grow together, so as many fit at 200%. A font's hinting may
        // move the cut by a letter at each end.
        for (small, large) in counts[0].into_iter().zip(counts[1]) {
            assert!(small.abs_diff(large) <= 2, "{counts:?}");
        }
    }

    #[test]
    fn only_the_selected_row_has_a_ground_from_its_mark_to_its_switch_and_the_gap_belongs_to_the_name() {
        for scale in [1u32, 2] {
            let theme = SegalTheme::lilac().with_ui_scaling(100 * i64::from(scale)).with_reduced_motion(true);
            let mut app = Marked::new(theme, ItemMark::Off);
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let (switches, names) = seen(&ctx);
            let shot = target.snapshot();
            let pixel = |x: f64, y: f64| shot.pixels[(y as u32 * shot.width + x as u32) as usize] & 0x00ff_ffff;
            let behind = pixel(names[1].1.x0 + 20., names[1].1.y1 + 20.);
            for (row, ground) in [(0, selected_on_canvas(&theme)), (1, behind)] {
                let (name, switch) = (names[row].1, switches[row].1);
                let middle = (name.y0 + name.y1) / 2.;
                assert!(((switch.y0 + switch.y1) / 2. - middle).abs() < 0.6, "{scale}x row {row}: {switch:?} beside {name:?}");
                // Before the mark, over the name, and on both sides of the switch.
                let spots = [(name.x0 + 6., middle), (name.x0 + 40., name.y0 + 4.), (switch.x0 - 3., middle), (switch.x1 + 4., middle)];
                let found = spots.map(|(x, y)| pixel(x, y));
                assert!(found.iter().all(|&color| near(color, ground)), "{scale}x row {row}: {found:x?} for {ground:x}");
                assert_eq!([pixel(name.x0 + 40., name.y0 + 1.), pixel(name.x0 + 40., name.y1 - 1.)], [behind; 2], "{scale}x row {row}");
            }
            // The names meet in the middle of the gap, so that no press falls between two rows.
            assert_eq!(names[0].1.y1, names[1].1.y0, "{scale}x");

            // The keyboard on a name puts one ring around the whole row.
            ctx.input.push_key(Key::Tab);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let tree = ctx.accessibility();
            let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.bounds());
            assert_eq!(focused, Some(names[0].1), "{scale}x");
            let shot = target.snapshot();
            let pixel = |x: f64, y: f64| shot.pixels[(y as u32 * shot.width + x as u32) as usize] & 0x00ff_ffff;
            let (name, switch) = (names[0].1, switches[0].1);
            let top = name.y0 + f64::from(ROW_GAP) / 2.;
            let across = |y: f64| [name.x0 + 40., name.x1 - 12., switch.x0 + 4.].map(|x| pixel(x, y));
            for y in [top - 1., top, top + 1., top + 3.] {
                assert!(across(y).iter().all(|&color| color == across(y)[0]), "{scale}x, {} px from the ground: {:x?}", y - top, across(y));
            }
            assert!(near(across(top)[0], rgb(theme.palette.focus)) || near(across(top - 1.)[0], rgb(theme.palette.focus)), "{scale}x");
        }
    }

    /// The color of the ground of each row, and which rows have a ring.
    fn looks(ctx: &Context, target: &Offscreen, theme: &SegalTheme) -> [(u32, bool); 2] {
        let shot = target.snapshot();
        let pixel = |x: f64, y: f64| shot.pixels[(y as u32 * shot.width + x as u32) as usize] & 0x00ff_ffff;
        let names = seen(ctx).1;
        [0, 1].map(|row| {
            let (name, edge) = (names[row].1, names[row].1.y0 + f64::from(ROW_GAP) / 2.);
            let ring = [edge - 2., edge - 1., edge].iter().any(|&y| near(pixel(name.x0 + 40., y), rgb(theme.palette.focus)));
            (pixel(name.x0 + 6., (name.y0 + name.y1) / 2.), ring)
        })
    }

    #[test]
    fn a_press_leaves_the_rows_as_they_are_and_a_key_that_moves_the_focus_adds_a_ring_alone() {
        for theme in [SegalTheme::default(), SegalTheme::lilac()] {
            let theme = theme.with_reduced_motion(true);
            let mut app = Marked::new(theme, ItemMark::Off);
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
            let mut frames = |ctx: &mut Context, app: &mut Marked, key: Option<Key>| {
                if let Some(key) = key {
                    ctx.input.push_key(key);
                }
                for _ in 0..3 {
                    let _ = ctx.frame(&mut target, app);
                }
                looks(ctx, &target, &theme)
            };
            let rest = frames(&mut ctx, &mut app, None);
            let (selected, plain) = (rest[0].0, rest[1].0);
            assert!(near(selected, selected_on_canvas(&theme)) && near(plain, rgb(theme.palette.canvas)), "{rest:x?}");
            let rings = |first: bool, second: bool| [(selected, first), (plain, second)];
            assert_eq!(rest, rings(false, false));

            let mut press = |ctx: &mut Context, app: &mut Marked, row: usize| {
                let name = seen(ctx).1[row].1;
                ctx.input.pointer = Some((name.x0 as f32 + 60., ((name.y0 + name.y1) / 2.) as f32));
                (ctx.input.pressed, ctx.input.down) = (true, true);
                frames(ctx, app, None);
                (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
                let _ = frames(ctx, app, None);
                ctx.input.released = false;
                // The pointer leaves, and what it did to the row under it with it.
                ctx.input.pointer = None;
                let looks = frames(ctx, app, None);
                assert!(app.list.focus == Some((row, Part::Name)));
                looks
            };
            for row in [1, 0] {
                assert_eq!(press(&mut ctx, &mut app, row), rings(false, false), "row {row}");
            }
            // The list takes these keys itself and moves the focus a pass later.
            assert_eq!(frames(&mut ctx, &mut app, Some(Key::Down)), rings(false, true));
            assert_eq!(frames(&mut ctx, &mut app, Some(Key::Up)), rings(true, false));
            // A row has a ring during a move, and keeps it when the move is given up.
            assert_eq!(frames(&mut ctx, &mut app, Some(Key::Space)), rings(true, false));
            assert_eq!(frames(&mut ctx, &mut app, Some(Key::Escape)), rings(true, false));
        }
    }

    #[test]
    fn a_row_asked_to_take_the_focus_has_a_ring_after_a_key_and_none_after_a_press() {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        for (typed, part) in [(true, Part::Name), (false, Part::Name), (true, Part::Switch), (false, Part::Switch)] {
            let mut app = Marked::new(theme, ItemMark::Off);
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
            let _ = ctx.frame(&mut target, &mut app);
            // The answer to a dialog, far from the list.
            ctx.input.pointer = Some((300., 230.));
            if typed {
                ctx.input.push_key(Key::Enter);
            } else {
                (ctx.input.pressed, ctx.input.down) = (true, true);
            }
            let _ = ctx.frame(&mut target, &mut app);
            (ctx.input.pressed, ctx.input.down) = (false, false);
            match part {
                Part::Switch => app.list.focus_switch(1),
                _ => app.list.focus_row(1),
            }
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            assert!(app.list.focus == Some((1, part)));
            assert_eq!(looks(&ctx, &target, &theme).map(|look| look.1), [false, typed], "typed {typed}");
        }
    }

    #[test]
    fn the_pointer_over_a_row_gives_it_a_quiet_ground_and_leaves_the_selected_one() {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut app = Marked::new(theme, ItemMark::Off);
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
        let _ = ctx.frame(&mut target, &mut app);
        for row in [0, 1] {
            let name = seen(&ctx).1[row].1;
            ctx.input.pointer = Some((name.x0 as f32 + 60., ((name.y0 + name.y1) / 2.) as f32));
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let ground = looks(&ctx, &target, &theme)[row].0;
            let expected = [selected_on_canvas(&theme), rgb(theme.palette.surface)][row];
            assert!(near(ground, expected), "row {row}: {ground:x}");
        }
    }

    #[test]
    fn the_room_for_a_name_is_what_its_row_leaves_beside_the_mark_and_the_switch() {
        // The sizes at which the gaps in the row have grown too.
        for scale in [1.5, 2.] {
            let theme = SegalTheme::lilac().with_ui_scaling((100. * scale) as i64).with_reduced_motion(true);
            let mut app = Marked::new(theme, ItemMark::Off);
            let center = 23. * scale;
            app.list.align_marks(Some(center));
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut target = Offscreen::new(320. * scale, 240., 1.).expect("offscreen");
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let (switches, names) = seen(&ctx);
            let (switch, name) = (switches[1].1, names[1].1);
            let row = (switch.x1 - name.x0) as f32;
            let room = item_name_room(&theme, row, center);
            let start = name_start(scale, Some(mark_left(scale, Some(center))));
            assert!((name.width() as f32 - start - room).abs() <= 0.5, "at {scale}x: {} and {room}", name.width() as f32 - start);
        }
    }

    #[test]
    fn a_dot_follows_the_name_of_an_unsaved_item_and_marks_can_line_up_with_the_caller() {
        for scale in [1u32, 2] {
            let theme = SegalTheme::lilac().with_ui_scaling(100 * i64::from(scale)).with_reduced_motion(true);
            let mut app = Marked::new(theme, ItemMark::Off);
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut target = Offscreen::new(320.0 * scale as f32, 240.0, 1.0).expect("offscreen");
            // Every column of the second row with ink, from the row's left.
            let mut columns = |app: &mut Marked| {
                for _ in 0..3 {
                    let _ = ctx.frame(&mut target, app);
                }
                let (name, inked) = inked(&ctx, &target, 1);
                let (left, top, bottom) = (name.x0 as u32, name.y0 as u32, name.y1 as u32);
                (left..name.x1 as u32).filter(|&x| (top..bottom).any(|y| inked(x, y).is_some())).map(|x| x - left).collect::<Vec<_>>()
            };
            let saved = columns(&mut app);
            app.face.unsaved = true;
            let unsaved = columns(&mut app);
            let dot: Vec<_> = unsaved.iter().copied().filter(|x| !saved.contains(x)).collect();
            // The name stays where it was. The dot is one shape past its end, clear of it.
            assert!(saved.iter().all(|x| unsaved.contains(x)), "{saved:?} and {unsaved:?}");
            let side = [6, 8][scale as usize - 1];
            assert!((side..=side + 1).contains(&(dot.len() as u32)), "{dot:?}");
            assert_eq!(dot.last().unwrap() - dot[0], dot.len() as u32 - 1, "{dot:?}");
            assert!(dot[0] >= saved.last().unwrap() + side - 1, "{dot:?} after {:?}", saved.last());

            // The mark's middle goes where the caller puts it, and the name follows at its gap.
            app.face.unsaved = false;
            app.list.align_marks(Some(23. * scale as f32));
            let moved = columns(&mut app);
            let by = moved[0] - saved[0];
            assert_eq!(by, (23. * scale as f32 - mark_box(scale) as f32 / 2.).round() as u32 - ROW_INSET_X as u32, "at {scale}x");
            assert_eq!(moved, saved.iter().map(|x| x + by).collect::<Vec<_>>(), "at {scale}x");
        }
    }

    #[test]
    fn a_mark_is_drawn_in_the_frame_its_state_changes_and_only_a_start_turns() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        for reduced in [false, true] {
            let theme = SegalTheme::lilac().with_reduced_motion(reduced);
            let mut app = Marked::new(theme, ItemMark::Off);
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
            // Whether the frame asks for another, now or later, and the whole picture.
            let mut frame = |app: &mut Marked, ms: u64| {
                ctx.input.time = Some(start + Duration::from_millis(ms));
                let info = ctx.frame(&mut target, app);
                (info.repaint || info.wake.is_some(), target.snapshot().pixels.clone())
            };
            for ms in [0, 10, 20] {
                frame(&mut app, ms);
            }
            let marks = [ItemMark::Stopped, ItemMark::Starting, ItemMark::Running, ItemMark::Attention, ItemMark::Failed, ItemMark::Off];
            let mut pictures: Vec<Vec<u32>> = Vec::new();
            for (step, mark) in (1u64..).zip(marks) {
                app.face.mark = Some(mark);
                let turns = mark == ItemMark::Starting && !reduced;
                let (repaint, picture) = frame(&mut app, 1000 * step);
                assert_eq!(repaint, turns, "{mark:?}");
                for later in [40, 120, 400] {
                    assert_eq!(frame(&mut app, 1000 * step + later).1 != picture, turns, "{mark:?} after {later} ms");
                }
                assert!(pictures.iter().all(|other| *other != picture), "{mark:?} looks like another mark");
                pictures.push(picture);
            }
        }
    }

    #[test]
    fn locked_switches_are_disabled_and_the_rows_stay_as_they_were() {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut app = Rows::new(theme);
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
        let mut press = |app: &mut Rows, at: Bounds| {
            ctx.input.pointer = Some((((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32));
            let _ = ctx.frame(&mut target, app);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            let _ = ctx.frame(&mut target, app);
            (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
            let _ = ctx.frame(&mut target, app);
            ctx.input.released = false;
            ctx.input.pointer = None;
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, app);
            }
            let tree = ctx.accessibility();
            let row_disabled = NAMES.map(|name| {
                tree.nodes
                    .iter()
                    .find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.contains(name)))
                    .unwrap()
                    .1
                    .is_disabled()
            });
            (seen(&ctx), row_disabled)
        };
        let far = Bounds { x0: 300.0, y0: 220.0, x1: 310.0, y1: 230.0 };
        let (free, free_rows) = press(&mut app, far);
        assert!(free.0.iter().all(|(disabled, _)| !disabled));
        assert_eq!(free_rows, [false, false]);

        app.locked = true;
        let (locked, locked_rows) = press(&mut app, far);
        assert!(locked.0.iter().all(|(disabled, _)| *disabled), "{locked:?}");
        assert_eq!(locked_rows, [true, true], "locked rows are disabled too");
        // Neither a second line nor the pending state appears, and nothing moves.
        assert_eq!(locked.1, free.1);
        assert_eq!(locked.0.iter().map(|s| s.1).collect::<Vec<_>>(), free.0.iter().map(|s| s.1).collect::<Vec<_>>());
        assert_eq!(press(&mut app, locked.0[0].1).0, locked);
        // The list asks for nothing: a caller that still took its events would change nothing either.
        assert_eq!((app.on, app.asked, app.changes), ([true, false], 0, 0));

        // Unlocked, the press that was ignored is not owed: the switch is free, and takes the next one.
        app.locked = false;
        assert_eq!(press(&mut app, far), (free.clone(), [false, false]));
        press(&mut app, free.0[0].1);
        assert_eq!((app.on, app.asked, app.changes), ([false, false], 1, 1));
    }

    #[test]
    fn a_busy_row_or_a_reason_disables_only_its_own_switch_without_the_lock() {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
        let mut disabled = |app: &mut Rows| {
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, app);
            }
            seen(&ctx).0.iter().map(|s| s.0).collect::<Vec<_>>()
        };
        let mut app = Rows::new(theme);
        assert_eq!(disabled(&mut app), [false, false]);
        app.busy = true;
        assert_eq!(disabled(&mut app), [true, false]);
        (app.busy, app.reason) = (false, Some("モデルがありません"));
        assert_eq!(disabled(&mut app), [false, true]);
    }

    /// A caller that takes every move at once, as the workflow list does.
    struct Movable {
        theme: SegalTheme,
        list: ItemList<usize>,
        names: &'static [&'static str],
        order: Vec<usize>,
    }

    const MOVABLE: [&str; 4] = ["一番目", "二番目", "三番目", "四番目"];
    /// The four rows and one that takes the place of another.
    const WITH_SPARE: [&str; 5] = ["一番目", "二番目", "三番目", "四番目", "五番目"];
    /// More rows than the list shows at once.
    const MANY: [&str; 20] = [
        "行01", "行02", "行03", "行04", "行05", "行06", "行07", "行08", "行09", "行10", "行11", "行12", "行13", "行14",
        "行15", "行16", "行17", "行18", "行19", "行20",
    ];

    impl App for Movable {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            let rows: Vec<_> = (self.order.iter())
                .map(|&id| ItemRow::<usize, ()> {
                    id,
                    name: self.names[id],
                    detail: "2 ノード",
                    on: false,
                    busy: false,
                    toggle_disabled_reason: None,
                    commands: &[],
                })
                .collect();
            let labels =
                ItemLabels { open: "一覧", selected: "表示中", pending: "処理中", menu: "操作", reorder: "並べ替え", moving: "移動中" };
            ui.column().fill().children(|ui| {
                if let Some(ItemEvent::Move { id, to }) = self.list.show(ui, &theme, &rows, None, false, labels) {
                    self.order.retain(|&other| other != id);
                    self.order.insert(to, id);
                }
            });
        }
    }

    /// Where the row with this name is drawn, in rows from the top of the list. `None` for a row
    /// the list does not draw.
    fn slot(ctx: &Context, name: &str) -> Option<f64> {
        let tree = ctx.accessibility();
        let found = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|l| l.contains(name)));
        Some(found?.1.bounds().unwrap().y0 / f64::from(row_height(1.)))
    }

    /// The places of the four rows, by the row's own number. A row the list does not have is
    /// left out.
    fn slots(ctx: &Context) -> Vec<f64> {
        MOVABLE.iter().filter_map(|name| slot(ctx, name)).collect()
    }

    #[test]
    fn rows_a_move_passes_slide_one_row_and_the_moved_row_is_placed_at_once() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        for reduced in [false, true] {
            let theme = SegalTheme::lilac().with_reduced_motion(reduced);
            let mut app = Movable { theme, list: ItemList::default(), names: &WITH_SPARE, order: vec![0, 1, 2, 3] };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(320.0, 320.0, 1.0).expect("offscreen");
            let mut ms = 0;
            // One frame at each of `times` after the key; the rows' places and whether more frames follow.
            let mut frames = |app: &mut Movable, key: Option<Key>, times: &[u64]| {
                let from = ms;
                (times.iter())
                    .map(|&after| {
                        ms = from + after;
                        ctx.input.time = Some(start + Duration::from_millis(ms));
                        if after == times[0] && let Some(key) = key {
                            ctx.input.push_key(key);
                        }
                        let output = ctx.frame(&mut target, app);
                        (slots(&ctx), output.repaint)
                    })
                    .collect::<Vec<_>>()
            };
            app.list.focus_row(0);
            let rest = frames(&mut app, None, &[0, 10, 20, 200, 400]);
            assert_eq!(rest[4], (vec![0., 1., 2., 3.], false), "reduced {reduced}");
            frames(&mut app, Some(Key::Space), &[10, 20, 30, 200]);

            // One row down. The picked row is in its new place on the first frame, focus ring and all.
            let down = frames(&mut app, Some(Key::Down), &[10, 40, 80, 120, 240]);
            for (seen, _) in &down {
                assert_eq!((seen[0], seen[2], seen[3]), (1., 2., 3.), "reduced {reduced}: {down:?}");
            }
            let passed: Vec<_> = down.iter().map(|(seen, _)| seen[1]).collect();
            if reduced {
                assert_eq!(passed, [0.; 5]);
                assert!(down.iter().all(|(_, more)| !more), "{down:?}");
            } else {
                // The passed row starts from its old place and is home when the motion ends.
                assert!(passed[0] > 0.5 && passed[0] < 1., "{passed:?}");
                assert!(passed.windows(2).all(|pair| pair[1] <= pair[0]), "{passed:?}");
                assert!(passed[2] > 0., "still moving at 80 ms: {passed:?}");
                assert_eq!(passed[3..], [0., 0.], "home at 120 ms: {passed:?}");
                assert!(!down[4].1, "no frame is asked for at rest");
            }

            // To the end. However far the picked row goes, each row it passes moves one row.
            let end = frames(&mut app, Some(Key::End), &[10, 80, 130, 250]);
            for (seen, _) in &end {
                assert_eq!((seen[0], seen[1]), (3., 0.), "reduced {reduced}: {end:?}");
            }
            assert_eq!(end[2].0, [3., 0., 1., 2.], "reduced {reduced}: every row is home after the motion");
            assert_eq!(end[0].0 == end[2].0, reduced, "{end:?}");
            assert!(!end[3].1);

            // Taking the move changes the caller's order to the one already shown: nothing moves.
            let taken = frames(&mut app, Some(Key::Enter), &[10, 20, 60]);
            assert_eq!(app.order, [1, 2, 3, 0]);
            assert!(taken.iter().all(|(seen, _)| *seen == [3., 0., 1., 2.]), "reduced {reduced}: {taken:?}");

            // A row taken away or put back changes places without a change of order: no row slides.
            app.order.retain(|&id| id != 1);
            let gone = frames(&mut app, None, &[10, 40]);
            assert_eq!(gone[0], (vec![2., 0., 1.], false), "reduced {reduced}");
            app.order.insert(0, 1);
            let back = frames(&mut app, None, &[10, 40]);
            assert_eq!(back[0], (vec![3., 0., 1., 2.], false), "reduced {reduced}");
            // A row that leaves as another comes keeps the count, and is no change of order either.
            app.order = vec![4, 1, 3, 0];
            let swapped = frames(&mut app, None, &[10, 40]);
            assert_eq!(swapped[0], (vec![3., 1., 2.], false), "reduced {reduced}");
            app.order = vec![1, 2, 3, 0];
            let restored = frames(&mut app, None, &[10, 40]);
            assert_eq!(restored[0], (vec![3., 0., 1., 2.], false), "reduced {reduced}");
            // A press on another key while rows are on their way turns them around from where they are.
            if !reduced {
                frames(&mut app, Some(Key::Space), &[10, 200]);
                let up = frames(&mut app, Some(Key::Up), &[10, 40]);
                let back = frames(&mut app, Some(Key::Down), &[10, 40, 130, 250]);
                assert!(up[1].0[3] > 2. && up[1].0[3] < 3., "{up:?}");
                assert!(back[0].0[3] > 2. && back[0].0[3] < up[1].0[3], "{up:?} {back:?}");
                assert_eq!(back[2], (vec![3., 0., 1., 2.], false), "{back:?}");
                assert!(!back[3].1);
            }
        }
    }

    #[test]
    fn a_row_that_a_move_brings_into_view_slides_one_row_too() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        for reduced in [false, true] {
            let theme = SegalTheme::lilac().with_reduced_motion(reduced);
            let mut app = Movable { theme, list: ItemList::default(), names: &MANY, order: (0..MANY.len()).collect() };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(320.0, 320.0, 1.0).expect("offscreen");
            let mut ms = 0;
            let mut frame = |app: &mut Movable, ctx: &mut Context, key: Option<Key>, after: u64| {
                ms += after;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                if let Some(key) = key {
                    ctx.input.push_key(key);
                }
                ctx.frame(&mut target, app).repaint
            };
            app.list.focus_row(0);
            for after in [0, 10, 200, 400] {
                frame(&mut app, &mut ctx, None, after);
            }
            // The list starts at its top: the last rows are outside the view.
            assert_eq!(slot(&ctx, MANY[0]), Some(0.), "reduced {reduced}");
            assert_eq!((slot(&ctx, MANY[18]), slot(&ctx, MANY[19])), (None, None), "reduced {reduced}");
            for after in [10, 20, 200] {
                frame(&mut app, &mut ctx, (after == 10).then_some(Key::Space), after);
            }

            // The first row goes to the end. The view follows it there, and the rows it passed
            // come into view with it.
            let mut seen = Vec::new();
            for after in [10, 40, 40, 60, 60, 200] {
                let more = frame(&mut app, &mut ctx, (after == 10).then_some(Key::End), after);
                seen.push((slot(&ctx, MANY[0]).unwrap(), slot(&ctx, MANY[18]).unwrap(), slot(&ctx, MANY[19]).unwrap(), more));
            }
            let home = seen[5];
            let above = |row: f64, rows: f64| (home.0 - row - rows).abs() < 1e-6;
            assert!(above(home.2, 1.) && above(home.1, 2.), "the passed rows end above the moved row: {seen:?}");
            assert!(!home.3, "reduced {reduced}: at rest");
            // The moved row is in its place from the first frame.
            assert!(seen.iter().all(|step| step.0 == home.0), "reduced {reduced}: {seen:?}");
            if reduced {
                assert!(seen.iter().all(|step| (step.1, step.2) == (home.1, home.2)), "{seen:?}");
            } else {
                // Rows that were outside the view have one row to go, like the others.
                for row in [|step: &(f64, f64, f64, bool)| step.1, |step: &(f64, f64, f64, bool)| step.2] {
                    let to = row(&home);
                    assert!(row(&seen[0]) > to + 0.5 && row(&seen[0]) < to + 1., "{seen:?}");
                    assert!(seen.windows(2).all(|pair| row(&pair[1]) <= row(&pair[0])), "{seen:?}");
                    assert!(row(&seen[1]) > to, "still moving at 50 ms: {seen:?}");
                    assert_eq!(row(&seen[4]), to, "home after the motion: {seen:?}");
                }
            }
        }
    }

    #[test]
    fn the_grip_moves_the_picked_row_in_either_direction() {
        let theme = SegalTheme::lilac().with_reduced_motion(true);
        let mut app = Movable { theme, list: ItemList::default(), names: &MOVABLE, order: vec![0, 1, 2, 3] };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(320., 320., 1.).unwrap();
        let mut frame = |ctx: &mut Context, app: &mut Movable| {
            ctx.frame(&mut target, app);
        };
        app.list.focus_row(1);
        for _ in 0..3 {
            frame(&mut ctx, &mut app);
        }
        for (to, expected) in [(2, [0, 2, 1, 3]), (1, [0, 1, 2, 3])] {
            ctx.input.push_key(Key::Space);
            frame(&mut ctx, &mut app);
            frame(&mut ctx, &mut app);
            assert!(app.list.moving.is_some());
            let tree = ctx.accessibility();
            let (_, name) = tree.nodes.iter().find(|(_, n)| {
                n.role() == Role::Button && n.label().is_some_and(|l| l.contains(MOVABLE[1]))
            }).unwrap();
            let rect = name.bounds().unwrap();
            let grip = (rect.x1 as f32 - DETAIL_HEIGHT / 2., rect.y0 as f32 + ROW_INSET_Y + TITLE_HEIGHT + DETAIL_HEIGHT / 2.);
            ctx.input.pointer = Some(grip);
            frame(&mut ctx, &mut app);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            frame(&mut ctx, &mut app);
            ctx.input.pressed = false;
            ctx.input.pointer = Some((60., row_height(1.) * (to as f32 + 0.5)));
            frame(&mut ctx, &mut app);
            assert_ne!(app.order, expected);
            (ctx.input.down, ctx.input.released) = (false, true);
            frame(&mut ctx, &mut app);
            ctx.input.released = false;
            assert_eq!(app.order, expected);
            assert!(app.list.moving.is_none());
            frame(&mut ctx, &mut app);
        }
    }

    #[test]
    fn a_dropped_row_is_placed_at_once_and_the_rows_between_slide_one_row() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        for reduced in [false, true] {
            let theme = SegalTheme::lilac().with_reduced_motion(reduced);
            let mut app = Movable { theme, list: ItemList::default(), names: &MOVABLE, order: vec![0, 1, 2, 3] };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(320.0, 320.0, 1.0).expect("offscreen");
            let mut ms = 0;
            let mut frame = |app: &mut Movable, ctx: &mut Context, after: u64| {
                ms += after;
                ctx.input.time = Some(start + Duration::from_millis(ms));
                let output = ctx.frame(&mut target, app);
                (slots(ctx), output.repaint)
            };
            let height = row_height(1.);
            for after in [0, 10, 200, 400] {
                frame(&mut app, &mut ctx, after);
            }
            // Press the first row's name, carry it over the last row and let go there.
            ctx.input.pointer = Some((60., height * 0.5));
            frame(&mut app, &mut ctx, 10);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            frame(&mut app, &mut ctx, 10);
            ctx.input.pressed = false;
            for step in 1..=5 {
                ctx.input.pointer = Some((60., height * (0.5 + 0.6 * step as f32)));
                frame(&mut app, &mut ctx, 10);
            }
            assert_eq!(app.order, [0, 1, 2, 3], "nothing moves before the drop");
            (ctx.input.down, ctx.input.released) = (false, true);
            frame(&mut app, &mut ctx, 10);
            ctx.input.released = false;
            assert_eq!(app.order, [1, 2, 3, 0], "reduced {reduced}");

            let first = frame(&mut app, &mut ctx, 10);
            let later = frame(&mut app, &mut ctx, 30);
            // CPUI counts at most a fifteenth of a second for one frame.
            frame(&mut app, &mut ctx, 50);
            let home = frame(&mut app, &mut ctx, 50);
            // The dropped row is under the pointer, where it was let go, on the first frame.
            for (seen, _) in [&first, &later, &home] {
                assert_eq!(seen[0], 3., "reduced {reduced}: {first:?} {later:?} {home:?}");
            }
            assert_eq!(home.0, [3., 0., 1., 2.], "reduced {reduced}");
            if reduced {
                assert_eq!(first.0, home.0);
            } else {
                // Each row between the two places has one row to go, and is on its way together.
                for row in 1..=3 {
                    let to = home.0[row];
                    assert!(first.0[row] > later.0[row] && later.0[row] > to && first.0[row] < to + 1., "{first:?} {later:?}");
                }
            }
            ctx.input.pointer = None;
            frame(&mut app, &mut ctx, 200);
            assert!(!frame(&mut app, &mut ctx, 200).1, "reduced {reduced}: at rest");
        }
    }

    #[test]
    fn bulk_reorder_settles_within_normal_duration_and_respects_reorder_effect() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let theme = SegalTheme::lilac();
        // 1. Bulk reorder (reversing 20 rows): finishes within normal motion (~200 ms)
        //    rather than multiplying duration by 19 rows (> 2 seconds).
        let mut app = Movable { theme, list: ItemList::default(), names: &MANY, order: (0..MANY.len()).collect() };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(320.0, 320.0, 1.0).expect("offscreen");
        let mut ms = 0;
        let mut step = |ctx: &mut Context, app: &mut Movable, delta_ms: u64| {
            ms += delta_ms;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            ctx.frame(&mut target, app)
        };
        for d in [0, 16, 16, 200] {
            step(&mut ctx, &mut app, d);
        }
        app.order.reverse();
        let mut repaints = false;
        for _ in 0..5 {
            repaints |= step(&mut ctx, &mut app, 45).repaint;
        }
        assert!(repaints, "bulk reorder animates");
        // After ~225 ms total, all rows have settled and no more frames are requested.
        let settled = step(&mut ctx, &mut app, 45);
        assert!(!settled.repaint, "20-row bulk reorder must settle within normal duration");

        // 2. Disabling MotionEffect::Reorder snaps immediately even when Feedback motion is on.
        let mut ctx_no_reorder =
            Context::new(theme.to_cpui_theme().with_motion_effect(cpui::MotionEffect::Reorder, false));
        ctx_no_reorder.set_window_focused(true);
        let mut app2 = Movable { theme, list: ItemList::default(), names: &MOVABLE, order: vec![0, 1, 2, 3] };
        for d in [0, 16, 16, 200] {
            step(&mut ctx_no_reorder, &mut app2, d);
        }
        app2.order = vec![3, 2, 1, 0];
        let after = step(&mut ctx_no_reorder, &mut app2, 16);
        assert_eq!(slots(&ctx_no_reorder), [3., 2., 1., 0.], "snaps immediately without reorder motion");
        assert!(!after.repaint);
    }
}

/// Keep the route and title inside one selection and keyboard target.
pub fn list_detail(p: &mut Painter<'_>, font: Font, words: &str, y: f32, color: Color) {
    let inset = 24.;
    let room = (p.size().0 - inset - 8.).max(0.);
    let shown = crate::compact_text::middle_ellipsis(words, room, |text| p.measure(font, text));
    p.text(font, (inset, y + 3.), &shown, color);
}
