//! The inputs and the outputs that one press turns on or off, and how each of them is now. The
//! launcher inside VR and the control panel show them as icons.
use astarot_core::config::{Config, keys};
use astarot_core::controller::messages::plan::Project;
use astarot_i18n::keys::cpui::safeguard;
use astarot_i18n::keys::vr_pages as words;

use crate::feature_switches::{Feature, SwitchView};
use crate::node_graph::catalog::display_kind_name;
use crate::node_graph::route_enabled;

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
