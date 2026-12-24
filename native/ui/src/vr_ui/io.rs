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

use crate::feature_switches::{Feature, FeatureSwitches, SwitchInputs};
use crate::io_switch::{ChatBlock, moving, on_or_off, state_of};
use crate::node_graph::LiveAudienceSummary;
use crate::realtime::RealtimeController;
use crate::setting_rows::Writes;
use crate::settings_frame::PageId;

pub(super) use crate::io_switch::{Io, IoState};

/// The change of whether messages go to VRChat, among the [`Writes`].
pub(super) const CHAT: &str = "vr.launcher.chat";

/// [`crate::io_switch::chat`], with the reason in words that send the user to the desktop.
pub(super) fn chat(config: &Config, default: &Project, runs: &Project) -> Result<bool, String> {
    crate::io_switch::chat(config, default, runs).map_err(|block| match block {
        ChatBlock::NotUsed => words::CHAT_NOT_USED.to_string(),
        ChatBlock::Node => tr!(words::CHAT_NODE_FIRST, name = Io::Chatbox.name()).to_string(),
        ChatBlock::Setting => tr!(words::CHAT_FIRST, page = PageId::Vrchat.label().to_string(), setting = send_message_to_vrc::LABEL.to_string()).to_string(),
    })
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
