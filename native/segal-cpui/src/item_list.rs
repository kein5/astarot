//! Fixed-height item lists and pinned status actions. Place the list and card
//! as siblings in a bounded column. Only the list consumes spare height.
//! See `cargo run --example items` for the confirmation and persistence boundary.
use crate::{SegalTheme, SwitchOptions, danger_theme, scaled_switch};
use cpui::{Color, Font, FontWeight, IconName, Key, Painter, Rect, Sizing, Ui, accesskit::Role};
use std::hash::Hash;

// The text floor and fixed switch track also apply below 100%.
fn scale(theme: &SegalTheme) -> f32 {
    (theme.ui_scaling_percent as f32 / 100.).max(1.)
}

fn row_height(scale: f32) -> f32 {
    scale * if scale >= 1.5 { 84. } else { 52. }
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
    viewport: Option<(f32, f32, f32)>,
    page: usize,
    drag: Option<cpui::Id>,
    pending: Vec<Id>,
    selected: Option<Id>,
    focus: Option<(Id, Part)>,
    request: Option<(Id, Part)>,
    compact: bool,
    moving: Option<(Id, usize)>,
}

impl<Id> Default for ItemList<Id> {
    fn default() -> Self {
        Self {
            viewport: None,
            page: 1,
            drag: None,
            pending: vec![],
            selected: None,
            focus: None,
            request: None,
            compact: false,
            moving: None,
        }
    }
}

struct Drag<Id>(Id, cpui::Id);

impl<Id: Copy + Eq + Hash + 'static> ItemList<Id> {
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
        let index = |id| rows.iter().position(|r| r.id == id);
        let changed = self.compact != compact;
        self.compact = compact;
        if compact {
            self.moving = None;
            let open =
                ui.button("").icon(IconName::List).icon_only().aria_label(labels.open).tooltip(labels.open).response();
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
                let row = rows[source(i)];
                let id = row.id;
                let active = selected == Some(id);
                let picked = moving.is_some_and(|(_, to)| to == i);
                let busy = row.busy || self.pending.contains(&id);
                let disabled = busy || row.toggle_disabled_reason.is_some();
                let detail = if busy && row.toggle_disabled_reason.is_none() { labels.pending } else { row.detail };
                let view = RowView { row: ItemRow { detail, ..row }, active, picked, disabled };
                let (name, switch, menu) = view.controls(ui, theme, labels, i, rows.len());
                if switch.changed() && !disabled {
                    self.pending.push(id);
                    event = Some(ItemEvent::Toggle { id, on: !row.on });
                }
                for (part, resp) in [(Part::Name, &name), (Part::Switch, &switch), (Part::Menu, &menu)] {
                    if self.request == Some((id, part)) {
                        ui.focus(if part == Part::Switch && disabled { &name } else { resp });
                        self.request = None;
                        reveal = Some(i);
                    }
                    if resp.focused() {
                        self.focus = Some((id, part));
                    }
                }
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
    row: ItemRow<'a, Id, Action>,
    active: bool,
    picked: bool,
    disabled: bool,
}

