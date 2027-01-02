//! The inputs and the outputs that one press turns on or off, and how each of them is now. The
//! launcher inside VR, the control panel and the main window's bottom bar show them as icons.
use astarot_core::config::{Config, keys};
use astarot_core::controller::messages::plan::Project;
use astarot_i18n::keys::config_page::others::send_message_to_vrc;
use astarot_i18n::keys::cpui::safeguard;
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::{companion, vr_pages as words};
use astarot_i18n::tr;
use cpui::{Color, Response, Side, Ui};
use segal_cpui::{ItemMark, SegalTheme, mark_turn};

use crate::feature_switches::{Feature, SwitchView};
use crate::io_flow::{Projects, is_failure};
use crate::node_graph::catalog::{display_kind_name, kind_visual};
use crate::node_graph::{LiveAudienceSummary, feature_kinds, paint_io_icon, route_enabled, uses};
use crate::panel::{ChatView, PanelRefusal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Io {
    Mic,
    Speaker,
    ChatReading,
    /// Neither an input nor an output: what stands between them. The panel has its switch.
    Translation,
    Chatbox,
    Speech,
    VoiceChanger,
    Captions,
    /// On the desktop alone: saving asks for a folder first.
    Files,
}

impl Io {
    pub const INPUTS: [Self; 3] = [Self::Mic, Self::Speaker, Self::ChatReading];
    pub const OUTPUTS: [Self; 4] = [Self::Chatbox, Self::Speech, Self::VoiceChanger, Self::Captions];

    /// The kind of the card that has the same icon.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Mic => "core.mic",
            Self::Speaker => "core.speaker",
            Self::ChatReading => "core.ocr",
            Self::Translation => "core.translate",
            Self::Chatbox => "core.chatbox",
            Self::Speech => "core.tts",
            Self::VoiceChanger => "core.rvc",
            Self::Captions => "core.caption",
            Self::Files => "core.file.srt",
        }
    }

    /// The name of the card.
    pub fn name(self) -> String {
        display_kind_name(self.kind())
    }

    /// The feature that it turns on, where it is one.
    pub fn feature(self) -> Option<Feature> {
        Some(match self {
            Self::Mic => Feature::MicInput,
            Self::Speaker => Feature::Listening,
            Self::ChatReading => Feature::ChatReading,
            Self::Translation => Feature::Translation,
            Self::Speech => Feature::Tts,
            Self::VoiceChanger => Feature::Rvc,
            Self::Chatbox | Self::Captions | Self::Files => return None,
        })
    }
}

/// Why one press does not make messages go to VRChat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatBlock {
    /// The workflow sends nothing there.
    NotUsed,
    /// The node of the workflow waits for its consent, which is given in the graph.
    Node,
    /// They were never turned on: the setting asks before the first time.
    Setting,
}

