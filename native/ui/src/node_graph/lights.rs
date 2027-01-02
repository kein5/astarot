//! The inputs and outputs of the workflow that is on, beside the notifications in the bottom bar:
//! the same icons and toggles as the control panel (decided on 2026-12-25). Where the bar has no
//! room for all of them, what failed, is changing or runs stays in sight and a "+N" button opens
//! the rest above the bar.
use super::card_frame::draw_kind_icon_zoomed;
use super::catalog::kind_visual;
use super::*;
use crate::io_switch::{Io, IoLight, IoState, IoStripInputs, files_state, paint_io_button};
use cpui::{Align, Key, Place, Rect, Side};
use segal_cpui::ItemMark;

/// Paints the icon of the card `kind` around `center`, `icon` large, and at its corner a mark with
/// its turn. The control panel draws its icons in the same way.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_io_icon(p: &mut cpui::Painter<'_>, theme: &SegalTheme, kind: &str, center: (f32, f32), icon: f32, color: cpui::Color, mark: Option<(ItemMark, f32)>, ground: cpui::Color) {
    draw_kind_icon_zoomed(p, kind_visual(kind, theme).0, center, icon / 18., color);
    let Some((mark, turn)) = mark else { return };
    // On a round patch of the ground, as the mark of the folded sidebar.
    let (patch, size) = (icon * 0.3, icon * 0.4);
    let (x, y) = (center.0 + icon * 0.46, center.1 + icon * 0.42);
    p.rounded(Rect::new(x - patch, y - patch, 2. * patch, 2. * patch), patch, ground);
    segal_cpui::paint_item_mark(p, theme, mark, (x - size / 2., y - size / 2.), size, turn);
}

/// The line between two groups, with the room beside it.
const DIVIDER: f32 = 9.;

/// The interactive IO icon groups of the bottom bar.
#[derive(Default)]
pub(super) struct Lights {
    groups: Vec<Vec<IoLight>>,
}

/// Width of an ordered list of `(group_index, light)` items, counting a divider wherever the group
/// changes.
fn items_width(items: &[(usize, &IoLight)], cell: f32) -> f32 {
    if items.is_empty() {
        return 0.;
    }
    let dividers = items.windows(2).filter(|pair| pair[0].0 != pair[1].0).count();
    items.len() as f32 * cell + dividers as f32 * DIVIDER
}

/// Priority of an icon when the bar has no room for all of them: what failed or changes stays
/// visible first, then what is live or on, then what is off or blocked.
fn priority(light: &IoLight) -> u8 {
    match light.state {
        IoState::Failed => 0,
        IoState::Moving => 1,
        IoState::On if light.live => 2,
        IoState::On => 3,
        IoState::Off => 4,
        IoState::Blocked => 5,
    }
}

/// Partitions flattened `(group_index, &IoLight)` into `(shown_in_bar, hidden_in_popover)` so that
/// `shown_in_bar` plus the overflow button (when `hidden` is non-empty) never exceeds `room`.
fn partition<'a>(all: &[(usize, &'a IoLight)], cell: f32, room: f32) -> (Vec<(usize, &'a IoLight)>, Vec<(usize, &'a IoLight)>) {
    if all.is_empty() || room < cell {
        return (Vec::new(), Vec::new());
    }
    if items_width(all, cell) <= room {
        return (all.to_vec(), Vec::new());
    }
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|&at| (priority(all[at].1), at));
    let max_shown = (((room - cell) / cell).floor() as usize).min(all.len().saturating_sub(1));
    for count in (0..=max_shown).rev() {
        let mut chosen: Vec<usize> = order[..count].to_vec();
        chosen.sort_unstable();
        let shown: Vec<_> = chosen.iter().map(|&at| all[at]).collect();
        if items_width(&shown, cell) + cell <= room + 0.01 {
            let hidden: Vec<_> = (0..all.len()).filter(|at| !chosen.contains(at)).map(|at| all[at]).collect();
            return (shown, hidden);
        }
    }
    (Vec::new(), all.to_vec())
}

