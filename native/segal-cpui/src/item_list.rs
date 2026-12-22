//! Fixed-height item lists and pinned status actions. Place the list and card
//! as siblings in a bounded column. Only the list consumes spare height.
//! See `cargo run --example items` for the confirmation and persistence boundary.
use crate::node_card::{INACTIVE_OPACITY, STATUS_ACTIVE_GREEN};
use crate::{SegalTheme, SwitchOptions, danger_theme, scaled_switch};
use cpui::{Color, Font, IconName, Key, Painter, Rect, Sizing, Ui, accesskit::Role};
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
const MARK_SIZE: f32 = 9.;
const MARK_GAP: f32 = 7.;

fn row_height(scale: f32) -> f32 {
    (TITLE_HEIGHT + DETAIL_HEIGHT) * scale + 2. * ROW_INSET_Y
}

/// Width in logical pixels at 100% scaling, given the available application width.
pub fn item_sidebar_width(width: f32) -> f32 {
    if width < 680. {
        70.
    } else if width < 960. {
        230.
    } else {
        270.
    }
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

/// What a row's leading mark says about its item. A ring says how far the item runs, and the
/// three rings differ only in color. An exclamation mark says that the item needs a look. Both
/// shapes are the node card's. Every mark fills the same box, and none of them moves. The words
/// stay in the row's accessible name and tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemMark {
    /// A pale ring: the item is off.
    Off,
    /// A ring in the warning color: the item is on and none of it runs.
    Stopped,
    /// A ring in the active color: the item is on and running.
    Running,
    /// An exclamation mark in the warning color. The tooltip and the accessible name say why.
    Attention,
    /// An exclamation mark in the failed color: the item's state is not known.
    Unknown,
}

/// How one row shows its state. The mark keeps its place whether or not a second line is
/// drawn. A row with a mark draws a second line only for the note. It keeps its other words in
/// the tooltip and the accessible name: the detail, the reason of a switch that cannot be used
/// and the notice of a pending request. Without a mark the row keeps no room for one, and
/// writes a pending request on its second line.
#[derive(Debug, Clone, Copy, Default)]
pub struct ItemFace<'a> {
    pub mark: Option<ItemMark>,
    pub note: Option<&'a str>,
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
    compact: bool,
    moving: Option<(Id, usize)>,
    locked: bool,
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
            compact: false,
            moving: None,
            locked: false,
        }
    }
}

struct RowMenu<Id> {
    id: Id,
    at: (f32, f32),
    focus: Option<usize>,
}

enum MenuResult<A> {
    Open,
    Dismiss,
    Return,
    Reorder,
    Choose(A),
}

impl<Id: Hash + Copy> RowMenu<Id> {
    fn show<A: Copy>(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        labels: ItemLabels<'_>,
        commands: &[ItemCommand<'_, A>],
    ) -> MenuResult<A> {
        if ui.take_key(Key::Escape) {
            return MenuResult::Return;
        }
        let (w, h) = ui.window_size();
        let width = (210. * scale(theme)).min(w - 12.).max(1.);
        let mut controls = ui.theme();
        controls.control_height_sm = controls.control_height_sm.min(44.);
        controls.font_size_sm = controls.font_size_sm.min(20.);
        let count = commands.len() + 1;
        let height = (controls.control_height_sm * count as f32 + 12.).min(h - 12.).max(1.);
        let x = self.at.0.clamp(0., (w - width - 6.).max(0.));
        let y = self.at.1.clamp(0., (h - height - 6.).max(0.));
        let rect = Rect::new(x, y, width, height);
        if (ui.input().pressed || ui.input().secondary)
            && self.focus.is_none()
            && ui.input().pointer.is_some_and(|(px, py)| !rect.contains(px, py))
        {
            return MenuResult::Dismiss;
        }
        let mut result = MenuResult::Open;
        ui.key(("row-actions", self.id), |ui| {
            ui.with_theme(controls, |ui| {
                ui.overlay(cpui::Place::At(x, y))
                    .w(width)
                    .h(height)
                    .bg(theme.palette.dialog)
                    .rounded(8.)
                    .p(6.)
                    .children(|ui| {
                        ui.scroll().fill().children(|ui| {
                            ui.column().w_fill().gap(0.).children(|ui| {
                                let mut rows = Vec::with_capacity(count);
                                for i in 0..count {
                                    let label = if i == 0 { labels.reorder } else { commands[i - 1].label };
                                    let mut style = ui.theme();
                                    if i != 0 && commands[i - 1].destructive {
                                        style.foreground = theme.palette.state_failed;
                                    }
                                    let response = ui.with_theme(style, |ui| {
                                        ui.button(label).small().ghost().w_fill().aria_role(Role::MenuItem).response()
                                    });
                                    if response.clicked() {
                                        result = if i == 0 {
                                            MenuResult::Reorder
                                        } else {
                                            MenuResult::Choose(commands[i - 1].action)
                                        };
                                    }
                                    rows.push(response);
                                }
                                if let Some(i) = rows.iter().position(|r| r.focused()) {
                                    if ui.take_key(Key::Up) {
                                        self.focus = Some((i + count - 1) % count);
                                    } else if ui.take_key(Key::Down) {
                                        self.focus = Some((i + 1) % count);
                                    } else if ui.take_key(Key::Home) {
                                        self.focus = Some(0);
                                    } else if ui.take_key(Key::End) {
                                        self.focus = Some(count - 1);
                                    }
                                } else if self.focus.is_none() && rows.iter().any(|r| r.lost_focus()) {
                                    result = MenuResult::Dismiss;
                                }
                                if let Some(i) = self.focus.take() {
                                    ui.focus(&rows[i.min(count - 1)]);
                                }
                            });
                        });
                    });
            })
        });
        result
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

    /// Reveal and focus a row after an external dialog or navigation.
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
            ItemFace { mark: None, note: explain.then_some(row.detail) }
        };
        self.show_with_faces(ui, theme, rows, selected, compact, labels, face)
    }

