//! The inputs and the outputs on the launcher. Each has one button, which shows whether it is on and
//! turns it on or off where that stays with the user: the inputs, and the captions in the headset.
//!
//! What reaches other people (the chat, the speech and the changed voice) only shows its state here
//! and is turned on or off on the desktop.
use astarot_core::config::keys;
use astarot_i18n::keys::cpui::safeguard;
use astarot_i18n::keys::vr_pages as words;

use crate::feature_switches::{Feature, FeatureSwitches, SwitchInputs, SwitchView};
use crate::node_graph::LiveAudienceSummary;
use crate::node_graph::catalog::display_kind_name;
use crate::realtime::RealtimeController;
use std::time::Instant;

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

    /// Whether a press here turns it on or off.
    pub fn switches(self) -> bool {
        !matches!(self, Self::Chatbox | Self::Speech | Self::VoiceChanger)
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
            on_or_off(self.audience.mic_chatbox_live || self.audience.manual_chat_live)
        };
        IoView { io, state, words }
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

/// `starting`: it was turned on and does not run yet. `failed`: why it does not run.
fn state_of(view: &SwitchView, starting: bool, failed: Option<String>) -> (IoState, String) {
    if view.pending {
        let words = if view.starting { safeguard::STARTING } else { safeguard::STOPPING };
        (IoState::Moving, words.to_string())
    } else if let Some(why) = failed {
        (IoState::Failed, why)
    } else if view.on && starting {
        (IoState::Moving, safeguard::STARTING.to_string())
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
    fn what_reaches_other_people_has_no_switch_here() {
        let switches = |ios: &[Io]| ios.iter().map(|io| io.switches()).collect::<Vec<_>>();
        assert_eq!(switches(&Io::INPUTS), [true; 3]);
        assert_eq!(switches(&Io::OUTPUTS), [false, false, false, true], "of the outputs, only the captions of one's own");
    }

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
