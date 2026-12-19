//! The "Captions and VR" page of the settings: the captions shown in the VR headset, starting
//! with SteamVR, and the VR UI.
//!
//! The rules are the shipping app's (`Vr.tsx`, `SteamVrAutoLaunch.tsx`, `VrPanelSettings.tsx`):
//!
//! - The two caption overlays of the headset, one line and several lines, are switches of their
//!   own. Turning one on without SteamVR is kept, and it shows once SteamVR runs.
//! - "Start with SteamVR" is a setting SteamVR keeps. Its row is shown only where SteamVR can
//!   start the app (`/get/data/steamvr_auto_launch_supported`), reads what SteamVR holds when the
//!   page is shown and when the core says it changed, and takes no press while SteamVR does not
//!   run or does not answer: it then says which.
//! - The VR UI is a switch; the row that puts its launcher back is shown only while it is on.
//! - What is used in the headset is at the head of the page while the app is used in VR or one
//!   of these is on. Used on the desktop alone, it is kept behind "More settings", with a line
//!   that says so.
//! - Behind "More settings": where each overlay stands and how it looks
//!   ([`caption_look`](crate::caption_look)), showing the translation only, and voice typing.
//! - The desktop captions ([`desktop_captions`](crate::desktop_captions)), where this PC can show
//!   them: the switch is at the head of the page unless the app is used in VR alone and they are
//!   off; where they stand and how they look is behind "More settings".
//!
//! The page changes nothing by being shown: every change is a press.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::vr as text;
use astarot_i18n::tr;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, setting_group, status_readout};
use serde_json::Value;

use crate::caption_look::CaptionLook;
use crate::desktop_captions::DesktopCaptions;
use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::setting_rows::{ButtonRow, SwitchRow, Writes, button_row, switch_row};
use crate::settings_frame::{Environment, PageUi, sections};

/// How long after SteamVR did not answer it is asked again, while the page is shown.
pub const STEAMVR_RETRY: Duration = Duration::from_secs(3);
/// The line the core sends when what SteamVR holds changed, or SteamVR came or went.
const STEAMVR_LINE: &str = "/run/steamvr_auto_launch";

/// Whether SteamVR starts the app, as SteamVR holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamVr {
    /// SteamVR runs and answered: whether it starts the app.
    Available { enabled: bool },
    /// It cannot be read or changed now: `steamvr_not_running`, `steamvr_unreachable` or
    /// `unsupported`.
    Unavailable { reason: String },
}

impl SteamVr {
    /// What the core says of it (`/get/data/steamvr_auto_launch`).
    pub fn parse(value: &Value) -> Option<Self> {
        if value.get("available")?.as_bool()? {
            Some(SteamVr::Available { enabled: value.get("enabled")?.as_bool()? })
        } else {
            Some(SteamVr::Unavailable { reason: value.get("reason").and_then(Value::as_str).unwrap_or_default().to_owned() })
        }
    }

    /// Whether SteamVR starts the app, as far as it is known.
    pub fn is_on(&self) -> bool {
        matches!(self, SteamVr::Available { enabled: true })
    }

    /// Why the setting cannot be changed now, in words; none while it can, and none for a
    /// reason that has no words of its own.
    pub fn blocks(&self) -> Option<String> {
        match self {
            SteamVr::Available { .. } => None,
            SteamVr::Unavailable { reason } => match reason.as_str() {
                "steamvr_not_running" => Some(text::steamvr_auto_launch::STEAMVR_NOT_RUNNING.to_string()),
                "steamvr_unreachable" => Some(text::steamvr_auto_launch::STEAMVR_UNREACHABLE.to_string()),
                _ => None,
            },
        }
    }
}

/// Whether what is used in the headset is at the head of the page: the app is used in VR, or one
/// of these settings is on.
pub fn vr_in_sight(environment: Environment, small_log: bool, large_log: bool, steamvr_on: bool, vr_panel: bool) -> bool {
    environment != Environment::Desktop || small_log || large_log || steamvr_on || vr_panel
}

/// The row of the single-line captions' switch. An avatar's toggle sets the captions through it
/// too: one change on its way at a time, and a refusal shows under the row.
pub const SMALL_LOG_ROW: &str = "vr.overlay_small_log";

