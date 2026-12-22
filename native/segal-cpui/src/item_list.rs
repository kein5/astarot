//! Fixed-height item lists and pinned status actions. Place the list and card
//! as siblings in a bounded column. Only the list consumes spare height.
//! See `cargo run --example items` for the confirmation and persistence boundary.
use crate::{SegalTheme, SwitchOptions, danger_theme, scaled_switch};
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
            compact: false,
            moving: None,
            locked: false,
            ids: HashSet::new(),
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

    /// Choose which source rows need a visible second line. All details
    /// remain available to assistive technology and in the tooltip.
    #[allow(clippy::too_many_arguments)]
    pub fn show_with_details<Action: Copy>(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        rows: &[ItemRow<'_, Id, Action>],
        selected: Option<Id>,
        compact: bool,
        labels: ItemLabels<'_>,
        show_detail: impl Fn(usize) -> bool,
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
        // A row that changed places slides there from the old one, one row in the theme's motion,
        // fading in. The placed row does not: it and its focus ring are where it was put at once,
        // and the rows it passed show the move. Every row is asked for its place, in view or not,
        // so that a row the move brings into view comes from its old place too.
        let dragged = ui.drag_payload::<Drag<Id>>().and_then(|drag| (self.drag == Some(drag.1)).then_some(drag.0));
        let slides: Vec<f32> = (0..rows.len())
            .map(|i| {
                let id = rows[source(i)].id;
                let picked = moving.is_some_and(|(_, to)| to == i);
                if picked || dragged == Some(id) || placed == Some(id) || !reordered {
                    0.
                } else {
                    (ui.animate(("row-slot", id), i as f32) - i as f32) * height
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
                let explain = show_detail(source_index) || row.toggle_disabled_reason.is_some();
                let visible = if explain { Some(row.detail) } else { busy.then_some(labels.pending) };
                let view = RowView {
                    context: self.context,
                    row,
                    active,
                    picked: picked || dragging,
                    disabled,
                    visible,
                    busy,
                    slide: slides[i],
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
    /// How far below its place the row is drawn while it slides there.
    slide: f32,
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
        let Self { row, active, picked, disabled, context, visible, busy, slide } = self;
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
            // On its way the row crosses the one that was placed, so it starts unseen and
            // shows as it comes clear of that row.
            .when(slide != 0., |r| r.offset(0., slide).opacity(1. - (slide.abs() / height).min(1.)))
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
                    .paint(|p| paint_name(p, theme, i, row.name, visible, picked));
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

/// Pass an empty position outside a move. Only a move reserves grip space.
pub fn item_title(p: &Painter<'_>, s: f32, name: &str, position: &str) -> String {
    let title = Font::ui(14. * s);
    crate::middle_ellipsis(name, name_width(p, s, position), |v| p.measure(title, v))
}

fn name_width(p: &Painter<'_>, s: f32, position: &str) -> f32 {
    let reserve = if position.is_empty() { 0. } else { p.measure(Font::ui(12. * s), position).max(16. * s) + 4. * s };
    (p.size().0 - ROW_INSET_X - reserve).max(0.)
}

fn paint_name(p: &mut Painter<'_>, theme: &SegalTheme, i: usize, name: &str, detail: Option<&str>, picked: bool) {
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
    // Paint the leading inset inside the canvas to keep the full name target.
    let y = if detail.is_some() { ROW_INSET_Y } else { (h - TITLE_HEIGHT * s) / 2. };
    p.text(title, (ROW_INSET_X, y), item_title(p, s, name, &position), c.text);
    if let Some(text) = detail {
        let line = crate::sentence_prefix(text, name_width(p, s, &position), |v| p.measure(small, v));
        p.text(small, (ROW_INSET_X, second), line, c.secondary_text);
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
            let theme = SegalTheme::dark_studio().with_reduced_motion(reduced);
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
            let theme = SegalTheme::dark_studio().with_reduced_motion(reduced);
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
    fn a_dropped_row_is_placed_at_once_and_the_rows_between_slide_one_row() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        for reduced in [false, true] {
            let theme = SegalTheme::dark_studio().with_reduced_motion(reduced);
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
}
