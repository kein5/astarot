//! Workflow list and menus adapted from segal-cpui 0.6.0 (src/item_list.rs and src/point_menu.rs).
//! Segal owns the row menu inside ItemList. Use the upstream types again when both menus
//! retain a pointer press until release. See the focus handling in PointMenu::show.
// MIT License
//
// Copyright (c) 2026 kein5
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

use cpui::{Color, Font, IconName, Key, Painter, Rect, Sizing, Ui, accesskit::Role};
use segal_cpui::state_mark::{ItemMark, mark_turn, paint_item_mark};
use segal_cpui::{
    ItemCommand, ItemConfirmation, ItemEvent, ItemFace, ItemLabels, ItemLine, ItemRow, PointMenuItem, PointMenuResult,
};
use segal_cpui::{SegalPalette, SegalTheme, SwitchOptions, scaled_switch};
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
/// CPUI 0.5 leaves four pixels after the switch track.
const ROW_END: f32 = ROW_INSET_X - 4.0;
/// The space between the boxes of two rows. A press there still reaches the name.
const ROW_GAP: f32 = 4.;
/// How much of the selection's color the ground of the selected row has. In full it is too light for
/// the groove of a switch that is off.
pub(crate) const SELECTED_GROUND: f32 = 0.65;

/// The ground of the selected row, over the color the list stands on.
pub(crate) fn selected_ground(palette: &SegalPalette) -> Color {
    palette.selected.alpha(SELECTED_GROUND)
}

fn row_height(scale: f32) -> f32 {
    (TITLE_HEIGHT + DETAIL_HEIGHT) * scale + 2. * ROW_INSET_Y
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Name,
    Switch,
    Menu,
}