    /// Give each source row a face: a leading mark for its state and a note for its second
    /// line. Beside a mark, the note is all the second line shows. The whole detail stays in
    /// the accessible name and the tooltip, with the reason of a switch that cannot be used and
    /// the notice of a pending request.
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
        let index = |id| rows.iter().position(|r| r.id == id);
        let changed = self.compact != compact;
        self.compact = compact;
        if compact {
            self.popup = None;
            self.moving = None;
            let open = ui
                .button("")
                .ghost()
                .icon(IconName::List)
                .icon_only()
                .aria_label(labels.open)
                .tooltip(labels.open)
                .response();
            if changed && self.focus.is_some() {
                ui.focus(&open);
            }
            if !changed && !open.focused() && !open.clicked() {
                self.focus = None;
            }
            if open.clicked() && self.focus.is_none() {
                self.request = selected.or_else(|| rows.first().map(|r| r.id)).map(|id| (id, Part::Name));
            }
            return open.clicked().then_some(ItemEvent::Open);
        }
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
                    picked: picked || dragging,
                    disabled,
                    visible,
                    busy,
                    mark,
                };
                let (name, switch, menu) = view.controls(ui, theme, labels, i, rows.len());
                if switch.changed() && !disabled {
                    self.pending.push(id);
                    event = Some(ItemEvent::Toggle { id, on: !row.on });
                }
                for (part, resp) in [(Part::Name, &name), (Part::Switch, &switch)]
                    .into_iter()
                    .chain(menu.as_ref().map(|m| (Part::Menu, m)))
                {
                    if self.request == Some((id, part)) {
                        ui.focus(if part == Part::Switch && disabled { &name } else { resp });
                        self.request = None;
                        reveal = Some(i);
                    }
                    if resp.focused() {
                        self.focus = Some((id, part));
                    }
                }
                if self.context && moving.is_none() && !busy {
                    let shortcut = (name.focused() || switch.focused())
                        && ui.input().preedit.is_empty()
                        && ui.input().shift
                        && ui.take_key(Key::F10);
                    if shortcut || name.secondary_clicked() || switch.secondary_clicked() {
                        let r = name.rect();
                        let at =
                            if shortcut { (r.x + 12., r.y + r.h) } else { ui.input().pointer.unwrap_or((r.x, r.y)) };
                        self.popup = Some(RowMenu { id, at, focus: Some(0) });
                        ui.request_repaint();
                    }
                }
                if let Some(menu) = menu {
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
                if self.popup.is_some() {
                    return;
                }
                if moving.is_none() {
                    if ui.drag_source(&name, || Drag(id, name.id())) {
                        self.drag = Some(name.id());
                    }
                    let mut target = ui.drop_target::<Drag<Id>>(&name);
                    if let Some(Drag(from, key)) = target.drop()
                        && self.drag == Some(key)
                        && from != id
                        && index(from).is_some()
                    {
                        event = Some(ItemEvent::Move { id: from, to: i });
                        self.focus_row(from);
                    }
                    if name.clicked() {
                        event = Some(ItemEvent::Select(id));
                    }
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
                MenuResult::Open => self.popup = Some(popup),
                MenuResult::Dismiss => {}
                MenuResult::Return => self.focus_row(id),
                MenuResult::Reorder => {
                    self.moving = Some((id, i));
                    self.focus_row(id);
                }
                MenuResult::Choose(action) => {
                    self.focus_row(id);
                    event = Some(ItemEvent::Command { id, action });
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
    context: bool,
    row: ItemRow<'a, Id, Action>,
    active: bool,
    picked: bool,
    visible: Option<&'a str>,
    busy: bool,
    disabled: bool,
    mark: Option<ItemMark>,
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
        let Self { row, active, picked, disabled, context, visible, busy, mark } = self;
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
        ui.row()
            .w_fill()
            .h(height)
            .items_center()
            .gap(4. * scale)
            .pr(ROW_INSET_X - 8.) // CPUI 0.4.2 adds an 8 px gap after an unlabeled switch.
            .rounded(theme.radii.control)
            .when(selection > 0., |r| r.bg(theme.palette.selected.alpha(0.55 * selection)))
            .when(picked, |r| r.bg(theme.palette.surface_elevated).ring(2., theme.palette.focus))
            .hover(|r| r.bg(if active { theme.palette.selected } else { theme.palette.surface }))
            .focus_within(|r| r.bg(theme.palette.surface_elevated).ring(2., theme.palette.focus))
            .active(|r| r.bg(theme.palette.primary_active))
            .children(|ui| {
                let name = ui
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
                    .paint(|p| paint_name(p, theme, i, row.name, visible, picked, mark));
                if !ui.is_dragging() {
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
                    let mut value = row.on;
                    let switch = scaled_switch(
                        ui,
                        theme,
                        &mut value,
                        "",
                        SwitchOptions {
                            disabled,
                            name: Some(row.name),
                            description: Some(row.toggle_disabled_reason.unwrap_or(detail)),
                            at_row_end: true,
                        },
                    );
                    let menu = (!context).then(|| {
                        ui.button("")
                            .small()
                            .ghost()
                            .icon(IconName::More)
                            .icon_only()
                            .aria_label(format!("{} {}", labels.menu, row.name))
                            .tooltip(labels.menu)
                            .response()
                    });

                    (switch, menu)
                };
                let (switch, menu) = buttons(ui);
                (name, switch, menu)
            })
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
    fit_title(p, s, name, position, false)
}

/// The title of a row that leads with an [`ItemMark`], which takes its width from the name.
pub fn marked_item_title(p: &Painter<'_>, s: f32, name: &str, position: &str) -> String {
    fit_title(p, s, name, position, true)
}

fn fit_title(p: &Painter<'_>, s: f32, name: &str, position: &str, marked: bool) -> String {
    let title = Font::ui(14. * s);
    crate::middle_ellipsis(name, name_width(p, s, position, marked), |v| p.measure(title, v))
}

// Where the two lines start. A mark and its gap grow with the text.
fn text_start(s: f32, marked: bool) -> f32 {
    ROW_INSET_X + if marked { (MARK_SIZE + MARK_GAP) * s } else { 0. }
}

fn name_width(p: &Painter<'_>, s: f32, position: &str, marked: bool) -> f32 {
    let reserve = if position.is_empty() { 0. } else { p.measure(Font::ui(12. * s), position).max(16. * s) + 4. * s };
    (p.size().0 - text_start(s, marked) - reserve).max(0.)
}

fn paint_name(
    p: &mut Painter<'_>,
    theme: &SegalTheme,
    i: usize,
    name: &str,
    detail: Option<&str>,
    picked: bool,
    mark: Option<ItemMark>,
) {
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
    let marked = mark.is_some();
    if let Some(mark) = mark {
        // The mark stays at the row's middle with one line or two, on whole pixels.
        paint_mark(p, theme, mark, (ROW_INSET_X, ((h - MARK_SIZE * s) / 2.).round()), s);
    }
    // Paint the leading inset inside the canvas to keep the full name target.
    let x = text_start(s, marked);
    let y = if detail.is_some() { ROW_INSET_Y } else { (h - TITLE_HEIGHT * s) / 2. };
    p.text(title, (x, y), fit_title(p, s, name, &position, marked), c.text);
    if let Some(text) = detail {
        let line = crate::sentence_prefix(text, name_width(p, s, &position, marked), |v| p.measure(small, v));
        p.text(small, (x, second), line, c.secondary_text);
    }
}

/// Draw a mark in its box at `at`.
fn paint_mark(p: &mut Painter<'_>, theme: &SegalTheme, mark: ItemMark, at: (f32, f32), s: f32) {
    let c = theme.palette;
    let size = MARK_SIZE * s;
    let (x, y) = at;
    let (ring, color) = match mark {
        ItemMark::Off => (true, c.secondary_text.alpha(INACTIVE_OPACITY)),
        ItemMark::Stopped => (true, c.state_warning),
        ItemMark::Running => (true, STATUS_ACTIVE_GREEN),
        ItemMark::Attention => (false, c.state_warning),
        ItemMark::Unknown => (false, c.state_failed),
    };
    if ring {
        let line = 1.5 * s;
        p.circle((x + size / 2., y + size / 2.), (size - line) / 2., line, color);
    } else {
        let width = (3. * s).round();
        let left = x + ((size - width) / 2.).round();
        p.rect(Rect::new(left, y, width, 5. * s), color);
        p.rect(Rect::new(left, y + size - width, width, width), color);
    }
}

/// One labeled fact, or the fallback for an empty or unknown snapshot.
#[derive(Clone, Copy)]
pub struct StatusLine<'a, Icon> {
    pub icon: Icon,
    pub text: &'a str,
}

/// The caller provides up to four facts in priority order. With no facts,
/// supply an explicit empty or unknown message in `fallback`. For recovery
/// use `alert`, an explanation and a replacement action.
pub struct StatusCard<'a, Id, Icon = IconName> {
    pub title: &'a str,
    pub lines: &'a [StatusLine<'a, Icon>],
    pub fallback: StatusLine<'a, Icon>,
    pub alert: bool,
    pub action: Id,
    pub label: &'a str,
    pub action_icon: IconName,
    pub destructive: bool,
}