impl Lights {
    pub(super) fn of(cx: &NodeGraphContext<'_>, current: &Project) -> Self {
        let Some(io) = cx.io else { return Self::default() };
        let files = files_state(cx.projects);
        let inputs = IoStripInputs {
            ready: io.ready,
            switches: io.switches,
            explained: io.explained,
            switch_refusal: io.switch_refusal,
            chat: io.chat,
            caption_overlay: io.caption_overlay,
            waiting_for_logs: io.waiting_for_logs,
            audience: Some(cx.audience),
            files: files.as_ref(),
            current_page: io.current_page,
        };
        Self { groups: inputs.groups(Some(current)) }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub(super) fn contains(&self, io: Io) -> bool {
        self.groups.iter().flatten().any(|light| light.io == io)
    }

    fn cell(theme: &SegalTheme) -> f32 {
        sidebar::bar_icon_side(theme) + 10.
    }

    /// The room for every icon and divider, or 0 when empty.
    pub(super) fn width(&self, theme: &SegalTheme) -> f32 {
        let count: usize = self.groups.iter().map(Vec::len).sum();
        if count == 0 {
            return 0.;
        }
        count as f32 * Self::cell(theme) + (self.groups.len() - 1) as f32 * DIVIDER
    }

    fn flattened(&self) -> Vec<(usize, &IoLight)> {
        self.groups.iter().enumerate()
            .flat_map(|(group, lights)| lights.iter().map(move |light| (group, light)))
            .collect()
    }

    /// Draws the icons in `room`, placing any that do not fit into an anchored "+N" popover.
    pub(super) fn show(
        &self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        sidebar: &mut sidebar::Sidebar,
        room: f32,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let theme = cx.theme;
        let cell = Self::cell(theme);
        let icon = sidebar::bar_icon_side(theme);
        let all = self.flattened();
        let (shown, hidden) = partition(&all, cell, room);
        sidebar.io_more_rect = None;
        if shown.is_empty() && hidden.is_empty() {
            sidebar.io_more_open = false;
            return;
        }
        let mut pressed: Option<(Io, IoState)> = None;
        let draw_items = |ui: &mut Ui<'_>, items: &[(usize, &IoLight)], surface: cpui::Color, out: &mut Option<(Io, IoState)>| {
            for (at, (group, light)) in items.iter().enumerate() {
                if at > 0 && items[at - 1].0 != *group {
                    ui.canvas(DIVIDER, cell).pointer_events_none().paint(|p| {
                        p.rect(Rect::new((DIVIDER * 0.5).floor(), (cell - icon) * 0.5, 1., icon), theme.palette.border);
                    });
                }
                ui.key(("bar-io", light.io.kind()), |ui| {
                    let (_, activated) = paint_io_button(ui, theme, light, cell, icon, surface, blocked);
                    if activated {
                        *out = Some((light.io, light.state));
                    }
                });
            }
        };
        segal_cpui::view!(ui, theme, {
            <row class="items-center">
                {
                    draw_items(ui, &shown, theme.palette.rail, &mut pressed);
                    if hidden.is_empty() {
                        sidebar.io_more_open = false;
                        return;
                    }
                    let more_text = format!("+{}", hidden.len());
                    let more_label = ng::lights::MORE.to_string();
                    let hidden_names = hidden.iter().map(|(_, light)| light.name.as_str()).collect::<Vec<_>>()
                        .join(&flow_text::LIST_SEPARATOR.to_string());
                    let more_tip = format!("{more_label}\n{hidden_names}");
                    let base = ui.theme();
                    let more_theme = cpui::Theme {
                        control_height: cell - 2.0,
                        font_size: (icon * 0.6).max(11.0),
                        radius: theme.radii.control,
                        muted: theme.palette.secondary_hover,
                        secondary: theme.palette.selected,
                        ..base
                    };
                    let mut open = sidebar.io_more_open;
                    let more_btn = ui.with_theme(more_theme, |ui| {
                        ui.column().w(cell).h(cell).p(1.0).children(|ui| {
                            ui.toggle(&mut open, &more_text)
                                .self_stretch()
                                .disabled(blocked)
                                .aria_label(&more_label)
                                .aria_description(&hidden_names)
                                .response()
                        })
                    });
                    segal_cpui::tooltip(ui, theme, &more_btn, more_tip).side(Side::Top);
                    if !blocked && std::mem::take(&mut sidebar.focus_io_more) {
                        ui.focus(&more_btn);
                    }
                    if more_btn.changed() && !blocked {
                        sidebar.io_more_open = open;
                        if open {
                            sidebar.notifications_open = false;
                        }
                    }
                    if !sidebar.io_more_open || blocked {
                        return;
                    }
                    let anchor = more_btn.rect();
                    let max_w = (cx.width - 16.).max(cell + 8.);
                    let ((), pop) = ui.overlay(Place::Anchored { anchor, side: Side::Top, align: Align::End })
                        .max_w(max_w)
                        .p(4.)
                        .bg(theme.palette.surface_elevated)
                        .border(1., theme.palette.border)
                        .rounded(theme.radii.group)
                        .children_with_response(|ui| {
                            let single = items_width(&hidden, cell) + 10. <= max_w;
                            let line = if single { ui.row() } else { ui.flow() };
                            line.items_center().children(|ui| {
                                draw_items(ui, &hidden, theme.palette.surface_elevated, &mut pressed);
                            });
                        });
                    let pop_rect = pop.rect();
                    sidebar.io_more_rect = Some(pop_rect);
                    let outside = ui.input().pressed
                        && ui.input().pointer.is_some_and(|(x, y)| !pop_rect.contains(x, y) && !anchor.contains(x, y));
                    if outside {
                        sidebar.io_more_open = false;
                    } else if ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
                        sidebar.io_more_open = false;
                        sidebar.focus_io_more = true;
                    }
                }
            </row>
        });
        if let Some((io, state)) = pressed {
            let chat_told = std::mem::take(&mut sidebar.chat_told);
            match io {
                Io::Files => {
                    sidebar.io_more_open = false;
                    sidebar.bar_told = false;
                    actions.push(NodeGraphAction::OpenFiles);
                }
                Io::Captions => {
                    sidebar.bar_told = false;
                    actions.push(NodeGraphAction::ToggleCaptionOverlay);
                }
                Io::Chatbox if state == IoState::Blocked => {
                    sidebar.chat_told = !chat_told;
                    sidebar.bar_told = false;
                    if cx.io.is_some_and(|io| io.explained.is_some()) {
                        actions.push(NodeGraphAction::DismissIoReason);
                    }
                }
                Io::Chatbox => {
                    sidebar.bar_told = true;
                    actions.push(NodeGraphAction::ToggleChat);
                }
                io => {
                    sidebar.bar_told = true;
                    actions.extend(io.feature().map(NodeGraphAction::ToggleFeature));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_switches::{Feature, SwitchView};
    use crate::io_switch::ChatBlock;
    use crate::panel::ChatView;

    fn switch(feature: Feature, on: bool) -> SwitchView {
        SwitchView { feature, on, pending: false, starting: false, waiting: false, block: None, status: None, level: None }
    }

    fn all_switches() -> Vec<SwitchView> {
        Feature::ALL.iter().map(|&f| switch(f, false)).collect()
    }

    #[test]
    fn groups_match_the_control_panels_order_and_workflow_filtering() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let projects = super::super::tests::sample_projects();
        let switches = all_switches();
        let voice = VoiceState::default();
        let audience = LiveAudienceSummary::default();
        let theme = SegalTheme::lilac();
        let cx = NodeGraphContext {
            theme: &theme,
            projects: &projects,
            voice: &voice,
            voice_ready: true,
            audience: &audience,
            io: Some(BarIo {
                ready: true,
                switches: &switches,
                explained: None,
                switch_refusal: None,
                chat: Some(ChatView { on: Ok(false), asked: None, refusal: None }),
                caption_overlay: Some(false),
                waiting_for_logs: false,
                current_page: None,
            }),
            width: 1280.,
            height: 720.,
        };
        let lights = Lights::of(&cx, &projects.default);
        let kinds: Vec<_> = lights.groups.iter().flatten().map(|l| l.io).collect();
        assert_eq!(kinds, [Io::Mic, Io::Speaker, Io::ChatReading, Io::Translation, Io::Chatbox, Io::Speech, Io::VoiceChanger, Io::Captions]);
        assert_eq!(lights.groups.len(), 3);
        // Without BarIo, nothing is shown.
        let empty = Lights::of(&NodeGraphContext { io: None, ..cx }, &projects.default);
        assert!(empty.is_empty());
        assert_eq!(empty.width(&theme), 0.);
    }

    #[test]
    fn partition_keeps_failed_and_active_icons_in_bar_and_never_exceeds_room() {
        let _lang = astarot_i18n::testing::use_language("en");
        let make = |io: Io, state, live| IoLight { io, name: io.name(), state, words: String::new(), live, disabled: false };
        let items = [
            (0, make(Io::Mic, IoState::Off, false)),
            (0, make(Io::Speaker, IoState::On, true)),
            (0, make(Io::ChatReading, IoState::Blocked, false)),
            (1, make(Io::Translation, IoState::Off, false)),
            (2, make(Io::Chatbox, IoState::Failed, false)),
            (2, make(Io::Speech, IoState::Moving, false)),
        ];
        let refs: Vec<_> = items.iter().map(|(g, l)| (*g, l)).collect();
        let cell = 30.;
        // Too narrow for even one slot.
        assert_eq!(partition(&refs, cell, 20.).0.len(), 0);
        assert_eq!(partition(&refs, cell, 20.).1.len(), 0);
        // Room for 3 icons + 1 divider + "+3" button = 129 px.
        let (shown, hidden) = partition(&refs, cell, 130.);
        assert_eq!(shown.iter().map(|(_, l)| l.io).collect::<Vec<_>>(), [Io::Speaker, Io::Chatbox, Io::Speech]);
        assert_eq!(hidden.iter().map(|(_, l)| l.io).collect::<Vec<_>>(), [Io::Mic, Io::ChatReading, Io::Translation]);
        assert!(items_width(&shown, cell) + cell <= 130.01);
        // Room for only the "+6" button.
        let (shown, hidden) = partition(&refs, cell, 35.);
        assert!(shown.is_empty());
        assert_eq!(hidden.len(), 6);
        // Room for everything: no hidden icons.
        let full = items_width(&refs, cell);
        let (shown, hidden) = partition(&refs, cell, full);
        assert_eq!(shown.len(), 6);
        assert!(hidden.is_empty());
    }

    #[test]
    fn chatbox_not_used_is_omitted_from_the_bar() {
        let projects = super::super::tests::sample_projects();
        let switches = all_switches();
        let voice = VoiceState::default();
        let audience = LiveAudienceSummary::default();
        let theme = SegalTheme::lilac();
        let cx = NodeGraphContext {
            theme: &theme,
            projects: &projects,
            voice: &voice,
            voice_ready: true,
            audience: &audience,
            io: Some(BarIo {
                ready: true,
                switches: &switches,
                explained: None,
                switch_refusal: None,
                chat: Some(ChatView { on: Err(ChatBlock::NotUsed), asked: None, refusal: None }),
                caption_overlay: None,
                waiting_for_logs: false,
                current_page: None,
            }),
            width: 1280.,
            height: 720.,
        };
        let lights = Lights::of(&cx, &projects.default);
        assert!(!lights.contains(Io::Chatbox));
        assert!(!lights.contains(Io::Captions));
    }
}
