//! The one-time notice about usage data, what it would send, and the setting that changes it.
//!
//! Nothing is sent until the user has answered the notice (`docs/spec/cross-cutting.md`,
//! SEC-07). The rules are the shipping app's (`TelemetryNoticeController.tsx`,
//! `TelemetryContents.tsx`, `telemetryRows.ts`, `telemetryToggle.ts`):
//!
//! - The notice opens when the core says an answer is pending
//!   (`/get/data/telemetry_notice`). It says why the data is asked for, what is sent, what is
//!   never sent and where the choice can be changed.
//! - "Send" and "Don't send" answer it (`/set/data/telemetry_notice`). "Decide later" and
//!   Escape put it away for this run only: nothing is saved, and it asks again next time.
//! - Neither answer has the keyboard when it opens. "Decide later" has it, so that Enter
//!   answers nothing.
//! - "See what gets sent" shows the very event this PC would send, read from the core only
//!   when it is opened.
//! - The setting shows off while the notice is unanswered, as nothing is sent then. Turning it
//!   on then is the answer "send". After the answer it is a plain switch.

use astarot_core::dispatch::{CoreCommand, CoreSwitch};
use astarot_core::protocol::input::TelemetryAnswer;
use astarot_i18n::keys::config_page::advanced_settings as setting_text;
use astarot_i18n::keys::{telemetry_contents as contents_text, telemetry_notice as text};
use astarot_i18n::{Key, tr};
use cpui::{FontWeight, IconName, Rect, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, dialog, focus_when_shown, fold, scaled_switch, status_readout};
use serde_json::Value;

use crate::core_link::{CoreLink, RequestSlot};

pub(crate) const NOTICE_DIALOG: &str = "telemetry-notice";
/// The fields of an event that are shown as they are sent.
const PLAIN_FIELDS: [&str; 7] = ["timestamp", "app_version", "os", "os_version", "locale", "error_code", "v"];
const GPU_KNOWN: [&str; 4] = ["name", "kind", "vram_gb", "driver"];

fn raw(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

fn field_label(name: &str) -> String {
    Key::find(&format!("telemetry_contents.fields.{name}"))
        .filter(|key| key.variables().is_empty())
        .map_or_else(|| name.to_owned(), |key| key.to_string())
}

/// One GPU of an event in words: its name, its kind, its memory and its driver.
fn gpu_words(gpu: &Value) -> String {
    let Some(fields) = gpu.as_object() else { return raw(gpu) };
    let mut parts = Vec::new();
    if let Some(name) = fields.get("name") {
        parts.push(raw(name));
    }
    if let Some(kind) = fields.get("kind") {
        let kind = raw(kind);
        let words = Key::find(&format!("telemetry_contents.gpu_kind.{kind}")).map_or(kind, |key| key.to_string());
        parts.push(words);
    }
    if let Some(memory) = fields.get("vram_gb") {
        parts.push(format!("{} GB", raw(memory)));
    }
    if let Some(driver) = fields.get("driver") {
        parts.push(tr!(contents_text::GPU_DRIVER, version = raw(driver)).to_string());
    }
    for (name, value) in fields {
        if !GPU_KNOWN.contains(&name.as_str()) {
            parts.push(format!("{name}: {}", raw(value)));
        }
    }
    parts.join(" / ")
}

/// Every field of an event as a row of its name and its value. A field this screen has no name
/// for is shown by its path, so nothing that is sent is left out.
pub fn telemetry_rows(body: &Value) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let Some(fields) = body.as_object() else { return rows };
    for (name, value) in fields {
        match name.as_str() {
            "event" => {
                let kind = raw(value);
                let words = Key::find(&format!("telemetry_contents.events.{kind}")).map_or(kind, |key| key.to_string());
                rows.push((field_label("event"), words));
            }
            plain if PLAIN_FIELDS.contains(&plain) => rows.push((field_label(plain), raw(value))),
            "hw" if value.is_object() => {
                for (part, value) in value.as_object().into_iter().flatten() {
                    match part.as_str() {
                        "cpu" => rows.push((field_label("hw_cpu"), raw(value))),
                        "cores" => rows.push((field_label("hw_cores"), raw(value))),
                        "ram_gb" => rows.push((field_label("hw_ram_gb"), format!("{} GB", raw(value)))),
                        "gpus" if value.is_array() => {
                            for (index, gpu) in value.as_array().into_iter().flatten().enumerate() {
                                let label = tr!(contents_text::fields::HW_GPU, number = index + 1).to_string();
                                rows.push((label, gpu_words(gpu)));
                            }
                        }
                        other => rows.push((format!("hw.{other}"), raw(value))),
                    }
                }
            }
            other => rows.push((other.to_owned(), raw(value))),
        }
    }
    rows
}

