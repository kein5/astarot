//! The quick settings of the control panel: the few settings worth changing in the middle of a
//! conversation, without opening the settings.
//!
//! They are the shipping app's quick settings menu (`RightSideComponents.tsx`) as far as they
//! apply here: VRC mic mute sync, the caption overlay and Always on top. The button that opens
//! them says how many are on, as there.
//!
//! Always on top is one setting (`ENABLE_FOREGROUND`) for the app's windows: the control panel,
//! which is what stays open during a conversation, and the settings.
//!
//! Each is a setting the core keeps: the switch shows the core's value, a press asks the core,
//! and a refusal is said in the words of its code.

use astarot_core::config::keys;
use astarot_i18n::errors;

use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::realtime::RealtimeSnapshot;

/// What the quick settings show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QuickView {
    /// VRC mic mute sync: microphone results are held back while VRChat's microphone is muted.
    pub mute_sync: bool,
    /// A change of it is on its way to the core.
    pub mute_sync_pending: bool,
    /// The caption overlay on the desktop; none where this PC cannot show one.
    pub caption_overlay: Option<bool>,
    /// Always on top: the app's windows stay above the others.
    pub foreground: bool,
}

impl QuickView {
    /// How many of them are on, for the button that opens them.
    pub fn on_count(&self) -> usize {
        usize::from(self.mute_sync) + usize::from(self.caption_overlay == Some(true)) + usize::from(self.foreground)
    }
}

/// The quick settings over a [`CoreLink`].
#[derive(Default)]
pub struct QuickSettings {
    mute_sync: RequestSlot,
    /// What the core refused of the last change, in words.
    refusal: Option<String>,
}

impl QuickSettings {
    pub fn new() -> Self {
        Self::default()
    }

    /// Once a frame: takes the answer to a change on its way.
    pub fn poll(&mut self, link: &CoreLink) {
        if let Some(reply) = self.mute_sync.poll(link)
            && let Err(error) = reply.outcome
        {
            let code = error.error_code().unwrap_or_default().to_owned();
            self.refusal = Some(match errors::notice_key(&code).filter(|key| key.variables().is_empty()) {
                Some(key) => key.to_string(),
                None => errors::unexpected_error_key().message().arg("code", if code.is_empty() { reply.endpoint } else { code }).to_string(),
            });
        }
    }

    /// What the settings are now, from the core's own values.
    pub fn view(&self, link: &CoreLink, realtime: Option<&RealtimeSnapshot>) -> QuickView {
        QuickView {
            mute_sync: link.backend().core().config().read(keys::VRC_MIC_MUTE_SYNC),
            mute_sync_pending: self.mute_sync.is_pending(),
            caption_overlay: realtime.filter(|snap| snap.caption_overlay_available).map(|snap| snap.caption_overlay_enabled),
            foreground: link.backend().core().config().read(keys::ENABLE_FOREGROUND),
        }
    }

    /// VRC mic mute sync was pressed: asks the core for the other value. True when it was sent.
    pub fn toggle_mute_sync(&mut self, link: &CoreLink) -> bool {
        if !link.is_ready() || self.mute_sync.is_pending() {
            return false;
        }
        self.refusal = None;
        let on: bool = link.backend().core().config().read(keys::VRC_MIC_MUTE_SYNC);
        self.mute_sync.send(link, &endpoint::set_enabled("vrc_mic_mute_sync", !on), None);
        true
    }

    /// Why the last change was refused, until the next change.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_counts_what_is_on_and_leaves_out_what_this_pc_cannot_show() {
        assert_eq!(QuickView::default().on_count(), 0);
        assert_eq!(QuickView { mute_sync: true, caption_overlay: Some(true), ..QuickView::default() }.on_count(), 2);
        assert_eq!(QuickView { mute_sync: false, caption_overlay: Some(false), ..QuickView::default() }.on_count(), 0);
        assert_eq!(QuickView { mute_sync: true, caption_overlay: None, ..QuickView::default() }.on_count(), 1);
        assert_eq!(QuickView { mute_sync: true, caption_overlay: Some(true), foreground: true, ..QuickView::default() }.on_count(), 3);
    }
}