/// The page over a [`CoreLink`].
pub struct CaptionsPage {
    writes: Writes,
    /// The look of the two caption overlays.
    look: CaptionLook,
    /// The desktop captions' rows.
    desktop: DesktopCaptions,
    /// Whether SteamVR can start the app on this install; none until the core has answered.
    steamvr_supported: Option<bool>,
    supported_read: RequestSlot,
    /// What SteamVR holds; none until it was read.
    steamvr: Option<SteamVr>,
    steamvr_read: RequestSlot,
    /// Whether what SteamVR holds is to be read: when the page is shown anew, after a change of
    /// it was answered, and when the core said that it changed.
    read_due: bool,
    /// The number of the core's last line about SteamVR that was heard.
    steamvr_seq: u64,
    /// When what SteamVR holds is read again because SteamVR did not answer the last time:
    /// only while the page is shown, and until a read is answered.
    retry_at: Option<Instant>,
    was_ready: bool,
}

impl Default for CaptionsPage {
    fn default() -> Self {
        Self {
            writes: Writes::new(),
            look: CaptionLook::new(),
            desktop: DesktopCaptions::new(),
            steamvr_supported: None,
            supported_read: RequestSlot::new(),
            steamvr: None,
            steamvr_read: RequestSlot::new(),
            // Read the first time the page is shown.
            read_due: true,
            steamvr_seq: 0,
            retry_at: None,
            was_ready: false,
        }
    }
}

