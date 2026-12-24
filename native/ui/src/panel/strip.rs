//! The inputs and the outputs of the workflow that is on, with the icons of the main window's bottom
//! bar. Here each icon is a button too, which turns its input or output on or off (decided on
//! 2026-12-24). Translation, which works on what comes in, stands between them.
//!
//! No consent is given here: what asks for one leads to where it is asked.
use super::*;
use crate::io_switch::{ChatBlock, Io, IoState, moving, on_or_off, state_of};
use crate::node_graph::catalog::kind_visual;
use crate::node_graph::{feature_kinds, paint_io_icon, uses};
use astarot_i18n::keys::config_page::others::send_message_to_vrc;
use cpui::{Color, Side};
use segal_cpui::{ItemMark, mark_turn};

/// The side of an icon and of its button, in logical px at 100% UI scaling, as in the bottom bar.
const ICON: f32 = 18.0;
const CELL: f32 = 28.0;
/// Between the edge of a cell and the ground of its button: two that are on stay apart.
const INSET: f32 = 1.0;
/// The room for the line between two groups.
const DIVIDER: f32 = 9.0;
/// How strong an icon is while something it needs is missing.
const FAINT: f32 = 0.4;

const GROUPS: [&[Io]; 3] = [
    &Io::INPUTS,
    &[Io::Translation],
    &[Io::Chatbox, Io::Speech, Io::VoiceChanger, Io::Captions, Io::Files],
];

/// Whether messages go to VRChat, and the last press on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatView<'a> {
    pub on: Result<bool, ChatBlock>,
    /// What a press on its way asked for.
    pub asked: Option<bool>,
    /// Why the last press was refused, in words.
    pub refusal: Option<&'a str>,
}

/// An input or an output, as its icon shows it.
struct Light {
    io: Io,
    name: String,
    state: IoState,
    words: String,
    /// It runs now. What is on may still wait for its input.
    live: bool,
    disabled: bool,
}

impl PanelContext<'_> {
    /// Nothing for what the workflow does not use, unless it is on or there is something to say of it.
    fn light(&self, io: Io, current: Option<&Project>) -> Option<Light> {
        let light = |name: String, (state, words): (IoState, String)| Light { io, name, state, words, live: self.is_live(io), disabled: !self.ready };
        let used = |kinds: &[&str]| current.is_none_or(|project| uses(project, kinds));
        if let Some(feature) = io.feature() {
            let view = self.switches.iter().find(|view| view.feature == feature)?;
            let audience = self.workflows.map(|view| &view.audience);
            let refused = self.switch_refusal.filter(|refusal| refusal.feature == Some(feature) && !view.on).map(|refusal| refusal.words.clone());
            let failed = refused.or_else(|| audience?.failed.iter().find(|(failed, _)| *failed == feature).map(|(_, why)| why.clone()));
            let told = failed.is_some() || self.explained == Some(feature);
            if !(used(feature_kinds(feature)) || view.on || view.pending || told) {
                return None;
            }
            let starting = audience.is_some_and(|audience| audience.starting.contains(&feature));
            let (state, mut words) = state_of(view, starting, failed);
            let held = self.message.is_some_and(|message| message.waiting_for_logs) && view.starts_capture();
            if held {
                words = astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string();
            } else if let Some(status) = view.status.filter(|_| state == IoState::On) {
                words = status.to_string();
            }
            return Some(Light { disabled: !self.ready || held || !view.pressable(), ..light(feature.label().to_string(), (state, words)) });
        }
        match io {
            Io::Chatbox => {
                let chat = self.chat.filter(|chat| used(&[io.kind()]) && chat.on != Err(ChatBlock::NotUsed))?;
                let state = match (chat.asked, chat.on, chat.refusal) {
                    (Some(on), ..) => moving(on),
                    (None, Err(block), _) => (IoState::Blocked, chat_words(block)),
                    (None, Ok(_), Some(why)) => (IoState::Failed, why.to_owned()),
                    (None, Ok(on), None) => on_or_off(on),
                };
                Some(Light { disabled: !self.ready || chat.asked.is_some(), ..light(io.name(), state) })
            }
            Io::Captions => {
                let shown = self.caption_overlay.filter(|_| used(&[io.kind()]))?;
                Some(light(io.name(), on_or_off(shown)))
            }
            _ => Some(light(flow_text::STOP_FILES.to_string(), self.workflows?.files()?)),
        }
    }

    fn is_live(&self, io: Io) -> bool {
        self.workflows.is_some_and(|view| {
            let live = &view.audience;
            match io {
                Io::Mic => live.mic_live,
                Io::Speaker => live.listening_live,
                Io::ChatReading => live.ocr_live,
                Io::Translation => live.translation_live,
                Io::Chatbox => live.mic_chatbox_live || live.manual_chat_live,
                Io::Speech => live.tts_live,
                Io::VoiceChanger => live.rvc_live,
                Io::Captions => live.captions_live,
                Io::Files => live.recording_files.is_some(),
            }
        })
    }
}