impl<Id: Copy, Icon: Copy> StatusCard<'_, Id, Icon> {
    /// Returns the action ID only on activation. Keep this outside the scroll area.
    /// Give each card a stable parent with `ui.key` if siblings change or repeat.
    pub fn show(
        &self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        compact: bool,
        mut draw_icon: impl FnMut(&mut Painter<'_>, Icon, Rect, Color),
    ) -> Option<Id> {
        let s = scale(theme);
        let c = theme.palette;
        ui.column()
            .w_fill()
            .p(if compact { 5. } else { 10. } * s)
            .gap(6. * s)
            .bg(c.surface)
            .border(1., if self.alert { c.state_failed } else { c.border })
            .rounded(theme.radii.group)
            .children(|ui| {
                if !compact {
                    ui.text(self.title).font_semibold().aria_role(Role::Heading).w_fill();
                }
                let lines = if self.lines.is_empty() { std::slice::from_ref(&self.fallback) } else { self.lines };
                for line in lines.iter().take(4) {
                    ui.row().w_fill().items_center().justify_center().gap(6. * s).children(|ui| {
                        let mut icon = ui.canvas(20. * s, 20. * s);
                        let hint = format!("{}\n{}", self.title, line.text);
                        if compact {
                            icon = icon
                                .focusable()
                                .aria_role(Role::Image)
                                .aria_label(line.text)
                                .aria_description(self.title);
                        }
                        let r = icon
                            .paint(|p| draw_icon(p, line.icon, Rect::new(s, s, 18. * s, 18. * s), c.secondary_text));
                        if compact {
                            ui.tooltip(&r, &hint);
                        } else {
                            ui.text(line.text).w_fill().text_size(13. * s).text_color(c.secondary_text);
                        }
                    });
                }
                let mut t = ui.theme();
                t.control_height = 44. * s;
                if self.destructive {
                    t = danger_theme(&t, theme);
                }
                ui.key("segal.status.action", |ui| {
                    ui.with_theme(t, |ui| {
                        let button = ui
                            .button(if compact { "" } else { self.label })
                            .icon(self.action_icon)
                            .aria_label(self.label)
                            .when(self.destructive, |b| b.outline())
                            .when(compact, |b| b.tooltip(self.label))
                            .w_fill();
                        button.clicked().then_some(self.action)
                    })
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use cpui::accesskit::Rect as Bounds;
    use cpui::{App, Context, Offscreen};

    use super::*;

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
    /// and stays off. The second has the plain background, and its face is the one under test.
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
            let face = ItemFace { mark: Some(mark), note: None };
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
            let off = ItemFace { mark: Some(ItemMark::Off), note: None };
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

    /// What is drawn in the second row before its name, and where the name starts. The first
    /// is each pixel that is not the background, as (x, y, color) from the corner of the
    /// mark's box: 9 px a side at 100%, 12 px in from the row's left, at the row's middle. The
    /// second is the first column with ink past the box, counted from the row's left.
    fn lead(ctx: &Context, target: &Offscreen, scale: u32) -> (Vec<(i32, i32, u32)>, Option<u32>) {
        let name = seen(ctx).1[1].1;
        let shot = target.snapshot();
        let pixel = |x: u32, y: u32| shot.pixels[(y * shot.width + x) as usize] & 0x00ff_ffff;
        let (left, top, bottom) = (name.x0 as u32, name.y0 as u32, name.y1 as u32);
        let background = pixel(left + 1, top + 1);
        let box_top = ((name.y0 + name.y1) / 2.0 - 4.5 * f64::from(scale)).round() as i32;
        // Two more columns than the box, so that a mark too wide is seen.
        let past = left + 12 + 9 * scale + 2;
        let mut ink = Vec::new();
        for y in top..bottom {
            for x in left..past {
                let color = pixel(x, y);
                if color != background {
                    ink.push((x as i32 - left as i32 - 12, y as i32 - box_top, color));
                }
            }
        }
        let text = (past..name.x1 as u32).find(|&x| (top..bottom).any(|y| pixel(x, y) != background));
        (ink, text.map(|x| x - left))
    }

    /// Where the ink of the second row's name begins, as (column, line) from the row's corner.
    /// It looks past `from` columns, the room of a mark.
    fn name_ink(ctx: &Context, target: &Offscreen, from: u32) -> (u32, u32) {
        name_ink_of(ctx, target, 1, from)
    }

    fn name_ink_of(ctx: &Context, target: &Offscreen, row: usize, from: u32) -> (u32, u32) {
        let name = seen(ctx).1[row].1;
        let shot = target.snapshot();
        let pixel = |x: u32, y: u32| shot.pixels[(y * shot.width + x) as usize] & 0x00ff_ffff;
        let (left, right, top, bottom) = (name.x0 as u32, name.x1 as u32, name.y0 as u32, name.y1 as u32);
        // The row's own fill, inside its inset and clear of the rounded corners of a selected row.
        let background = pixel(left + 6, (top + bottom) / 2);
        let inked = |x: u32, y: u32| pixel(x, y) != background;
        let column = (left + from..right).find(|&x| (top..bottom).any(|y| inked(x, y))).expect("the row has a name");
        let line = (top..bottom).find(|&y| (left + from..right).any(|x| inked(x, y))).expect("the row has a name");
        (column - left, line - top)
    }

    /// Whether two colors are a rounding step apart at most.
    fn near(a: u32, b: u32) -> bool {
        (0..3).all(|n| ((a >> (8 * n)) & 0xff).abs_diff((b >> (8 * n)) & 0xff) <= 2)
    }

    #[test]
    fn every_mark_fills_one_box_and_a_second_line_moves_neither_it_nor_the_row() {
        let green = rgb(STATUS_ACTIVE_GREEN);
        for (step, scale) in [1u32, 2].into_iter().enumerate() {
            let theme = SegalTheme::dark_studio().with_ui_scaling(100 * i64::from(scale)).with_reduced_motion(true);
            let (amber, red) = (rgb(theme.palette.state_warning), rgb(theme.palette.state_failed));
            // Each mark with whether it is a ring and its color. The pale ring is a blend.
            let marks = [
                (ItemMark::Off, true, None),
                (ItemMark::Stopped, true, Some(amber)),
                (ItemMark::Running, true, Some(green)),
                (ItemMark::Attention, false, Some(amber)),
                (ItemMark::Unknown, false, Some(red)),
            ];
            // The extent of each shape in the box as (left, top, right, bottom). The exclamation
            // mark has its edges on whole pixels, so the pixels it covers are counted too.
            let ring_extent = [(0, 0, 8, 8), (0, 0, 17, 17)][step];
            let (bang_extent, bang_covered) = [((3, 0, 5, 8), 24), ((6, 0, 11, 17), 96)][step];
            let mut app = Marked::new(theme, ItemMark::Off);
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
            let mut place = None;
            let mut shapes = Vec::new();
            let mut starts = Vec::new();
            for (mark, ring, color) in marks {
                let mut drawn = Vec::new();
                let mut lines = Vec::new();
                for note in [None, Some("理由")] {
                    app.face = ItemFace { mark: Some(mark), note };
                    for _ in 0..3 {
                        let _ = ctx.frame(&mut target, &mut app);
                    }
                    let (ink, text) = lead(&ctx, &target, scale);
                    let side = |pick: fn(&(i32, i32, u32)) -> i32| ink.iter().map(pick);
                    let found = (
                        side(|p| p.0).min().unwrap_or(-1),
                        side(|p| p.1).min().unwrap_or(-1),
                        side(|p| p.0).max().unwrap_or(-1),
                        side(|p| p.1).max().unwrap_or(-1),
                    );
                    assert_eq!(found, if ring { ring_extent } else { bang_extent }, "{mark:?} at {scale}x: {ink:?}");
                    // The color tells the three rings apart, and the two exclamation marks. A
                    // ring has its own color where its line covers a whole pixel.
                    for known in [amber, green, red] {
                        let has = ink.iter().any(|&(.., drawn)| near(drawn, known));
                        assert_eq!(has, color == Some(known), "{mark:?} at {scale}x: {ink:?}");
                    }
                    if !ring {
                        assert_eq!(ink.len(), bang_covered, "{mark:?} at {scale}x: {ink:?}");
                        assert!(ink.iter().all(|&(.., drawn)| Some(drawn) == color), "{mark:?}: {ink:?}");
                    }
                    // The name starts past the box, at the same column whatever the mark. A second
                    // line has its own first letter, so the name is measured alone.
                    if note.is_none() {
                        starts.push(text.expect("the row has a name"));
                    }
                    lines.push(name_ink(&ctx, &target, 12 + 11 * scale).1);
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
                let mut shape: Vec<_> = drawn.remove(0).into_iter().map(|(x, y, _)| (x, y)).collect();
                shape.sort_unstable();
                shapes.push(shape);
            }
            // A ring is the same ring in each of its colors: open in the middle, with a line of a
            // pixel and a half at 100%. Its soft edges take the line to two columns, and to four
            // at 200%.
            let middle = 4 * scale as i32;
            for (ring, (mark, ..)) in shapes[..3].iter().zip(marks) {
                assert!(!ring.contains(&(middle, middle)), "{mark:?} at {scale}x is not a ring");
                let line = (0..).find(|&x| !ring.contains(&(x, middle)));
                assert_eq!(line, Some([2, 4][step]), "{mark:?} at {scale}x");
                assert_ne!(ring, &shapes[3], "{mark:?} at {scale}x looks like an exclamation mark");
            }
            assert_eq!(shapes[3], shapes[4], "{scale}x");

            // A row without a mark keeps no room for one: its name starts at the row's inset.
            app.face = ItemFace::default();
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            let start = name_ink(&ctx, &target, 0).0;
            assert!(start >= 12, "{scale}x: {start}");
            // A mark and its gap take 16 px at 100% from the name, whatever the font's own margin.
            assert_eq!(starts, vec![start + 16 * scale; starts.len()], "{scale}x");
        }
    }

    #[test]
    fn a_marked_row_writes_only_its_note_and_a_row_without_a_mark_says_why_it_waits() {
        use std::time::{Duration, Instant};
        const DETAIL: &str = "収音中  2/2 ノードが動作中";
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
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
            let line = name_ink(&ctx, &target, 12 + 11).1;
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

        // Without marks, a row says on its second line why its switch cannot be used: a reason
        // on the second row, a request in flight on the first.
        let mut plain = |reason: Option<&'static str>, busy: bool| {
            let mut app = Rows::new(theme);
            (app.reason, app.busy) = (reason, busy);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut app);
            }
            // Look from the row's inset, past the rounded corners of the selected first row.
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
                    self.1 = vec![
                        item_title(p, scale, "abc", ""),
                        marked_item_title(p, scale, "abc", ""),
                        item_title(p, scale, LONG, ""),
                        marked_item_title(p, scale, LONG, ""),
                        marked_item_title(p, scale, LONG, "12 / 12"),
                    ];
                    let small = Font::ui(12. * scale);
                    self.2 = vec![
                        name_width(p, scale, "", false),
                        name_width(p, scale, "", true),
                        name_width(p, scale, "1", true),
                        name_width(p, scale, "12 / 12", true),
                        p.measure(small, "1"),
                        p.measure(small, "12 / 12"),
                    ];
                });
            }
        }
        let mut counts = Vec::new();
        for scale in [1., 2.] {
            let mut probe = Probe(scale, Vec::new(), Vec::new());
            let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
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
            // The mark and its gap take 16 px at 100%. A move keeps the position's width, or 16 px
            // for a short one, and a 4 px gap before it.
            let [plain, marked, short_move, long_move, short, long] = probe.2[..] else { panic!("{:?}", probe.2) };
            assert!(short < 16. * scale && long > 16. * scale, "{:?}", probe.2);
            let rooms = [148. * scale, 132. * scale, 112. * scale, 128. * scale - long];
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
    fn a_mark_is_drawn_in_the_frame_its_state_changes_and_none_of_them_moves() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        // Motion is on, so a mark that moved would ask for another frame.
        let theme = SegalTheme::dark_studio();
        let mut app = Marked::new(theme, ItemMark::Off);
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut target = Offscreen::new(320.0, 240.0, 1.0).expect("offscreen");
        // Whether the frame asks for another, and the whole picture.
        let mut frame = |app: &mut Marked, ms: u64| {
            ctx.input.time = Some(start + Duration::from_millis(ms));
            let repaint = ctx.frame(&mut target, app).repaint;
            (repaint, target.snapshot().pixels.clone())
        };
        for ms in [0, 10, 20] {
            frame(&mut app, ms);
        }
        let marks = [ItemMark::Stopped, ItemMark::Running, ItemMark::Attention, ItemMark::Unknown, ItemMark::Off];
        let mut pictures: Vec<Vec<u32>> = Vec::new();
        for (step, mark) in (1u64..).zip(marks) {
            app.face.mark = Some(mark);
            let (repaint, picture) = frame(&mut app, 1000 * step);
            assert!(!repaint, "{mark:?} asks for another frame");
            for later in [40, 120, 400] {
                assert!(frame(&mut app, 1000 * step + later).1 == picture, "{mark:?} is not drawn at once");
            }
            assert!(pictures.iter().all(|other| *other != picture), "{mark:?} looks like another mark");
            pictures.push(picture);
        }
    }

    #[test]
    fn locked_switches_are_disabled_and_the_rows_stay_as_they_were() {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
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
            seen(&ctx)
        };
        let far = Bounds { x0: 300.0, y0: 220.0, x1: 310.0, y1: 230.0 };
        let free = press(&mut app, far);
        assert!(free.0.iter().all(|(disabled, _)| !disabled));

        app.locked = true;
        let locked = press(&mut app, far);
        assert!(locked.0.iter().all(|(disabled, _)| *disabled), "{locked:?}");
        // Neither a second line nor the pending state appears, and nothing moves.
        assert_eq!(locked.1, free.1);
        assert_eq!(locked.0.iter().map(|s| s.1).collect::<Vec<_>>(), free.0.iter().map(|s| s.1).collect::<Vec<_>>());
        assert_eq!(press(&mut app, locked.0[0].1), locked);
        // The list asks for nothing: a caller that still took its events would change nothing either.
        assert_eq!((app.on, app.asked, app.changes), ([true, false], 0, 0));

        // Unlocked, the press that was ignored is not owed: the switch is free, and takes the next one.
        app.locked = false;
        assert_eq!(press(&mut app, far), free);
        press(&mut app, free.0[0].1);
        assert_eq!((app.on, app.asked, app.changes), ([false, false], 1, 1));
    }

    #[test]
    fn a_busy_row_or_a_reason_disables_only_its_own_switch_without_the_lock() {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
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
}