impl CaptionsPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether SteamVR can start the app on this install; none until the core has answered.
    pub fn steamvr_supported(&self) -> Option<bool> {
        self.steamvr_supported
    }

    /// Once a frame, whichever page is shown: asks the core once whether SteamVR can start the
    /// app here, so that the search knows whether that row exists before the page is opened.
    pub fn poll_support(&mut self, link: &CoreLink) {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, writes: self.writes.disconnected(), ..Self::default() };
        }
        if !ready {
            return;
        }
        if let Some(reply) = self.supported_read.poll(link)
            && let Ok(answer) = reply.outcome
        {
            self.steamvr_supported = answer.as_bool().or(self.steamvr_supported);
        }
        if self.steamvr_supported.is_none() && !self.supported_read.is_pending() {
            self.supported_read.send(link, &endpoint::get_data("steamvr_auto_launch_supported"), None);
        }
    }

    /// The page is no longer shown: what SteamVR holds is read again when it is shown anew, as
    /// it may have been changed in SteamVR meanwhile, which the core does not say.
    pub fn left(&mut self) {
        self.look.left();
        self.desktop.left();
        self.retry_at = None;
        self.read_due = true;
    }

    pub fn steamvr(&self) -> Option<&SteamVr> {
        self.steamvr.as_ref()
    }

    /// Once a frame while the page is shown: takes the answers and what the core said of
    /// SteamVR, and reads what SteamVR holds once and again after a change. Changes nothing.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        self.poll_support(link);
        if !link.is_ready() {
            return None;
        }
        // The sample text of "Check how it looks", while it is on.
        let sample_wait = self.look.poll(link, config, now);
        self.writes.poll(link);
        if let Some(reply) = self.steamvr_read.poll(link)
            && let Ok(answer) = reply.outcome
        {
            self.steamvr = SteamVr::parse(&answer).or(self.steamvr.take());
        }
        // What the core said by itself since (SteamVR came or went, or its setting changed) is
        // a sign to read again, and not the value: a line and an answer carry nothing that
        // says which of them is newer.
        if let Some(said) = link.latest_push(STEAMVR_LINE).filter(|said| said.seq > self.steamvr_seq) {
            self.steamvr_seq = said.seq;
            self.read_due = true;
        }
        // A change of it that the core has answered, saved or refused: what SteamVR holds now
        // is read. The answer is told also when it came between two frames.
        if self.writes.take_ended(STEAMVR_ROW) {
            self.read_due = true;
        }
        // SteamVR runs and did not answer: nothing tells when it answers again, so it is asked
        // again after a while, for as long as the page is shown and until it has answered.
        let unreachable = matches!(&self.steamvr, Some(SteamVr::Unavailable { reason }) if reason == "steamvr_unreachable");
        if !unreachable || self.steamvr_read.is_pending() {
            self.retry_at = None;
        } else {
            let due = *self.retry_at.get_or_insert(now + STEAMVR_RETRY);
            if now >= due {
                self.retry_at = None;
                self.read_due = true;
            }
        }
        if self.steamvr_supported == Some(true) && self.read_due {
            // A read on its way was sent before the sign: it is given up for a new one.
            self.read_due = false;
            self.steamvr_read.send(link, &endpoint::get_data("steamvr_auto_launch"), None);
        }
        let retry_wait = self.retry_at.map(|due| due.saturating_duration_since(now));
        [sample_wait, retry_wait].into_iter().flatten().min()
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, supported: bool, steamvr: Option<SteamVr>) {
        self.steamvr_supported = Some(supported);
        self.steamvr = steamvr;
        self.read_due = false;
    }

    /// The changes of the rows on their way, for a test that sends or refuses one.
    #[doc(hidden)]
    pub fn writes_mut(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// What the desktop captions' switch was pressed for since the last look, once: its host
    /// hands it to the realtime controller, which opens or closes the caption window.
    pub fn take_desktop_toggle(&mut self) -> Option<bool> {
        self.desktop.take_toggle()
    }

    /// Draws the page. `desktop` is whether the desktop captions are on, where this PC can show
    /// them; none where it cannot.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        desktop: Option<bool>,
        now: Instant,
    ) {
        let small_log: bool = config.read(keys::OVERLAY_SMALL_LOG);
        let large_log: bool = config.read(keys::OVERLAY_LARGE_LOG);
        let vr_panel: bool = config.read(keys::OVERLAY_VR_PANEL);
        let steamvr_on = self.steamvr.as_ref().is_some_and(SteamVr::is_on);
        let in_sight = vr_in_sight(page.usage().environment, small_log, large_log, steamvr_on, vr_panel);
        if in_sight {
            self.headset(ui, theme, page, config, link);
        }
        // The desktop captions are at the head of the page unless the app is used in VR alone
        // and they are off.
        let ready = link.is_some_and(CoreLink::is_ready);
        let desktop_in_sight = page.usage().environment != Environment::Vr || desktop == Some(true);
        if let Some(on) = desktop
            && desktop_in_sight
        {
            self.desktop.show_switch(ui, theme, page, on, ready);
        }
        page.advanced(ui, |ui, page| {
            if !in_sight {
                // Used on the desktop alone: what belongs to the headset is kept here.
                let kept = [text::vr_fold::TITLE.to_string(), text::vr_fold::STATUS.to_string()].join(" · ");
                status_readout(ui, theme, ReadoutTone::Info, &kept);
                self.headset(ui, theme, page, config, link);
            }
            if let Some(on) = desktop {
                if !desktop_in_sight {
                    self.desktop.show_switch(ui, theme, page, on, ready);
                }
                // Where the desktop captions stand and how they look.
                self.desktop.show_look(ui, theme, page, config, link, &mut self.writes);
            }
            // Where each overlay stands and how it looks.
            self.look.show(ui, theme, page, config, link, &mut self.writes, now);
            let writes = &mut self.writes;
            page.section(ui, sections::VR_COMMON, |ui, page| {
                setting_group(ui, theme, &tr!(text::COMMON_SETTINGS).to_string(), |ui| {
                    switch_row(
                        ui,
                        theme,
                        page,
                        writes,
                        link,
                        SwitchRow {
                            id: "vr.overlay_show_only_translated_messages",
                            label: text::overlay_show_only_translated_messages::LABEL,
                            description: None,
                            on: config.read(keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES),
                            name: "overlay_show_only_translated_messages",
                            blocked: None,
                        },
                    );
                    switch_row(
                        ui,
                        theme,
                        page,
                        writes,
                        link,
                        SwitchRow {
                            id: "vr.voice_typing_mode",
                            label: text::voice_typing_mode::LABEL,
                            description: Some(text::voice_typing_mode::DESC),
                            on: config.read(keys::ENABLE_CLIPBOARD),
                            // The setting's endpoints name it after what it uses.
                            name: "clipboard",
                            blocked: None,
                        },
                    );
                });
            });
        });
    }

    /// What is used in the headset: the caption overlays, starting with SteamVR, and the VR UI.
    fn headset(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let writes = &mut self.writes;
        page.section(ui, sections::VR_CAPTIONS, |ui, page| {
            setting_group(ui, theme, &tr!(text::SECTION_LABEL_OVERLAY).to_string(), |ui| {
                for (id, label, key, name) in [
                    (SMALL_LOG_ROW, text::OVERLAY_ENABLE_SINGLE, keys::OVERLAY_SMALL_LOG, "overlay_small_log"),
                    ("vr.overlay_large_log", text::OVERLAY_ENABLE_MULTI, keys::OVERLAY_LARGE_LOG, "overlay_large_log"),
                ] {
                    switch_row(ui, theme, page, writes, link, SwitchRow { id, label, description: None, on: config.read(key), name, blocked: None });
                }
            });
        });

        // Only where SteamVR can start the app: the row never comes or goes while the app runs.
        if self.steamvr_supported == Some(true) {
            let steamvr = self.steamvr.clone();
            page.section(ui, sections::VR_STEAMVR, |ui, page| {
                setting_group(ui, theme, &tr!(text::SECTION_LABEL_STEAMVR).to_string(), |ui| {
                    let blocked = steamvr.as_ref().and_then(SteamVr::blocks);
                    let on = steamvr.as_ref().is_some_and(SteamVr::is_on);
                    // Until SteamVR was read, and while it cannot be changed, the switch takes no
                    // press; a reason that has no words still blocks it.
                    let can_change = matches!(steamvr, Some(SteamVr::Available { .. }));
                    let blocked = blocked.or_else(|| (!can_change).then(String::new));
                    switch_row(
                        ui,
                        theme,
                        page,
                        writes,
                        link,
                        SwitchRow {
                            id: STEAMVR_ROW,
                            label: text::steamvr_auto_launch::LABEL,
                            description: Some(text::steamvr_auto_launch::DESC),
                            on,
                            name: "steamvr_auto_launch",
                            blocked: blocked.as_deref(),
                        },
                    );
                });
            });
        }

        let vr_panel: bool = config.read(keys::OVERLAY_VR_PANEL);
        let mut reset = false;
        page.section(ui, sections::VR_PANEL, |ui, page| {
            setting_group(ui, theme, &tr!(text::SECTION_LABEL_VR_PANEL).to_string(), |ui| {
                switch_row(
                    ui,
                    theme,
                    page,
                    writes,
                    link,
                    SwitchRow {
                        id: "vr.overlay_vr_panel",
                        label: text::vr_panel::LABEL,
                        description: Some(text::vr_panel::DESC),
                        on: vr_panel,
                        name: "overlay_vr_panel",
                        blocked: None,
                    },
                );
                // The launcher is put back only while there is one.
                if vr_panel {
                    reset = button_row(
                        ui,
                        theme,
                        page,
                        writes,
                        ready,
                        ButtonRow {
                            id: "vr.reset_launcher",
                            label: text::vr_panel::reset_launcher::LABEL,
                            description: Some(text::vr_panel::reset_launcher::DESC),
                            button: astarot_i18n::keys::common::RESET_TO_DEFAULT,
                            blocked: None,
                        },
                    );
                }
            });
        });
        if reset && let Some(link) = link {
            writes.send(link, "vr.reset_launcher", &endpoint::run("vr_launcher_reset"), None);
            ui.request_repaint();
        }
    }
}

