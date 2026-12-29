//! The VRChat page of the settings: whether messages go to VRChat's chatbox, whether a VRChat
//! that takes them is found, and how the app works with VRChat.
//!
//! The rules are the shipping app's (`Vrchat.tsx`, `SharedItems.tsx`, `VrchatPresence.tsx`):
//!
//! - The page starts with whether a message sent now can arrive: a VRChat with OSC enabled is
//!   looked for when the page is shown and every five seconds while it stays shown
//!   (`/get/data/vrchat_osc_presence`). It is not asked while sending is off, while the check is
//!   off or while OSCQuery is off; the readout then says which of them it is.
//! - The switches are plain settings: sending, sending the translation only, the notification
//!   sound, forwarding what is heard, the mute sync and the check itself.
//! - The two message formats, of what is sent and of what is forwarded, are edited with a
//!   preview ([`message_format`](crate::message_format)).
//! - VRC mic mute sync needs OSC reception. While the core says it is not ready
//!   (`/run/enable_osc_query`), the switch takes no press and says why.
//! - What is set on another page is named with the way there: the OSC destination, the speech
//!   output and chat reading. A way is shown only once its page has what it leads to: the host
//!   says so for each page, and until then none is shown.
//!
//! The page changes nothing by being shown: every change is a press.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::common::warning_labels;
use astarot_i18n::keys::config_page::{others as text, side_menu_labels, vrchat as page_text};
use astarot_i18n::keys::vrchat_presence as presence_text;
use astarot_i18n::tr;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, text_link};
use serde_json::Value;

use astarot_core::dispatch::CoreCommand;
use crate::core_link::{CoreLink, Push, RequestSlot};
use crate::message_format::{FormatEditor, FormatKind};
use crate::setting_rows::{SwitchRow, Writes, page_pointer, switch_row};
use crate::settings_frame::{PageId, PageUi, sections};

/// How often VRChat is looked for while the page is shown.
pub const PRESENCE_EVERY: Duration = Duration::from_millis(5000);
/// The line the core sends when OSC reception becomes ready or stops being ready.
const OSC_QUERY_LINE: &str = "/run/enable_osc_query";

/// What the readout at the head of the page says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Sending to VRChat is off: nothing would be sent.
    SendingOff,
    /// The check is off: messages are sent without it.
    CheckOff,
    /// OSCQuery is off, so VRChat cannot be looked for.
    OscQueryOff,
    /// Asked, not answered yet.
    Checking,
    Found,
    NotFound,
    /// The destination is another machine, or OSC reception has not started.
    Unknown,
}

impl Presence {
    /// What holds now: the settings that rule the check out first, then the core's answer.
    pub fn of(sending: bool, check: bool, osc_query: bool, answer: Option<&str>) -> Self {
        match (sending, check, osc_query, answer) {
            (false, ..) => Presence::SendingOff,
            (_, false, ..) => Presence::CheckOff,
            (_, _, false, _) => Presence::OscQueryOff,
            (.., Some("found")) => Presence::Found,
            (.., Some("not_found")) => Presence::NotFound,
            (.., Some(_)) => Presence::Unknown,
            (.., None) => Presence::Checking,
        }
    }

    /// Whether the core is asked: only while nothing rules the check out.
    pub fn is_asked(self) -> bool {
        !matches!(self, Presence::SendingOff | Presence::CheckOff | Presence::OscQueryOff)
    }

    pub fn tone(self) -> ReadoutTone {
        match self {
            Presence::Found => ReadoutTone::Active,
            Presence::NotFound => ReadoutTone::Warning,
            _ => ReadoutTone::Info,
        }
    }

    pub fn words(self) -> String {
        match self {
            Presence::SendingOff => presence_text::SENDING_OFF,
            Presence::CheckOff => presence_text::CHECK_OFF,
            Presence::OscQueryOff => presence_text::OSC_QUERY_OFF,
            Presence::Checking => presence_text::CHECKING,
            Presence::Found => presence_text::FOUND,
            Presence::NotFound => presence_text::NOT_FOUND,
            Presence::Unknown => presence_text::UNKNOWN,
        }
        .to_string()
    }
}

/// Whether OSC reception is ready, as the core last said, and why not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OscReception {
    /// None until the core has said.
    pub ready: Option<bool>,
    /// Why it is not ready: `turned_off`, `remote_destination` or `setup_failed`.
    pub reason: Option<String>,
}