/// Whether messages go to VRChat, or why a press does not turn that on. `runs` is the workflow that
/// is applied, and else the default one.
///
/// Only the setting turns it on for the first time, and only the graph gives the consent of a node.
pub(crate) fn chat(config: &Config, default: &Project, runs: &Project) -> Result<bool, ChatBlock> {
    if !["mic_chatbox", "chat_chatbox"].iter().any(|route| route_enabled(default, runs, route)) {
        let asks = runs.graph.nodes.iter().any(|node| node.kind == Io::Chatbox.kind() && !node.consent_confirmed());
        return Err(if asks { ChatBlock::Node } else { ChatBlock::NotUsed });
    }
    let on = config.read(keys::SEND_MESSAGE_TO_VRC);
    if on || config.read(keys::SEND_MESSAGE_TO_VRC_CONFIRMED) { Ok(on) } else { Err(ChatBlock::Setting) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IoState {
    Off,
    /// On its way on or off.
    Moving,
    On,
    Failed,
    /// Something it needs is missing.
    Blocked,
}

pub(crate) fn on_or_off(on: bool) -> (IoState, String) {
    if on { (IoState::On, words::STATE_ON.to_string()) } else { (IoState::Off, words::STATE_OFF.to_string()) }
}

pub(crate) fn moving(starts: bool) -> (IoState, String) {
    (IoState::Moving, if starts { safeguard::STARTING } else { safeguard::STOPPING }.to_string())
}

/// The state of a feature and its words. `starting`: it was turned on and does not run yet.
/// `failed`: why it does not run.
pub(crate) fn state_of(view: &SwitchView, starting: bool, failed: Option<String>) -> (IoState, String) {
    if view.pending {
        moving(view.starting)
    } else if let Some(why) = failed {
        (IoState::Failed, why)
    } else if view.on && starting {
        moving(true)
    } else if let Some(block) = &view.block {
        (IoState::Blocked, block.words())
    } else {
        on_or_off(view.on)
    }
}

/// Between the edge of a cell and the ground of its button: two that are on stay apart.
const INSET: f32 = 1.0;
/// How strong an icon is while something it needs is missing.
const FAINT: f32 = 0.4;

/// The groups shown on the desktop: inputs, translation between them, then outputs.
pub(crate) const GROUPS: [&[Io]; 3] = [
    &Io::INPUTS,
    &[Io::Translation],
    &[Io::Chatbox, Io::Speech, Io::VoiceChanger, Io::Captions, Io::Files],
];

/// An input or an output, as its icon button shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IoLight {
    pub io: Io,
    pub name: String,
    pub state: IoState,
    pub words: String,
    /// It runs now. What is on may still wait for its input.
    pub live: bool,
    pub disabled: bool,
}

/// Everything the desktop IO icon strip reads, shared by the control panel and the main window's
/// bottom bar.
#[derive(Clone, Copy)]
pub(crate) struct IoStripInputs<'a> {
    pub ready: bool,
    pub switches: &'a [SwitchView],
    pub explained: Option<Feature>,
    pub switch_refusal: Option<&'a PanelRefusal>,
    pub chat: Option<ChatView<'a>>,
    pub caption_overlay: Option<bool>,
    pub waiting_for_logs: bool,
    pub audience: Option<&'a LiveAudienceSummary>,
    pub files: Option<&'a (IoState, String)>,
    pub current_page: Option<crate::settings_frame::PageId>,
}

/// The reason a feature is blocked, avoiding telling the user to open the page they are already on.
pub(crate) fn block_words(feature: Feature, block: &crate::feature_switches::Block, current_page: Option<crate::settings_frame::PageId>) -> String {
    if current_page == Some(block.page(feature)) && block.reason == "asr_engine" {
        return astarot_i18n::keys::cpui::first_run::REASON_ASR_ENGINE.to_string();
    }
    block.words()
}

/// Why a press does not make messages go to VRChat, and what does.
pub(crate) fn chat_words(block: ChatBlock) -> String {
    match block {
        ChatBlock::NotUsed => String::new(),
        ChatBlock::Node => tr!(companion::CHAT_NODE_FIRST, name = Io::Chatbox.name()).to_string(),
        ChatBlock::Setting => tr!(companion::CHAT_FIRST, setting = send_message_to_vrc::LABEL.to_string()).to_string(),
    }
}

/// The files that the applied workflow saves, and what is told of those saved before. Nothing
/// where there are none.
pub(crate) fn files_state(projects: &Projects) -> Option<(IoState, String)> {
    if projects.saving.is_some() {
        return Some((IoState::On, flow_text::FILE_LIVE.to_string()));
    }
    let failed = projects.file_problems.first().cloned()
        .or_else(|| projects.incomplete.then(|| flow_text::FILE_INCOMPLETE.to_string()))
        .or_else(|| projects.saving_notice.filter(|notice| is_failure(*notice)).map(|notice| notice.to_string()));
    if let Some(why) = failed {
        return Some((IoState::Failed, why));
    }
    if let Some(update) = projects.file_updates.first() {
        return Some((IoState::Off, update.clone()));
    }
    projects.active.as_ref().filter(|project| project.has_files())
        .map(|_| (on_or_off(false).0, companion::FILES_OFF.to_string()))
}