impl<Id: Copy, Action: Copy> RowView<'_, Id, Action> {
    fn controls(
        self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        labels: ItemLabels<'_>,
        i: usize,
        count: usize,
    ) -> (cpui::Response, cpui::Response, cpui::Response) {
        let Self { row, active, picked, disabled } = self;
        let detail = row.detail;
        let reason = row.toggle_disabled_reason.filter(|&text| text != detail);
        let mut full = format!("{} / {}  {}  {}", i + 1, count, row.name, detail);
        for state in [reason, active.then_some(labels.selected), picked.then_some(labels.moving)].into_iter().flatten()
        {
            full.push_str("  ");
            full.push_str(state);
        }
        let scale = scale(theme);
        let height = row_height(scale);
        let split = scale >= 1.5;
        (if split { ui.column() } else { ui.row() })
            .w_fill()
            .h(height)
            .items_center()
            .gap(if split { 0. } else { 4. * scale })
            .children(|ui| {
                let name = ui
                    .canvas(Sizing::FILL, 52. * scale)
                    .rounded(6.)
                    .keys(&[
                        Key::Enter,
                        Key::Space,
                        Key::Up,
                        Key::Down,
                        Key::Home,
                        Key::End,
                        Key::PageUp,
                        Key::PageDown,
                        Key::Escape,
                    ])
                    .aria_role(Role::Button)
                    .aria_label(&full)
                    .paint(|p| paint_name(p, theme, i, row, active, picked));
                if !ui.is_dragging() {
                    let mut hint = format!("{} · {}", row.name, detail);
                    for extra in [reason, picked.then_some(labels.moving)].into_iter().flatten() {
                        hint.push_str(" · ");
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
                    let menu = ui
                        .button("")
                        .small()
                        .ghost()
                        .icon(IconName::More)
                        .icon_only()
                        .aria_label(format!("{} {}", labels.menu, row.name))
                        .tooltip(labels.menu)
                        .response();

                    (switch, menu)
                };
                let (switch, menu) = if split {
                    ui.row().w_fill().gap(4. * scale).items_center().justify_center()
                        .when(active, |row| row.bg(theme.palette.selected))
                        .children(buttons)
                } else {
                    buttons(ui)
                };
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

fn fit(p: &Painter<'_>, font: Font, s: &str, width: f32) -> String {
    if p.measure(font, s) <= width {
        return s.into();
    }
    let budget = width - p.measure(font, "…");
    if budget < 0. {
        return String::new();
    }
    let end = s
        .char_indices()
        .map(|(i, c)| i + c.len_utf8())
        .take_while(|&n| p.measure(font, &s[..n]) <= budget)
        .last()
        .unwrap_or(0);
    format!("{}…", &s[..end])
}

fn paint_name<Id, Action>(
    p: &mut Painter<'_>,
    theme: &SegalTheme,
    i: usize,
    row: ItemRow<'_, Id, Action>,
    active: bool,
    picked: bool,
) {
    let ItemRow { name, detail, on, .. } = row;
    let s = scale(theme);
    let (w, h) = p.size();
    let c = theme.palette;
    if picked {
        p.rounded(Rect::new(0., 0., w, h), 6., c.focus);
    }
    if active || picked || p.response().hovered() {
        p.rounded(
            Rect::new(2., 2., w - 4., h - 4.),
            6.,
            if picked {
                c.surface_elevated
            } else if active {
                c.selected
            } else {
                c.surface
            },
        );
    }
    let dot = if on { c.success } else { c.field_border };
    if on {
        p.rounded(Rect::new(6. * s, 18. * s, 16. * s, 16. * s), 8. * s, dot.alpha(0.2));
    }
    p.rounded(Rect::new(9.5 * s, 21.5 * s, 9. * s, 9. * s), 4.5 * s, dot);
    let small = Font::ui(12. * s);
    let title = Font::ui(14. * s).weight(FontWeight::SEMIBOLD);
    let number = if picked { format!("#{}", i + 1) } else { format!("{:02}", i + 1) };
    let x = w - p.measure(small, &number) - 6. * s;
    p.text(small, (x, 7. * s), number, c.secondary_text);
    if active || picked {
        p.icon(
            if picked { IconName::GripVertical } else { IconName::Check },
            Rect::new(w - 22. * s, 28. * s, 16. * s, 16. * s),
            c.focus,
        );
    }
    p.text(title, (26. * s, 5. * s), fit(p, title, name, x - 30. * s), c.text);
    p.text(small, (26. * s, 27. * s), fit(p, small, detail, w - 52. * s), c.secondary_text);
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
                        let hint = format!("{} · {}", self.title, line.text);
                        if compact {
                            icon = icon.focusable().aria_role(Role::Image).aria_label(&hint);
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