impl OscReception {
    /// Takes what a line of the core's says of it. A line that does not say it changes nothing.
    fn take(&mut self, push: &Push) {
        if push.endpoint == OSC_QUERY_LINE
            && let Some(ready) = push.result.get("data").and_then(Value::as_bool)
        {
            self.ready = Some(ready);
            self.reason = push.result.get("reason").and_then(Value::as_str).filter(|_| !ready).map(str::to_owned);
        }
    }

    /// Why the mute sync cannot be changed now, in words; none while reception is ready or the
    /// core has not said.
    pub fn blocks_mute_sync(&self) -> Option<String> {
        if self.ready != Some(false) {
            return None;
        }
        let key = match self.reason.as_deref() {
            Some("remote_destination") => warning_labels::UNABLE_TO_USE_OSC_QUERY_REMOTE,
            Some("turned_off") => warning_labels::UNABLE_TO_USE_OSC_QUERY_OFF,
            _ => warning_labels::UNABLE_TO_USE_OSC_QUERY,
        };
        Some(key.to_string())
    }
}

/// The page over a [`CoreLink`].
pub struct VrchatPage {
    writes: Writes,
    send_format: FormatEditor,
    received_format: FormatEditor,
    /// The core's last answer about VRChat; none until it has answered.
    presence: Option<String>,
    presence_read: RequestSlot,
    asked: Option<Instant>,
    reception: OscReception,
    /// The pages whose way from here is shown: the ones that have what the way leads to.
    offered: Vec<PageId>,
    was_ready: bool,
}

impl Default for VrchatPage {
    fn default() -> Self {
        Self {
            writes: Writes::new(),
            send_format: FormatEditor::new(FormatKind::Send),
            received_format: FormatEditor::new(FormatKind::Received),
            presence: None,
            presence_read: RequestSlot::new(),
            asked: None,
            reception: OscReception::default(),
            offered: Vec::new(),
            was_ready: false,
        }
    }
}