impl IoStripInputs<'_> {
    fn is_live(&self, io: Io) -> bool {
        self.audience.is_some_and(|live| match io {
            Io::Mic => live.mic_live,
            Io::Speaker => live.listening_live,
            Io::ChatReading => live.ocr_live,
            Io::Translation => live.translation_live,
            Io::Chatbox => live.mic_chatbox_live || live.manual_chat_live,
            Io::Speech => live.tts_live,
            Io::VoiceChanger => live.rvc_live,
            Io::Captions => live.captions_live,
            Io::Files => live.recording_files.is_some(),
        })
    }

    /// Nothing for what the workflow does not use, unless it is on or there is something to say of it.
    fn light(&self, io: Io, current: Option<&Project>) -> Option<IoLight> {
        let light = |name: String, (state, words): (IoState, String)| IoLight { io, name, state, words, live: self.is_live(io), disabled: !self.ready };
        let used = |kinds: &[&str]| current.is_none_or(|project| uses(project, kinds));
        if let Some(feature) = io.feature() {
            let view = self.switches.iter().find(|view| view.feature == feature)?;
            let refused = self.switch_refusal.filter(|refusal| refusal.feature == Some(feature) && !view.on).map(|refusal| refusal.words.clone());
            let failed = refused.or_else(|| self.audience?.failed.iter().find(|(failed, _)| *failed == feature).map(|(_, why)| why.clone()));
            let told = failed.is_some() || self.explained == Some(feature);
            if !(used(feature_kinds(feature)) || view.on || view.pending || told) {
                return None;
            }
            let starting = self.audience.is_some_and(|audience| audience.starting.contains(&feature));
            let (state, mut words) = state_of(view, starting, failed);
            if state == IoState::Blocked && let Some(block) = &view.block {
                words = block_words(feature, block, self.current_page);
            }
            let held = self.waiting_for_logs && view.starts_capture();
            if held {
                words = astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string();
            } else if let Some(status) = view.status.filter(|_| state == IoState::On) {
                words = status.to_string();
            }
            return Some(IoLight { disabled: !self.ready || held || !view.pressable(), ..light(feature.label().to_string(), (state, words)) });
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
                Some(IoLight { disabled: !self.ready || chat.asked.is_some(), ..light(io.name(), state) })
            }
            Io::Captions => {
                let shown = self.caption_overlay.filter(|_| used(&[io.kind()]))?;
                Some(light(io.name(), on_or_off(shown)))
            }
            _ => Some(light(flow_text::STOP_FILES.to_string(), self.files?.clone())),
        }
    }

    pub(crate) fn groups(&self, current: Option<&Project>) -> Vec<Vec<IoLight>> {
        GROUPS.iter()
            .map(|group| group.iter().filter_map(|io| self.light(*io, current)).collect::<Vec<_>>())
            .filter(|group| !group.is_empty())
            .collect()
    }
}

/// Draws one IO icon toggle (or button for [`Io::Files`]) inside a square of side `cell`, painting
/// the card icon of size `icon` over the control ground on `surface`. Returns the response and
/// whether it was activated this frame.
pub(crate) fn paint_io_button(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    light: &IoLight,
    cell: f32,
    icon: f32,
    surface: Color,
    disabled: bool,
) -> (Response, bool) {
    let p = theme.palette;
    let (_, hue) = kind_visual(light.io.kind(), theme);
    let (ink, mark) = indicator_style(theme, light.io, light.state, light.live);
    let base = ui.theme();
    let disabled = disabled || light.disabled;
    // What is changing right now is not pressable either, and its mark says so.
    let ink = if disabled && light.state != IoState::Moving { ink.alpha(base.disabled_opacity) } else { ink };
    let on = light.state == IoState::On;
    let mark = mark.map(|mark| (mark, mark_turn(ui, theme, mark)));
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
                    ui.button("").ghost().w_fill().disabled(disabled).aria_label(&light.name).aria_description(&light.words).response()
                } else {
                    ui.toggle(&mut pressed, "").self_stretch().disabled(disabled).aria_label(&light.name).aria_description(&light.words).response()
                }
            })
        });
        let under = if on { segal_cpui::tint_over(tint, surface) } else { surface };
        ui.canvas(cell, cell).pointer_events_none().paint(|painter| {
            paint_io_icon(painter, theme, light.io.kind(), (cell * 0.5, cell * 0.5), icon, ink, mark, under);
        });
        response
    });
    // Over the icons: under them are the reasons and the other workflows (or the edge of the window).
    segal_cpui::tooltip(ui, theme, &response, [light.name.as_str(), light.words.as_str()].join("\n")).side(Side::Top);
    let activated = !disabled && if opens { response.clicked() } else { response.changed() };
    (response, activated)
}