/// One line for each event that was sent, newest first: when, whether it arrived, its kind and,
/// for an error, its code (`sent` of `/get/data/telemetry_preview`, oldest first there).
pub fn sent_lines(preview: &Value) -> Vec<String> {
    let rows = preview.get("sent").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    rows.iter()
        .rev()
        .map(|row| {
            let at = row.get("at").map(raw).unwrap_or_default();
            let arrived = if row.get("accepted").and_then(Value::as_bool) == Some(true) {
                contents_text::SENT_ACCEPTED
            } else {
                contents_text::SENT_FAILED
            };
            let body = row.get("body").unwrap_or(&Value::Null);
            let kind = body.get("event").map(raw).unwrap_or_default();
            let kind = Key::find(&format!("telemetry_contents.events.{kind}")).map_or(kind, |key| key.to_string());
            let what = match body.get("error_code").and_then(Value::as_str) {
                Some(code) => format!("{kind} ({code})"),
                None => kind,
            };
            [at, arrived.to_string(), what].join(" / ")
        })
        .collect()
}

/// What the core says of the notice and the setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NoticeState {
    /// Whether the notice still waits for an answer.
    pub pending: bool,
    /// Whether the setting is on.
    pub enabled: bool,
}

impl NoticeState {
    fn parse(value: &Value) -> Option<Self> {
        Some(Self { pending: value.get("pending")?.as_bool()?, enabled: value.get("enabled")?.as_bool()? })
    }

    /// What the setting's switch shows: off while the notice is unanswered, as nothing is sent
    /// then whatever the setting says.
    pub fn shown(self) -> bool {
        self.enabled && !self.pending
    }
}

/// What was pressed on the notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeAnswer {
    Send,
    DontSend,
    /// Put away for this run: not an answer.
    Later,
}

/// The notice, the preview and the setting over a [`CoreLink`].
#[derive(Default)]
pub struct Telemetry {
    /// What the core last said; none until it has answered.
    state: Option<NoticeState>,
    read: RequestSlot,
    asked: bool,
    /// The answer, or the setting's change, on its way.
    answer: RequestSlot,
    /// Put away with "Decide later" in this run.
    later: bool,
    /// Whether the notice's dialog was opened in this run: one that is closed after that was
    /// closed by the user.
    notice_shown: bool,
    preview_open: bool,
    preview: Option<Result<Value, ()>>,
    preview_read: RequestSlot,
    /// What the core refused of the last answer, by its code.
    refusal: Option<String>,
    was_ready: bool,
}

