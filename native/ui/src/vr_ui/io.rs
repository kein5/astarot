//! The inputs and the outputs on the launcher. Each has one button, which shows whether it is on and
//! turns it on or off.
//!
//! What the desktop asks before it is turned on for the first time is asked there alone, and a
//! press here says so.
use std::time::Instant;

use astarot_core::config::{Config, keys};
use astarot_core::controller::messages::plan::Project;
use astarot_i18n::keys::config_page::others::send_message_to_vrc;
use astarot_i18n::keys::cpui::safeguard;
use astarot_i18n::keys::vr_pages as words;
use astarot_i18n::tr;

use crate::feature_switches::{Feature, FeatureSwitches, SwitchInputs, SwitchView};
use crate::node_graph::LiveAudienceSummary;
use crate::node_graph::catalog::display_kind_name;
use crate::node_graph::route_enabled;
use crate::realtime::RealtimeController;
use crate::setting_rows::Writes;
use crate::settings_frame::PageId;

/// The change of whether messages go to VRChat, among the [`Writes`].
pub(super) const CHAT: &str = "vr.launcher.chat";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Io {
    Mic,
    Speaker,
    ChatReading,
    Chatbox,
    Speech,
    VoiceChanger,
    Captions,
}

impl Io {
    pub const INPUTS: [Self; 3] = [Self::Mic, Self::Speaker, Self::ChatReading];
    pub const OUTPUTS: [Self; 4] = [Self::Chatbox, Self::Speech, Self::VoiceChanger, Self::Captions];

    /// The kind of the card that has the same icon and name.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Mic => "core.mic",
            Self::Speaker => "core.speaker",
            Self::ChatReading => "core.ocr",
            Self::Chatbox => "core.chatbox",
            Self::Speech => "core.tts",
            Self::VoiceChanger => "core.rvc",
            Self::Captions => "core.caption",
        }
    }

    pub fn name(self) -> String {
        display_kind_name(self.kind())
    }

    /// The switch of the control panel that turns it on, where it has one.
    pub fn feature(self) -> Option<Feature> {
        Some(match self {
            Self::Mic => Feature::MicInput,
            Self::Speaker => Feature::Listening,
            Self::ChatReading => Feature::ChatReading,
            Self::Speech => Feature::Tts,
            Self::VoiceChanger => Feature::Rvc,
            Self::Chatbox | Self::Captions => return None,
        })
    }
}

/// Whether messages go to VRChat, or why a press here does not turn that on. `runs` is the workflow
/// that is applied, and else the default one.
///
/// Only the desktop turns it on for the first time, and only there is the consent of a node given.
pub(super) fn chat(config: &Config, default: &Project, runs: &Project) -> Result<bool, String> {
    if !["mic_chatbox", "chat_chatbox"].iter().any(|route| route_enabled(default, runs, route)) {
        let asks = runs.graph.nodes.iter().any(|node| node.kind == Io::Chatbox.kind() && !node.consent_confirmed());
        return Err(if asks { tr!(words::CHAT_NODE_FIRST, name = Io::Chatbox.name()).to_string() } else { words::CHAT_NOT_USED.to_string() });
    }
    let on = config.read(keys::SEND_MESSAGE_TO_VRC);
    if on || config.read(keys::SEND_MESSAGE_TO_VRC_CONFIRMED) {
        Ok(on)
    } else {
        Err(tr!(words::CHAT_FIRST, page = PageId::Vrchat.label().to_string(), setting = send_message_to_vrc::LABEL.to_string()).to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IoState {
    Off,
    /// On its way on or off.
    Moving,
    On,
    Failed,
    /// Something it needs is missing.
    Blocked,
}

/// How an input or an output is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IoView {
    pub io: Io,
    pub state: IoState,
    /// The state in words.
    pub words: String,
}

/// What the views are read from.
pub(super) struct Reading<'a> {
    pub controller: &'a RealtimeController,
    pub switches: &'a FeatureSwitches,
    pub inputs: &'a SwitchInputs<'a>,
    pub audience: &'a LiveAudienceSummary,
    pub writes: &'a Writes,
    /// What [`chat`] says.
    pub chat: Result<bool, String>,
    pub captions_hidden: bool,
    pub offline: bool,
    pub now: Instant,
}

impl Reading<'_> {
    pub fn all(&self) -> Vec<IoView> {
        Io::INPUTS.into_iter().chain(Io::OUTPUTS).map(|io| self.view(io)).collect()
    }

    fn view(&self, io: Io) -> IoView {
        let (state, words) = if self.offline {
            (IoState::Blocked, safeguard::UNKNOWN.to_string())
        } else if let Some(feature) = io.feature() {
            self.feature(feature)
        } else if io == Io::Captions {
            self.captions()
        } else {
            self.chat()
        };
        IoView { io, state, words }
    }

    fn chat(&self) -> (IoState, String) {
        match (&self.chat, self.writes.refusal(CHAT)) {
            (Err(why), _) => (IoState::Blocked, why.clone()),
            (Ok(_), Some(why)) => (IoState::Failed, why.to_owned()),
            (Ok(on), None) if self.writes.is_pending(CHAT) => moving(self.writes.switch_value(CHAT, *on)),
            (Ok(on), None) => on_or_off(*on),
        }
    }

    fn feature(&self, feature: Feature) -> (IoState, String) {
        let view = self.switches.view(feature, self.inputs, self.now);
        let failed = self.audience.failed.iter().find(|(failed, _)| *failed == feature).map(|(_, why)| why.clone());
        // A refused press is over once it is on in another way.
        let refused = || self.switches.refusal().filter(|refusal| refusal.feature == feature && !view.on).map(|refusal| refusal.words());
        state_of(&view, self.audience.starting.contains(&feature), failed.or_else(refused))
    }

    fn captions(&self) -> (IoState, String) {
        let config = self.controller.config();
        if !config.read(keys::OVERLAY_SMALL_LOG) && !config.read(keys::OVERLAY_LARGE_LOG) {
            (IoState::Off, words::CAPTIONS_OFF.to_string())
        } else if self.captions_hidden {
            (IoState::Off, words::CAPTIONS_HIDDEN.to_string())
        } else {
            (IoState::On, words::CAPTIONS_SHOWN.to_string())
        }
    }
}

fn on_or_off(on: bool) -> (IoState, String) {
    if on { (IoState::On, words::STATE_ON.to_string()) } else { (IoState::Off, words::STATE_OFF.to_string()) }
}

fn moving(starts: bool) -> (IoState, String) {
    (IoState::Moving, if starts { safeguard::STARTING } else { safeguard::STOPPING }.to_string())
}

/// `starting`: it was turned on and does not run yet. `failed`: why it does not run.
fn state_of(view: &SwitchView, starting: bool, failed: Option<String>) -> (IoState, String) {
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