fn indicator_style(theme: &SegalTheme, io: Io, state: IoState, live: bool) -> (Color, Option<ItemMark>) {
    let p = theme.palette;
    let (_, hue) = kind_visual(io.kind(), theme);
    match state {
        IoState::On => (hue, live.then_some(ItemMark::Running)),
        IoState::Off => (p.secondary_text, None),
        IoState::Blocked => (p.secondary_text.alpha(FAINT), None),
        IoState::Moving => (hue, Some(ItemMark::Starting)),
        IoState::Failed => (p.secondary_text, Some(ItemMark::Failed)),
    }
}

/// Read-only counterpart of a bottom-bar switch. Focus exposes the same text as hover.
pub(crate) fn indicator(ui: &mut Ui<'_>, theme: &SegalTheme, io: Option<Io>, state: IoState, label: String) -> Response {
    let side = ui.theme().control_height;
    let icon = side * 0.55;
    let (ink, mark) = io.map_or((theme.palette.secondary_text, None), |io| indicator_style(theme, io, state, true));
    let mark = mark.map(|mark| (mark, mark_turn(ui, theme, mark)));
    let shown = ui.canvas(side, side).focusable().aria_role(cpui::accesskit::Role::Image).aria_label(&label).paint(|p| {
        if let Some(io) = io {
            paint_io_icon(p, theme, io.kind(), (side / 2., side / 2.), icon, ink, mark, theme.palette.surface);
        } else {
            let inset = (side - icon) / 2.;
            p.icon(cpui::IconName::List, cpui::Rect::new(inset, inset, icon, icon), ink);
        }
    });
    segal_cpui::tooltip(ui, theme, &shown, &label);
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_switches::Block;

    #[test]
    fn a_state_says_what_the_user_can_do_about_it_first() {
        let _language = astarot_i18n::testing::use_language("ja");
        let off = SwitchView { feature: Feature::MicInput, on: false, pending: false, starting: false, waiting: false, block: None, status: None, level: None };
        let on = SwitchView { on: true, ..off.clone() };
        let state = |view: &SwitchView, starting, failed: Option<&str>| state_of(view, starting, failed.map(str::to_owned));
        assert_eq!(state(&off, false, None), (IoState::Off, "オフ".into()));
        assert_eq!(state(&on, false, None), (IoState::On, "オン".into()));
        assert_eq!(state(&on, true, None), (IoState::Moving, "起動中".into()));
        // A press on its way is told before why the last one failed.
        let start = SwitchView { pending: true, starting: true, ..off.clone() };
        assert_eq!(state(&start, false, Some("古い失敗")), (IoState::Moving, "起動中".into()));
        assert_eq!(state(&SwitchView { starting: false, ..start }, false, None), (IoState::Moving, "停止中".into()));
        let block = Block { reason: "asr_engine".into(), action: None, missing: Vec::new(), budget: None };
        let blocked = SwitchView { block: Some(block), ..off };
        assert_eq!(state(&blocked, false, Some("マイクが見つかりません")), (IoState::Failed, "マイクが見つかりません".into()));
        let (state, words) = state(&blocked, false, None);
        assert_eq!(state, IoState::Blocked);
        assert!(words.contains("音声認識エンジン"), "{words}");
    }
}