fn comparison(ui: &mut Ui<'_>, theme: &SegalTheme) {
    let p = theme.palette;
    let small = theme.typography.description;
    let gap = theme.spacing.small;
    let columns = [
        (text::SENT, [text::EVENTS, text::SOFTWARE, text::HARDWARE], text::RECEIVER),
        (text::NOT_SENT, [text::CONVERSATIONS, text::DEVICES, text::USERS], text::NOT_STORED),
    ];
    let layout = if ui.available_width() < 30.0 * small { ui.column() } else { ui.row().items_stretch() };
    layout.w_fill().gap(gap).children(|ui| {
        for (heading, items, note) in columns {
            let private = heading == text::NOT_SENT;
            let card = ui.column().w_fill().rounded(theme.radii.small).p(gap).gap(theme.spacing.xsmall);
            let card = if private {
                card.bg(segal_cpui::tint_over(p.highlight_tint, p.surface)).border(1, p.field_border)
            } else {
                card.bg(p.surface)
            };
            card.children(|ui| {
                segal_cpui::view!(ui, theme, {
                    <row class="items-center gap-xs">
                        {
                            let side = theme.typography.subheading;
                            ui.canvas(side, side).paint(move |painter| {
                                if private {
                                    painter.icon(IconName::Shield, Rect::new(0.0, 0.0, side, side), p.primary);
                                    painter.icon(IconName::Close, Rect::new(side * 0.25, side * 0.22, side * 0.5, side * 0.5), p.primary);
                                } else {
                                    painter.circle((side * 0.5, side * 0.5), side * 0.43, 1.0, p.success);
                                    painter.icon(IconName::Check, Rect::new(side * 0.15, side * 0.15, side * 0.7, side * 0.7), p.success);
                                }
                            });
                            ui.text(heading.to_string()).text_size(small).font_weight(FontWeight::SEMIBOLD).text_color(if private { p.text } else { p.success });
                        }
                    </row>
                });
                for item in items {
                    ui.text(format!("• {item}")).text_size(small).text_color(p.secondary_text);
                }
                ui.text(note.to_string()).text_size(small).text_color(p.secondary_text);
            });
        }
    });
}