/// Keep one state per list. The caller owns order, selection and confirmation.
pub(super) struct ItemList<Id> {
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
    fn show<A>(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        labels: ItemLabels<'_>,
        commands: &[ItemCommand<'_, A>],
    ) -> PointMenuResult {
        let reorder = PointMenuItem {
            label: labels.reorder,
            destructive: false,
        };
        let commands = commands.iter().map(|command| PointMenuItem {
            label: command.label,
            destructive: command.destructive,
        });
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
        let mut reveal = (self.selected != selected || changed)
            .then_some(selected)
            .flatten()
            .and_then(index);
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
        let dragged = ui
            .drag_payload::<Drag<Id>>()
            .and_then(|drag| (self.drag == Some(drag.1)).then_some(drag.0));
        let slides: Vec<(f32, f32)> = (0..rows.len())
            .map(|i| {
                let id = rows[source(i)].id;
                let picked = moving.is_some_and(|(_, to)| to == i);
                let snap = picked || dragged == Some(id) || placed == Some(id) || !reordered || !reorder_motion;
                let span = ui.local_mut(
                    ("row-slot-span", id),
                    || (i, 1.0_f32),
                    |(prev, span)| {
                        if snap {
                            (*prev, *span) = (i, 1.0);
                        } else if *prev != i {
                            *span = (i as f32 - *prev as f32).abs().max(1.0);
                            *prev = i;
                        }
                        *span
                    },
                );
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
                let dragging = ui
                    .drag_payload::<Drag<Id>>()
                    .is_some_and(|drag| drag.0 == id && self.drag == Some(drag.1));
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
                let toggled = if face.confirmation.is_some() {
                    switch.clicked()
                } else {
                    switch.changed()
                };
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
                        let at = if shortcut {
                            (r.x + 12., r.y + r.h)
                        } else {
                            ui.input().pointer.unwrap_or((r.x, r.y))
                        };
                        self.popup = Some(RowMenu {
                            id,
                            menu: PointMenu::new(at),
                        });
                        ui.request_repaint();
                    }
                }
                if !self.locked
                    && let Some(menu) = menu
                {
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
                PointMenuResult::Open => self.popup = Some(popup),
                PointMenuResult::Dismiss => {}
                PointMenuResult::Return => self.focus_row(id),
                PointMenuResult::Choose(0) => {
                    self.moving = Some((id, i));
                    self.focus_row(id);
                }
                PointMenuResult::Choose(entry) => {
                    self.focus_row(id);
                    event = Some(ItemEvent::Command {
                        id,
                        action: rows[i].commands[entry - 1].action,
                    });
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
        let Self {
            row,
            active,
            disabled,
            locked,
            context,
            busy,
            keyed,
            face,
            end_padding,
        } = self;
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
        let ringless = cpui::Theme {
            ring: base.ring.alpha(0.),
            ..base
        };
        let slide = face.slide;
        let range = face.slide_range.max(height);
        // On its way the row crosses the one that was placed, so it starts unseen and shows as it
        // comes clear of that row.
        let place = ui.row().w_fill().h(height).items_center();
        place
            .when(slide != 0., |r| {
                r.offset(0., slide).opacity(1. - (slide.abs() / range).min(1.))
            })
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(height - ROW_GAP)
                    .items_center()
                    .gap(ROW_CONTROL_GAP * scale)
                    .pr(end_padding)
                    .rounded(theme.radii.control)
                    .bg(plain.mix(selected, selection))
                    .when(picked && !active, |r| r.bg(theme.palette.surface_elevated))
                    .when(!locked && !picked && !active, |r| {
                        r.hover(|r| r.bg(theme.palette.surface))
                    })
                    .when(!locked, |r| r.active(|r| r.bg(theme.palette.primary_active)))
                    .children(|ui| {
                        let name = ui
                            .column()
                            .w_fill()
                            .my(-ROW_GAP / 2.)
                            .disabled(locked)
                            .when(locked, |c| c.opacity(base.disabled_opacity))
                            .children(|ui| {
                                ui.with_theme(ringless, |ui| {
                                    ui.canvas(Sizing::FILL, height)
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
                                        .paint(|p| paint_name(p, theme, i, row.name, face, turn))
                                })
                            });
                        if !locked && !ui.is_dragging() {
                            let mut hint = format!("{}\n{}", row.name, detail);
                            if context {
                                hint.push('\n');
                                hint.push_str(labels.menu);
                            }
                            for extra in [busy.then_some(labels.pending), reason, picked.then_some(labels.moving)]
                                .into_iter()
                                .flatten()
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
                            ui.row()
                                .absolute()
                                .inset(0.)
                                .rounded(theme.radii.control)
                                .ring(2., color.alpha(color.a * ring));
                        }
                        (name, switch, menu)
                    })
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
fn fit_title(p: &Painter<'_>, s: f32, name: &str, width: f32) -> String {
    let title = Font::ui(14. * s);
    segal_cpui::middle_ellipsis(name, width, |v| p.measure(title, v))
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
    mark_left.map_or(ROW_INSET_X, |left| {
        left + ((MARK_SIZE + MARK_GAP) * mark_scale(s)).round()
    })
}

fn name_width(p: &Painter<'_>, s: f32, start: f32, position: &str) -> f32 {
    let reserve = if position.is_empty() {
        0.
    } else {
        p.measure(Font::ui(12. * s), position).max(16. * s) + 4. * s
    };
    (p.size().0 - start - reserve).max(0.)
}
fn paint_name(p: &mut Painter<'_>, theme: &SegalTheme, i: usize, name: &str, face: RowFace<'_>, turn: f32) {
    let RowFace {
        picked,
        visible: detail,
        line,
        mark,
        unsaved,
        ..
    } = face;
    let s = scale(theme);
    let (w, h) = p.size();
    let c = theme.palette;
    let small = Font::ui(12. * s);
    let title = Font::ui(14. * s);
    let position = if picked { format!("#{}", i + 1) } else { String::new() };
    let second = ROW_INSET_Y + TITLE_HEIGHT * s;
    if picked {
        let grip = DETAIL_HEIGHT * s;
        p.text(
            small,
            (w - p.measure(small, &position), ROW_INSET_Y),
            &position,
            c.secondary_text,
        );
        p.icon(IconName::GripVertical, Rect::new(w - grip, second, grip, grip), c.focus);
    }
    if let Some((mark, left)) = mark {
        // The mark stays at the row's middle with one line or two, on whole pixels.
        let size = MARK_SIZE * mark_scale(s);
        paint_item_mark(p, theme, mark, (left, ((h - size) / 2.).round()), size, turn);
    }
    // Paint the leading inset inside the canvas to keep the full name target.
    let y = if detail.is_some() || line.is_some() {
        ROW_INSET_Y
    } else {
        (h - TITLE_HEIGHT * s) / 2.
    };
    let x = name_start(s, mark.map(|(_, left)| left));
    let width = name_width(p, s, x, &position);
    let dot = if unsaved {
        (UNSAVED_GAP + UNSAVED_SIZE) * mark_scale(s)
    } else {
        0.
    };
    let shown = fit_title(p, s, name, (width - dot).max(0.));
    p.text(title, (x, y), &shown, c.text);
    if unsaved {
        let size = UNSAVED_SIZE * mark_scale(s);
        let left = x + p.measure(title, &shown) + UNSAVED_GAP * mark_scale(s);
        p.rounded(
            Rect::new(left, y + (TITLE_HEIGHT * s - size) / 2., size, size),
            size / 2.,
            c.secondary_text,
        );
    }
    if let Some(line) = line {
        line.paint(p, theme, Rect::new(x, second, width, DETAIL_HEIGHT * s), 12. * s);
    } else if let Some(text) = detail {
        let line = segal_cpui::sentence_prefix(text, width, |v| p.measure(small, v));
        p.text(small, (x, second), line, c.secondary_text);
    }
}

#[derive(Debug)]
pub(super) struct PointMenu {
    at: (f32, f32),
    focus: Option<usize>,
}

impl PointMenu {
    /// Opens at `at`, with the keyboard on the first entry.
    pub fn new(at: (f32, f32)) -> Self {
        Self { at, focus: Some(0) }
    }

    /// Draws the menu over the window. `key` tells it from the other menus of the caller.
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        key: impl Hash,
        items: &[PointMenuItem<'_>],
    ) -> PointMenuResult {
        if ui.take_key(Key::Escape) {
            return PointMenuResult::Return;
        }
        let (w, h) = ui.window_size();
        // The text floor also applies below 100%.
        let width = (210. * (theme.ui_scaling_percent as f32 / 100.).max(1.))
            .min(w - 12.)
            .max(1.);
        let mut controls = ui.theme();
        controls.muted = theme.palette.secondary_hover;
        controls.row_height = controls.row_height.min(44.);
        controls.font_size_sm = controls.font_size_sm.min(20.);
        let count = items.len();
        let height = (controls.row_height * count as f32 + 12.).min(h - 12.).max(1.);
        let x = self.at.0.clamp(0., (w - width - 6.).max(0.));
        let y = self.at.1.clamp(0., (h - height - 6.).max(0.));
        let rect = Rect::new(x, y, width, height);
        if (ui.input().pressed || ui.input().secondary)
            && self.focus.is_none()
            && ui.input().pointer.is_some_and(|(px, py)| !rect.contains(px, py))
        {
            return PointMenuResult::Dismiss;
        }
        let mut result = PointMenuResult::Open;
        ui.key(key, |ui| {
            ui.with_theme(controls, |ui| {
                let panel = ui.overlay(cpui::Place::At(x, y)).w(width).h(height);
                panel.bg(theme.palette.dialog).rounded(8.).p(6.).children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(0.).children(|ui| {
                            let mut rows = Vec::with_capacity(count);
                            for (i, item) in items.iter().enumerate() {
                                let response = segal_cpui::menu_item(
                                    ui,
                                    theme,
                                    item.label,
                                    segal_cpui::MenuItemOptions {
                                        destructive: item.destructive,
                                        ..Default::default()
                                    },
                                );
                                if response.clicked() {
                                    result = PointMenuResult::Choose(i);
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
                                // CPUI menu items lose keyboard focus on pointer down and
                                // activate on release. Keep the pressed row in the tree.
                                if let Some(i) = rows.iter().position(|r| r.pressed()) {
                                    self.focus = Some(i);
                                } else {
                                    result = PointMenuResult::Dismiss;
                                }
                            }
                            if let Some(i) = self.focus.take()
                                && let Some(row) = rows.get(i.min(count.saturating_sub(1)))
                            {
                                ui.focus(row);
                            }
                        });
                    });
                });
            })
        });
        result
    }
}
