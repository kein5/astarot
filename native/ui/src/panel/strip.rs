//! The inputs and the outputs of the workflow that is on, with the icons of the main window's bottom
//! bar. Here each icon is a button too, which turns its input or output on or off (decided on
//! 2026-12-24). Translation, which works on what comes in, stands between them.
//!
//! No consent is given here: what asks for one leads to where it is asked.
use super::*;
use crate::io_switch::{ChatBlock, Io, IoLight, IoState, IoStripInputs, chat_words, paint_io_button};

/// The side of an icon and of its button, in logical px at 100% UI scaling, as in the bottom bar.
const ICON: f32 = 18.0;
const CELL: f32 = 28.0;
/// The room for the line between two groups.
const DIVIDER: f32 = 9.0;

/// Whether messages go to VRChat, and the last press on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatView<'a> {
    pub on: Result<bool, ChatBlock>,
    /// What a press on its way asked for.
    pub asked: Option<bool>,
    /// Why the last press was refused, in words.
    pub refusal: Option<&'a str>,
}

impl ControlPanel {
    /// The icons, and under them what keeps one of them from turning on.
    pub(super) fn strip(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, current: Option<&Project>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let files = cx.workflows.and_then(WorkflowsView::files);
        let inputs = IoStripInputs {
            ready: cx.ready,
            switches: cx.switches,
            explained: cx.explained,
            switch_refusal: cx.switch_refusal,
            chat: cx.chat,
            caption_overlay: cx.caption_overlay,
            waiting_for_logs: cx.message.is_some_and(|message| message.waiting_for_logs),
            audience: cx.workflows.map(|view| &view.audience),
            files: files.as_ref(),
            current_page: None,
        };
        let groups = inputs.groups(current);
        if groups.is_empty() {
            return;
        }
        let scale = theme.ui_scaling_percent as f32 / 100.0;
        let cell = (CELL * scale).round();
        let count: usize = groups.iter().map(Vec::len).sum();
        // The icons start and end where the words and the switch over them do.
        let past = ((CELL - ICON) * 0.5 * scale).round();
        let margin = row_margin(ui, theme);
        let room = ui.window_size().0 - 2.0 * (panel_margin(ui, theme) + theme.spacing.xsmall + margin - past);
        let whole = count as f32 * cell + (groups.len() - 1) as f32 * DIVIDER <= room;
        let (_, strip_resp) = ui.column().w_fill().px(margin - past).pb(theme.spacing.xsmall).children_with_response(|ui| {
            // Without room for one line, they go on in the next one.
            let line = if whole { ui.row() } else { ui.flow() };
            line.w_fill().children(|ui| {
                for (at, group) in groups.iter().enumerate() {
                    if whole && at > 0 {
                        ui.canvas(DIVIDER, cell).pointer_events_none().paint(|p| {
                            p.rect(Rect::new((DIVIDER * 0.5).floor(), (cell - ICON * scale) * 0.5, 1.0, ICON * scale), theme.palette.border);
                        });
                    }
                    for light in group {
                        // By its name: one that comes or goes leaves the keyboard where it is.
                        ui.key(("io", light.io.kind()), |ui| self.light(ui, cx, light, cell, actions));
                    }
                }
            });
        });
        let shown: Vec<Io> = groups.iter().flatten().map(|light| light.io).collect();
        self.told(ui, cx, &shown, current, strip_resp.rect(), actions);
    }

    fn light(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, light: &IoLight, cell: f32, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let icon = cell * ICON / CELL;
        let (response, activated) = paint_io_button(ui, theme, light, cell, icon, theme.palette.surface, false);
        if light.disabled {
            return;
        }
        self.stops.add(&response);
        if !activated {
            return;
        }
        let told = std::mem::take(&mut self.chat_told);
        match light.io {
            Io::Files => actions.push(PanelAction::OpenFiles),
            Io::Captions => actions.push(PanelAction::ToggleCaptionOverlay),
            Io::Chatbox if light.state == IoState::Blocked => {
                self.chat_told = !told;
                if self.chat_told && cx.explained.is_some() {
                    actions.push(PanelAction::DismissExplained);
                }
            }
            Io::Chatbox => actions.push(PanelAction::ToggleChat),
            io => actions.extend(io.feature().map(PanelAction::Toggle)),
        }
    }

    /// Why a press did not turn something on, with its name, and the way to what it needs.
    /// Floats in an overlay anchored below the IO strip so other workflows and the message box
    /// never shift vertically.
    fn told(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, shown: &[Io], current: Option<&Project>, anchor: Rect, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let to_page = |page: PageId| (open_page(page), PanelAction::OpenSettingsPage(page));
        let mut lines: Vec<(&str, ReadoutTone, String, String, Option<(String, PanelAction)>)> = Vec::new();
        if let Some(chat) = cx.chat.filter(|_| shown.contains(&Io::Chatbox)) {
            let told = match (chat.on, chat.refusal) {
                (Err(ChatBlock::Node), _) if self.chat_told => {
                    let graph = current.map(|project| (flow_text::OPEN_IN_GRAPH.to_string(), PanelAction::OpenInGraph(project.id)));
                    Some((ReadoutTone::Warning, chat_words(ChatBlock::Node), graph))
                }
                (Err(block), _) if self.chat_told => Some((ReadoutTone::Warning, chat_words(block), Some(to_page(PageId::Vrchat)))),
                (Ok(_), Some(why)) => Some((ReadoutTone::Failed, why.to_owned(), Some(to_page(PageId::Vrchat)))),
                _ => None,
            };
            lines.extend(told.map(|(tone, words, way)| ("chat", tone, Io::Chatbox.name(), words, way)));
        }
        let refused = cx.switch_refusal.and_then(|refusal| Some((refusal.feature?, refusal)));
        if let Some((feature, refusal)) = refused {
            lines.push(("refused", ReadoutTone::Failed, feature.label().to_string(), refusal.words.clone(), refusal.page.map(to_page)));
        }
        // Show at most one blocked-icon guidance at a time so switching from a blocked feature
        // (such as Mic) to blocked VRChat send replaces the notice instead of stacking both.
        let missing = (!self.chat_told).then(|| {
            cx.switches.iter().filter(|view| cx.explained == Some(view.feature) && refused.is_none_or(|(told, _)| told != view.feature))
                .find_map(|view| Some((view.feature, view.block.as_ref()?)))
        }).flatten();
        if let Some((feature, block)) = missing {
            lines.push(("missing", ReadoutTone::Warning, feature.label().to_string(), block.words(), Some(to_page(block.page(feature)))));
        }
        if lines.is_empty() {
            return;
        }
        let margin = panel_margin(ui, theme);
        let max_w = (ui.window_size().0 - 2.0 * margin).max(160.0);
        let width = anchor.w.max(max_w).min(max_w);
        ui.overlay(cpui::Place::Below(anchor))
            .w(width)
            .p(theme.spacing.small)
            .gap(theme.spacing.small)
            .bg(theme.palette.surface_elevated)
            .border(1.0, theme.palette.border)
            .rounded(theme.radii.group)
            .children(|ui| {
                for (key, tone, name, reason, way) in lines {
                    let words = tr!(companion::NAMED_REASON, name = name, reason = reason).to_string();
                    ui.key(("told", key), |ui| {
                        let Some((link, action)) = way else { return status_readout(ui, theme, tone, &words) };
                        let open = told_with_link(ui, theme, tone, &words, &link);
                        self.stops.add(&open);
                        if open.clicked() {
                            actions.push(action);
                        }
                    });
                }
            });
    }
}