impl Telemetry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> Option<NoticeState> {
        self.state
    }

    /// Whether the notice is to be shown: an answer is pending, and it was not put away.
    pub fn notice_is_due(&self) -> bool {
        !self.later && self.state.is_some_and(|state| state.pending)
    }

    /// Whether an answer is on its way: no other is taken meanwhile.
    pub fn is_answering(&self) -> bool {
        self.answer.is_pending()
    }

    /// Whether the notice is settled for this run: answered, or put away. What opens by itself
    /// after the notice (the first-run setup) waits for this.
    pub fn is_settled(&self) -> bool {
        self.later || self.state.is_some_and(|state| !state.pending)
    }

    /// Once a frame: asks the core once whether an answer is pending, and takes the answers.
    /// Sends no answer by itself.
    pub fn poll(&mut self, link: &CoreLink) {
        let ready = link.is_ready();
        if ready != self.was_ready {
            // The choice to decide later holds for the whole run of the app.
            *self = Self { was_ready: ready, later: self.later, notice_shown: self.notice_shown, ..Self::default() };
        }
        if !ready {
            return;
        }
        if let Some(reply) = self.read.poll(link)
            && let Ok(state) = reply.outcome
        {
            self.state = NoticeState::parse(&state).or(self.state);
        }
        if let Some(reply) = self.answer.poll(link) {
            match reply.outcome {
                Ok(state) => {
                    // The notice's answer says both; the setting's own switch says only itself.
                    match NoticeState::parse(&state) {
                        Some(state) => self.state = Some(state),
                        None => self.asked = false,
                    }
                    self.refusal = None;
                }
                Err(error) => {
                    self.refusal = Some(error.error_code().unwrap_or("request_failed").to_owned());
                    self.asked = false;
                }
            }
        }
        if let Some(reply) = self.preview_read.poll(link) {
            self.preview = Some(reply.outcome.map_err(|_| ()));
        }
        if !self.asked && !self.read.is_pending() && !self.answer.is_pending() {
            self.asked = true;
            self.read.send_command(link, CoreCommand::GetTelemetryNotice);
        }
    }

    /// Answers the notice, or puts it away. True when an answer was sent to the core.
    pub fn answer(&mut self, link: &CoreLink, answer: NoticeAnswer) -> bool {
        if self.is_answering() {
            return false;
        }
        let send = match answer {
            NoticeAnswer::Later => {
                self.later = true;
                return false;
            }
            NoticeAnswer::Send => true,
            NoticeAnswer::DontSend => false,
        };
        if !link.is_ready() {
            return false;
        }
        self.answer.send_command(link, CoreCommand::SetTelemetryNotice(Some(TelemetryAnswer { send })));
        true
    }

    /// The setting's switch was pressed. While the notice is unanswered the switch shows off,
    /// so the press means "send" and is sent as that answer. After the answer it turns the
    /// setting on or off.
    pub fn toggle_setting(&mut self, link: &CoreLink) -> bool {
        let Some(state) = self.state else { return false };
        if self.is_answering() || !link.is_ready() {
            return false;
        }
        if state.pending {
            return self.answer(link, NoticeAnswer::Send);
        }
        self.answer.send_command(link, CoreCommand::SetSwitch { switch: CoreSwitch::Telemetry, enabled: !state.enabled });
        true
    }

    /// Reads what would be sent, when its fold is opened.
    fn read_preview(&mut self, link: Option<&CoreLink>) {
        if self.preview.is_none()
            && !self.preview_read.is_pending()
            && let Some(link) = link.filter(|link| link.is_ready())
        {
            self.preview_read.send_command(link, CoreCommand::GetTelemetryPreview);
        }
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, state: NoticeState, preview: Option<Value>) {
        self.state = Some(state);
        self.asked = true;
        self.preview = preview.map(Ok);
    }

    /// The fold "See what gets sent": the event this PC would send, field by field, where it
    /// goes, and the data itself.
    ///
    /// `with_sent` adds what has been sent so far, newest first: the settings show it, the
    /// notice does not, as nothing has been sent before its answer.
    fn show_contents(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, with_sent: bool) {
        let mut open = self.preview_open;
        let title = tr!(contents_text::SHOW).to_string();
        let preview = self.preview.clone();
        fold(ui, theme, &title, &mut open, |ui| {
            if !with_sent {
                segal_cpui::view!(ui, theme, {
                    <text class="text-description">{tr!(text::PURPOSE)}</text>
                });
            }
            let quiet = theme.palette.secondary_text;
            let small = theme.typography.description;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| match &preview {
                None => {
                    segal_cpui::loading_readout(ui, theme, &tr!(contents_text::LOADING).to_string(), 2);
                }
                Some(Err(())) => status_readout(ui, theme, ReadoutTone::Failed, &tr!(contents_text::UNAVAILABLE).to_string()),
                Some(Ok(preview)) => {
                    let event = preview.get("app_started").filter(|event| event.is_object());
                    let Some(event) = event else {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={&tr!(contents_text::UNAVAILABLE).to_string()} />
                        });
                        return;
                    };
                    ui.text(tr!(contents_text::INTRO)).text_size(small);
                    for (label, value) in telemetry_rows(event) {
                        let line = format!("{label}: {value}");
                        ui.text(line).text_size(small);
                    }
                    ui.text(tr!(contents_text::ERROR_NOTE)).text_size(small);
                    if let Some(endpoint) = preview.get("endpoint").and_then(Value::as_str) {
                        ui.text(tr!(contents_text::DESTINATION, endpoint = endpoint)).text_size(small);
                    }
                    ui.text(tr!(contents_text::RECEIVER_NOTE)).text_size(small);
                    ui.text(tr!(contents_text::RAW)).text_size(small).text_color(quiet);
                    let data = serde_json::to_string_pretty(event).unwrap_or_default();
                    ui.text(data).mono().text_size(small).selectable();
                    if with_sent {
                        ui.text(tr!(contents_text::SENT_TITLE)).text_size(small).text_color(quiet);
                        let sent = sent_lines(preview);
                        if sent.is_empty() {
                            ui.text(tr!(contents_text::SENT_NONE)).text_size(small);
                        }
                        for line in sent {
                            ui.text(line).text_size(small);
                        }
                    }
                }
            });
        });
        if open && !self.preview_open {
            // Read each time it is opened, with a core to ask: what has been sent grows.
            if link.is_some_and(|link| link.is_ready()) && !self.preview_read.is_pending() {
                self.preview = None;
            }
            self.read_preview(link);
        }
        self.preview_open = open;
    }

    /// Draws the notice while it is due. Returns what was pressed; the caller need not act on
    /// it, as the answer is already on its way.
    pub fn show_notice(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>) -> Option<NoticeAnswer> {
        let open = ui.is_dialog_open(NOTICE_DIALOG);
        if !self.notice_is_due() {
            if open {
                ui.close_dialog(NOTICE_DIALOG);
            }
            return None;
        }
        if !open {
            if self.notice_shown {
                // Closed by Escape or a press outside: put away, as "Decide later" does. Not
                // while an answer is on its way, which stands.
                if !self.is_answering() {
                    self.later = true;
                }
                return Some(NoticeAnswer::Later);
            }
            self.notice_shown = true;
            ui.open_dialog(NOTICE_DIALOG);
        }
        let answering = self.is_answering();
        let refusal = self.refusal.clone();
        let mut pressed = None;
        let title = tr!(text::TITLE).to_string();
        dialog(ui, theme, NOTICE_DIALOG, &title, |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-sm">
                    {
                        segal_cpui::view!(ui, theme, {
                            <text class="text-description text-secondary">{tr!(text::CHANGE)}</text>
                        });
                        comparison(ui, theme);
                        self.show_contents(ui, theme, link, false);
                        if let Some(code) = &refusal {
                            let words = astarot_i18n::keys::common_error::UNEXPECTED_ERROR.message().arg("code", code.clone()).to_string();
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Failed} message={&words} />
                            });
                        }
                        let actions = ui.row().items_center().flex_wrap();
                        actions.w_fill().gap(theme.spacing.small).children(|ui| {
                            // Enter must defer the decision when the dialog opens.
                            let later = ui.button(tr!(text::LATER)).small().ghost().disabled(answering).response();
                            focus_when_shown(ui, &later);
                            if later.clicked() {
                                pressed = Some(NoticeAnswer::Later);
                            }
                            ui.column().w_fill().children(|_| {});
                            if ui.button(tr!(text::DONT_SEND)).small().outline().disabled(answering).clicked() {
                                pressed = Some(NoticeAnswer::DontSend);
                            }
                            if ui.button(tr!(text::SEND)).small().primary().disabled(answering).clicked() {
                                pressed = Some(NoticeAnswer::Send);
                            }
                        });
                    }
                </col>
            });
        });
        if let Some(answer) = pressed {
            match (answer, link) {
                (NoticeAnswer::Later, _) => {
                    self.later = true;
                    ui.close_dialog(NOTICE_DIALOG);
                }
                (answer, Some(link)) => {
                    self.answer(link, answer);
                }
                _ => {}
            }
        }
        pressed
    }

    /// Draws the switch of the usage-data setting row. Returns the switch response.
    pub fn show_setting_switch(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        link: Option<&CoreLink>,
        description: &str,
        placed: &mut dyn FnMut(&mut Ui<'_>, &cpui::Response),
    ) -> cpui::Response {
        let label = tr!(setting_text::telemetry::LABEL).to_string();
        let state = self.state.unwrap_or_default();
        let mut shown = state.shown();
        let disabled = self.state.is_none() || self.is_answering() || link.is_none();
        let switch = scaled_switch(
            ui,
            theme,
            &mut shown,
            "",
            SwitchOptions { disabled, name: Some(&label), description: Some(description), at_row_end: true, ..SwitchOptions::default() },
        );
        if !disabled {
            placed(ui, &switch);
        }
        switch
    }

    /// Handles a switch toggle or full-row click on the usage-data setting row.
    pub fn apply_setting_row_click(
        &mut self,
        ui: &mut Ui<'_>,
        link: Option<&CoreLink>,
        interaction: segal_cpui::RowInteraction,
        switch: &cpui::Response,
    ) {
        let disabled = self.state.is_none() || self.is_answering() || link.is_none();
        if interaction.toggle_switch(ui, switch, disabled)
            && let Some(link) = link
        {
            self.toggle_setting(link);
        }
    }

    /// Draws the full-width note and payload fold underneath the usage-data switch row.
    pub fn show_setting_details(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>) {
        let state = self.state.unwrap_or_default();
        if state.pending {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&tr!(setting_text::telemetry::UNANSWERED).to_string()} />
            });
        }
        self.show_contents(ui, theme, link, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_switch_shows_off_until_the_notice_is_answered() {
        // The setting starts on, and nothing is sent before the answer.
        assert!(!NoticeState { pending: true, enabled: true }.shown());
        assert!(NoticeState { pending: false, enabled: true }.shown());
        assert!(!NoticeState { pending: false, enabled: false }.shown());
    }

    #[test]
    fn the_notice_is_due_while_an_answer_is_pending_and_it_was_not_put_away() {
        let mut telemetry = Telemetry::new();
        assert!(!telemetry.notice_is_due(), "nothing is shown before the core has said");
        assert!(!telemetry.is_settled());
        telemetry.set_for_test(NoticeState { pending: true, enabled: true }, None);
        assert!(telemetry.notice_is_due());
        assert!(!telemetry.is_settled());
        telemetry.later = true;
        assert!(!telemetry.notice_is_due(), "put away for this run");
        assert!(telemetry.is_settled());

        let mut answered = Telemetry::new();
        answered.set_for_test(NoticeState { pending: false, enabled: false }, None);
        assert!(!answered.notice_is_due());
        assert!(answered.is_settled());
    }

    #[test]
    fn every_field_of_an_event_is_a_row_and_an_unknown_one_is_shown_by_its_path() {
        let _language = astarot_i18n::testing::use_language("en");
        let event = json!({
            "event": "app_started", "v": 2, "timestamp": "2026-12-08T01:02:03Z", "app_version": "0.8.0",
            "os": "windows", "os_version": "11", "locale": "ja",
            "hw": {
                "cpu": "Example CPU", "cores": 16, "ram_gb": 32,
                "gpus": [{ "name": "Example GPU", "kind": "gpu", "vram_gb": 12, "driver": "1.2.3", "extra": 1 }],
                "new_part": "x",
            },
            "new_field": true,
        });
        let rows = telemetry_rows(&event);
        let value = |label: &str| rows.iter().find(|(name, _)| name == label).map(|(_, value)| value.as_str());
        assert_eq!(value("Kind of event"), Some("The app started"));
        assert_eq!(value("Time (UTC)"), Some("2026-12-08T01:02:03Z"));
        assert_eq!(value("Memory"), Some("32 GB"));
        assert_eq!(value("Logical cores"), Some("16"));
        assert_eq!(value("GPU 1"), Some("Example GPU / discrete / 12 GB / driver 1.2.3 / extra: 1"));
        assert_eq!(value("hw.new_part"), Some("x"), "nothing that is sent is left out");
        assert_eq!(value("new_field"), Some("true"));
        assert_eq!(rows.len(), event.as_object().unwrap().len() - 1 + 5, "one row per field, and one per part of the hardware");
    }

    #[test]
    fn what_was_sent_is_listed_newest_first_with_whether_it_arrived() {
        let _language = astarot_i18n::testing::use_language("en");
        let preview = json!({ "sent": [
            { "at": "2026-12-07T10:00:00Z", "accepted": true, "body": { "event": "app_started" } },
            { "at": "2026-12-08T09:00:00Z", "accepted": false, "body": { "event": "error", "error_code": "DEVICE_NO_MIC" } },
        ] });
        assert_eq!(
            sent_lines(&preview),
            [
                "2026-12-08T09:00:00Z / Did not arrive / An error happened (DEVICE_NO_MIC)",
                "2026-12-07T10:00:00Z / Sent / The app started",
            ]
        );
        assert!(sent_lines(&json!({})).is_empty());
    }
}