/// The id of the "Start with SteamVR" row.
const STEAMVR_ROW: &str = "vr.steamvr_auto_launch";

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_steamvr_holds_is_read_with_why_it_cannot_be_changed() {
        let _language = astarot_i18n::testing::use_language("en");
        let on = SteamVr::parse(&json!({ "available": true, "enabled": true })).expect("a state");
        assert!(on.is_on());
        assert_eq!(on.blocks(), None);
        let off = SteamVr::parse(&json!({ "available": true, "enabled": false })).expect("a state");
        assert!(!off.is_on() && off.blocks().is_none());

        let stopped = SteamVr::parse(&json!({ "available": false, "reason": "steamvr_not_running", "enabled": null })).expect("a state");
        assert!(!stopped.is_on());
        assert_eq!(stopped.blocks().as_deref(), Some("Start SteamVR to change this."));
        let silent = SteamVr::parse(&json!({ "available": false, "reason": "steamvr_unreachable", "enabled": null })).expect("a state");
        assert!(silent.blocks().is_some_and(|words| words.contains("did not answer")));
        // A reason without words of its own says nothing, and is still no state to change.
        let other = SteamVr::parse(&json!({ "available": false, "reason": "unsupported", "enabled": null })).expect("a state");
        assert_eq!(other.blocks(), None);
        assert!(matches!(other, SteamVr::Unavailable { .. }));
        // An answer that is no state is not taken for one.
        assert_eq!(SteamVr::parse(&json!({ "enabled": true })), None);
        assert_eq!(SteamVr::parse(&json!({ "available": true })), None);
    }

    #[test]
    fn the_headsets_settings_are_in_sight_in_vr_or_while_one_of_them_is_on() {
        assert!(vr_in_sight(Environment::Vr, false, false, false, false));
        assert!(vr_in_sight(Environment::Both, false, false, false, false));
        assert!(!vr_in_sight(Environment::Desktop, false, false, false, false));
        for on in 0..4 {
            assert!(vr_in_sight(Environment::Desktop, on == 0, on == 1, on == 2, on == 3), "{on}");
        }
    }
}