impl VrchatPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// What the readout says now.
    pub fn presence(&self, config: &Config) -> Presence {
        Presence::of(
            config.read(keys::SEND_MESSAGE_TO_VRC),
            config.read(keys::VRCHAT_PRESENCE_CHECK),
            config.read(keys::OSC_QUERY),
            self.presence.as_deref(),
        )
    }

    pub fn reception(&self) -> &OscReception {
        &self.reception
    }

    /// Once a frame while the page is shown: takes the answers, reads what the core said of OSC
    /// reception, and looks for VRChat when a look is due. Changes nothing. Returns how long
    /// until the next look, while one is due.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, writes: self.writes.disconnected(), offered: std::mem::take(&mut self.offered), ..Self::default() };
        }
        // What the core last said of the reception, also before it is ready: it says it while it
        // starts. The link keeps the newest of these lines however many others came since, so a
        // page that was not shown meanwhile reads what holds now.
        if let Some(said) = link.latest_event(crate::core_link::LatestPush::OscQuery) {
            self.reception.take(&said);
        }
        if !ready {
            return None;
        }
        self.writes.poll(link);
        if let Some(reply) = self.presence_read.poll(link)
            && let Ok(answer) = reply.outcome
        {
            self.presence = answer.as_str().map(str::to_owned).or(self.presence.take());
        }
        if !self.presence(config).is_asked() {
            // What was answered before says nothing once the check is on again, and neither
            // does an answer still on its way: it is given up.
            self.presence = None;
            self.asked = None;
            self.presence_read.cancel();
            return None;
        }
        let due = self.asked.is_none_or(|asked| now.saturating_duration_since(asked) >= PRESENCE_EVERY);
        if due && self.presence_read.is_pending() {
            // The last look is not answered yet: its answer wakes the screen, and no frame is
            // asked for meanwhile.
            return None;
        }
        if due {
            self.asked = Some(now);
            self.presence_read.send_command(link, CoreCommand::GetVrchatOscPresence);
        }
        Some(self.asked.map_or(Duration::ZERO, |asked| (asked + PRESENCE_EVERY).saturating_duration_since(now)))
    }

    /// The page is no longer shown: a text typed into a message format and not saved yet is
    /// saved now, as when the keyboard leaves its editor. Its host calls this for every frame
    /// that draws another page; it sends at most once for each editor that was left.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        self.send_format.leave(config, link, &mut self.writes);
        self.received_format.leave(config, link, &mut self.writes);
    }

    /// Shows or hides the way from this page to `page`: the OSC destination on the advanced
    /// page, the speech output on the text to speech page, chat reading on its own page. Hidden
    /// until the host says that the page has what the way leads to, so that no button opens a
    /// page that cannot change it.
    pub fn offer_way_to(&mut self, page: PageId, offered: bool) {
        self.offered.retain(|known| *known != page);
        if offered {
            self.offered.push(page);
        }
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, presence: Option<&str>, reception: OscReception) {
        self.presence = presence.map(str::to_owned);
        self.reception = reception;
    }

    /// The changes of the rows on their way, for a test that refuses one.
    #[doc(hidden)]
    pub fn writes_mut(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// Draws the page. Returns the page of the settings a pointer was pressed for.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) -> Option<PageId> {
        let mut open = None;
        let presence = self.presence(config);
        let offered = self.offered.clone();
        let writes = &mut self.writes;
        let (send_format, received_format) = (&mut self.send_format, &mut self.received_format);
        page.section(ui, sections::VRCHAT_CHATBOX, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(page_text::SECTION_LABEL_CHATBOX).to_string()}>
                    {
                        // Whether a message sent now can arrive: the first thing to check on this page.
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={presence.tone()} message={&presence.words()} />
                        });
                        if presence == Presence::NotFound {
                            segal_cpui::view!(ui, theme, {
                                <text class="text-description text-muted">{tr!(presence_text::NOT_FOUND_HINT)}</text>
                            });
                        }
                        switch_row(
                            ui,
                            theme,
                            page,
                            writes,
                            link,
                            SwitchRow {
                                id: "vrchat.send_message_to_vrc",
                                label: text::send_message_to_vrc::LABEL,
                                description: Some(text::send_message_to_vrc::DESC),
                                on: config.read(keys::SEND_MESSAGE_TO_VRC),
                                name: "send_message_to_vrc",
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
                                id: "vrchat.send_only_translated_messages",
                                label: text::send_only_translated_messages::LABEL,
                                description: None,
                                on: config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES),
                                name: "send_only_translated_messages",
                                blocked: None,
                            },
                        );
                    }
                </setting_group>
            });
        });

        let blocked = self.reception.blocks_mute_sync();
        page.advanced(ui, |ui, page| {
            page.section(ui, sections::VRCHAT_MORE, |ui, page| {
                crate::setting_rows::page_rows(ui, theme, |ui| {
                    switch_row(
                        ui,
                        theme,
                        page,
                        writes,
                        link,
                        SwitchRow {
                            id: "vrchat.notification_vrc_sfx",
                            label: text::notification_vrc_sfx::LABEL,
                            description: Some(text::notification_vrc_sfx::DESC),
                            on: config.read(keys::NOTIFICATION_VRC_SFX),
                            name: "notification_vrc_sfx",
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
                            id: "vrchat.send_received_message_to_vrc",
                            label: text::send_received_message_to_vrc::LABEL,
                            description: Some(text::send_received_message_to_vrc::DESC),
                            on: config.read(keys::SEND_RECEIVED_MESSAGE_TO_VRC),
                            name: "send_received_message_to_vrc",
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
                            id: "vrchat.vrc_mic_mute_sync",
                            label: text::vrc_mic_mute_sync::LABEL,
                            description: Some(text::vrc_mic_mute_sync::DESC),
                            on: config.read(keys::VRC_MIC_MUTE_SYNC),
                            name: "vrc_mic_mute_sync",
                            blocked: blocked.as_deref(),
                        },
                    );
                    switch_row(
                        ui,
                        theme,
                        page,
                        writes,
                        link,
                        SwitchRow {
                            id: "vrchat.vrchat_presence_check",
                            label: text::vrchat_presence_check::LABEL,
                            description: Some(text::vrchat_presence_check::DESC),
                            on: config.read(keys::VRCHAT_PRESENCE_CHECK),
                            name: "vrchat_presence_check",
                            blocked: None,
                        },
                    );
                });
            });
            page.section(ui, sections::VRCHAT_FORMATS, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(text::SECTION_LABEL_MESSAGE_FORMATS).to_string()}>
                        {
                            send_format.show(ui, theme, page, config, link, writes);
                            received_format.show(ui, theme, page, config, link, writes);
                        }
                    </setting_group>
                });
            });
            // What is set on other pages, with the way there, for the pages that have it.
            if offered.contains(&PageId::AdvancedSettings) || offered.contains(&PageId::Tts) {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&tr!(page_text::SECTION_LABEL_ELSEWHERE).to_string()}>
                        {
                            if offered.contains(&PageId::AdvancedSettings) {
                                let (label, desc, action) = (tr!(page_text::osc_pointer::LABEL).to_string(), tr!(page_text::osc_pointer::DESC).to_string(), tr!(page_text::osc_pointer::ACTION).to_string());
                                if page_pointer(ui, theme, page, &label, Some(&desc), &action) {
                                    open = Some(PageId::AdvancedSettings);
                                }
                            }
                            if offered.contains(&PageId::Tts) {
                                let (label, desc, action) = (tr!(page_text::SECTION_LABEL_TTS_OUTPUT).to_string(), tr!(page_text::TTS_OUTPUT_POINTER).to_string(), tr!(page_text::TTS_OUTPUT_ACTION).to_string());
                                if page_pointer(ui, theme, page, &label, Some(&desc), &action) {
                                    open = Some(PageId::Tts);
                                }
                            }
                        }
                    </setting_group>
                });
            }
        });
        if !offered.contains(&PageId::Ocr) {
            return open;
        }

        // Reading VRChat's chatbox has a page of its own: this page ends with the way there.
        let chat_reading = tr!(side_menu_labels::OCR).to_string();
        segal_cpui::view!(ui, theme, {
            <setting_group title={&chat_reading}>
                {
                    let response = text_link(ui, theme, &tr!(astarot_i18n::keys::cpui::OPEN_PAGE, page = &chat_reading).to_string(), None);
                    page.tab_stop(&response);
                    if response.clicked() {
                        open = Some(PageId::Ocr);
                    }
                }
            </setting_group>
        });
        open
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_rules_the_check_out_is_said_before_the_cores_answer() {
        assert_eq!(Presence::of(false, true, true, Some("found")), Presence::SendingOff);
        assert_eq!(Presence::of(true, false, true, Some("found")), Presence::CheckOff);
        assert_eq!(Presence::of(true, true, false, Some("found")), Presence::OscQueryOff);
        assert_eq!(Presence::of(false, false, false, None), Presence::SendingOff, "sending comes first");
        assert_eq!(Presence::of(true, true, true, None), Presence::Checking);
        assert_eq!(Presence::of(true, true, true, Some("found")), Presence::Found);
        assert_eq!(Presence::of(true, true, true, Some("not_found")), Presence::NotFound);
        assert_eq!(Presence::of(true, true, true, Some("unknown")), Presence::Unknown);
        assert_eq!(Presence::of(true, true, true, Some("a_later_one")), Presence::Unknown);
        for ruled_out in [Presence::SendingOff, Presence::CheckOff, Presence::OscQueryOff] {
            assert!(!ruled_out.is_asked());
        }
        for asked in [Presence::Checking, Presence::Found, Presence::NotFound, Presence::Unknown] {
            assert!(asked.is_asked());
        }
    }

    #[test]
    fn the_mute_sync_is_blocked_only_while_the_core_says_reception_is_not_ready() {
        let _language = astarot_i18n::testing::use_language("en");
        let line = |seq, result: Value| Push { seq, endpoint: OSC_QUERY_LINE.into(), status: 200, result };
        let mut reception = OscReception::default();
        assert_eq!(reception.blocks_mute_sync(), None, "not before the core has said");

        reception.take(&line(1, json!({ "data": false, "disabled_functions": [], "reason": "turned_off" })));
        assert_eq!(reception.blocks_mute_sync().as_deref(), Some("Not available while OSCQuery is off. Turn it on in Advanced settings."));
        reception.take(&line(2, json!({ "data": false, "disabled_functions": [], "reason": "remote_destination" })));
        assert!(reception.blocks_mute_sync().is_some_and(|words| words.contains("another machine")));
        reception.take(&line(3, json!({ "data": false, "disabled_functions": [], "reason": "setup_failed" })));
        assert!(reception.blocks_mute_sync().is_some_and(|words| words.contains("not ready")));

        // Another line of the core's says nothing of it; ready again, nothing is blocked.
        reception.take(&Push { seq: 4, endpoint: "/run/audio_device_switched".into(), status: 200, result: json!({ "data": true }) });
        assert!(reception.blocks_mute_sync().is_some());
        reception.take(&line(5, json!({ "data": true, "disabled_functions": [] })));
        assert_eq!(reception, OscReception { ready: Some(true), reason: None });
        assert_eq!(reception.blocks_mute_sync(), None);
    }
}