/// Why a press does not make messages go to VRChat, and what does.
fn chat_words(block: ChatBlock) -> String {
    match block {
        ChatBlock::NotUsed => String::new(),
        ChatBlock::Node => tr!(companion::CHAT_NODE_FIRST, name = Io::Chatbox.name()).to_string(),
        ChatBlock::Setting => tr!(companion::CHAT_FIRST, setting = send_message_to_vrc::LABEL.to_string()).to_string(),
    }
}

impl ControlPanel {
    /// The icons, and under them what keeps one of them from turning on.
    pub(super) fn strip(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, current: Option<&Project>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let groups: Vec<Vec<Light>> = GROUPS.iter()
            .map(|group| group.iter().filter_map(|io| cx.light(*io, current)).collect::<Vec<_>>())
            .filter(|group| !group.is_empty())
            .collect();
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

    fn light(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, light: &Light, cell: f32, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let p = theme.palette;
        let (_, hue) = kind_visual(light.io.kind(), theme);
        let (ink, mark) = match light.state {
            IoState::On => (hue, light.live.then_some(ItemMark::Running)),
            IoState::Off => (p.secondary_text, None),
            IoState::Blocked => (p.secondary_text.alpha(FAINT), None),
            IoState::Moving => (hue, Some(ItemMark::Starting)),
            IoState::Failed => (p.secondary_text, Some(ItemMark::Failed)),
        };
        let base = ui.theme();
        // What is changing right now is not pressable either, and its mark says so.
        let ink = if light.disabled && light.state != IoState::Moving { ink.alpha(base.disabled_opacity) } else { ink };
        let on = light.state == IoState::On;
        let mark = mark.map(|mark| (mark, mark_turn(ui, theme, mark)));
        let icon = cell * ICON / CELL;
        let tint: Color = hue.alpha(0.16);
        // The dialog of the files has more to it than on and off: its icon opens it.
        let opens = light.io == Io::Files;
        let mut pressed = on;
        // The control paints the ground, and the icon lies over it: a toggle's ground under the
        // pointer is opaque.
        let ground = cpui::Theme { control_height: cell - 2.0 * INSET, radius: theme.radii.control, muted: p.secondary_hover, secondary: tint, ..base };
        let response = ui.stack().w(cell).h(cell).children(|ui| {
            let response = ui.with_theme(ground, |ui| {
                ui.column().w(cell).h(cell).p(INSET).children(|ui| {
                    if opens {
                        ui.button("").ghost().w_fill().disabled(light.disabled).aria_label(&light.name).aria_description(&light.words).response()
                    } else {
                        ui.toggle(&mut pressed, "").self_stretch().disabled(light.disabled).aria_label(&light.name).aria_description(&light.words).response()
                    }
                })
            });
            let under = if on { segal_cpui::tint_over(tint, p.surface) } else { p.surface };
            ui.canvas(cell, cell).pointer_events_none().paint(|painter| {
                paint_io_icon(painter, theme, light.io.kind(), (cell * 0.5, cell * 0.5), icon, ink, mark, under);
            });
            response
        });
        // Over the icons: under them are the reasons and the other workflows.
        ui.tooltip_with(&response, [light.name.as_str(), light.words.as_str()].join("\n")).side(Side::Top);
        if light.disabled {
            return;
        }
        self.stops.add(&response);
        if !(if opens { response.clicked() } else { response.changed() }) {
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
