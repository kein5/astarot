//! Rows of the settings that show a value the core keeps and ask the core to change it.
//!
//! The rules are the ones the shipping app's settings follow (`useSettingsLogics.ts`):
//!
//! - A row shows the saved value as it is now. It is read from the settings each frame, so a
//!   change another screen made shows without a request.
//! - A press asks the core for the change by the setting's endpoint, and the latest edit waits
//!   behind a change still in flight. Drawing a row sends nothing.
//! - A refusal is said under the row, in the words of its code, until the row is changed again.
//!   The row then shows the saved value again, which is what the core kept.
//!
//! [`Writes`] keeps the changes on their way and what was refused; the row functions draw one
//! row each with it.

use std::collections::HashMap;
use std::time::{Duration, Instant};
use astarot_i18n::keys::cpui::settings::translation as feedback;

use astarot_i18n::keys::{cpui::settings::placeholders as placeholder_text, voice_ui};
use astarot_i18n::{Key, errors, tr};
use cpui::{IconName, Response, Ui};
use segal_cpui::{
    FieldWork, NamedOption, ReadoutTone, RowDescription, SegalTheme, SwitchOptions, TrailingControl, lead_description, named_choice, scaled_switch,
    setting_row_trailing, setting_row_trailing_with_lead, setting_row_with_focus, status_readout, working_field,
};
use serde_json::Value;

use astarot_core::dispatch::{CoreCommand, CoreSwitch, CredentialProvider, RemoteSecretTarget, SecretKeyInput};
use astarot_core::protocol::input::{FromRequest, KeyAndUrl, KeyAndUrlError, SpeechRemoteAuthKey, SpeechRemoteAuthKeyError};
use crate::core_link::{CoreError, CoreLink, RequestSlot};
use crate::settings_frame::PageUi;

/// A full-width label + right-aligned switch row where clicking either the label text or the
/// switch toggles the value once and moves keyboard focus to the switch.
pub fn labeled_trailing_switch(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    on: &mut bool,
    label: &str,
    options: SwitchOptions<'_>,
) -> Response {
    let disabled = options.disabled;
    let (mut response, target) = ui
        .row()
        .w_fill()
        .items_center()
        .justify_between()
        .gap(theme.spacing.small)
        .disabled(disabled)
        .children_with_response(|ui| {
            let color = if disabled { theme.palette.description_text } else { theme.palette.text };
            ui.text(label).text_size(theme.typography.body).text_color(color);
            scaled_switch(ui, theme, on, "", SwitchOptions { at_row_end: true, ..options })
        });
    let let_go = target.released() || response.released();
    let across = let_go && !response.clicked() && (target.hovered() || response.hovered());
    if !response.changed() && (target.clicked() || across) && !disabled {
        *on = !*on;
        response.mark_changed();
        ui.focus(&response);
        ui.request_repaint();
    }
    response
}

/// Why the core refused a change, in words: the notice of its reason or code where it has one
/// that needs no value, else the general words with the code to report.
pub fn refusal_words(error: &CoreError, endpoint: &str) -> String {
    if let Some(reason) = error.reason()
        && let Some(key) = errors::key_in("realtime_toggle", reason).filter(|key| key.variables().is_empty())
    {
        return key.to_string();
    }
    let code = error.error_code().unwrap_or_default();
    match errors::notice_key(code).filter(|key| key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => errors::unexpected_error_key().message().arg("code", if code.is_empty() { endpoint } else { code }).to_string(),
    }
}

/// The code of the core's refusal of an address of a server while a key is saved for it: the key
/// is to be entered again with the new address.
pub const CREDENTIAL_REENTRY_REQUIRED: &str = "CREDENTIAL_REENTRY_REQUIRED";

/// Only a live URL edit may turn a re-entry reply into a destination for a key.
/// Dropping the edit on Escape also invalidates a reply still in flight.
#[derive(Default)]
pub(crate) struct Destination {
    pub sent: Option<String>,
    pub candidate: Option<String>,
    pub paired: Option<String>,
}

impl Destination {
    pub fn poll(&mut self, writes: &mut Writes, url: &'static str, key: &'static str) {
        if writes.take_ended(url) {
            let sent = self.sent.take();
            self.candidate = sent.filter(|_| writes.refusal_code(url) == Some(CREDENTIAL_REENTRY_REQUIRED));
        }
        if writes.take_ended(key) {
            let pair = self.paired.take();
            if writes.refusal(key).is_none() && self.candidate == pair {
                self.candidate = None;
            }
        }
    }

    pub fn cancel_escape(&mut self, texts: &mut Texts, writes: &mut Writes, url: &'static str, key: &'static str) {
        if texts.escaped_pair(url, key) {
            *self = Self::default();
            writes.pending.remove(url);
            writes.clear_refusal(url);
            writes.clear_refusal(key);
        }
    }
}

struct QueuedWrite {
    command: CoreCommand,
    draft: Option<Value>,
}

impl QueuedWrite {
    fn endpoint(&self) -> &str {
        self.command.endpoint()
    }

    fn draft(&self) -> Option<&Value> {
        self.draft.as_ref()
    }
}

fn command_draft(command: &CoreCommand) -> Option<Value> {
    match command {
        CoreCommand::SetVoiceSettings(Some(change)) => Some(change.to_value()),
        CoreCommand::SetDirectVoiceSettings(Some(
            astarot_core::protocol::input::DirectVoiceSettings::Change(change),
        )) => Some(change.to_value()),
        CoreCommand::SetOverlayLogSettings { settings: Some(window), .. } => Some(window.to_value()),
        _ => None,
    }
}

struct Pending {
    slot: RequestSlot,
    since: Instant,
    expired: bool,
    endpoint: String,
    draft: Option<Value>,
    next: Option<QueuedWrite>,
}

impl Pending {
    fn new(endpoint: &str) -> Self {
        Self { slot: RequestSlot::new(), since: Instant::now(), expired: false, endpoint: endpoint.into(), draft: None, next: None }
    }

    fn expire(&mut self, now: Instant) -> bool {
        // The core owns the browser callback timeout. Keep the row busy until its reply
        // or disconnection, including while Windows asks which browser to use.
        if self.endpoint == CoreCommand::ChatgptPlanSignIn.endpoint()
            || self.endpoint == CoreCommand::TalkAiChatgptPlanSignIn.endpoint()
        {
            return false;
        }
        if self.expired || now.saturating_duration_since(self.since) < Duration::from_secs(5) {
            return false;
        }
        self.expired = true;
        true
    }

    fn switch(&self) -> Option<bool> {
        let endpoint = self.next.as_ref().map_or(self.endpoint.as_str(), QueuedWrite::endpoint);
        if endpoint.starts_with("/set/enable/") { Some(true) }
        else if endpoint.starts_with("/set/disable/") { Some(false) }
        else { None }
    }
}

/// The changes of a page's rows on their way to the core, and what the core refused.
#[derive(Default)]
pub struct Writes {
    /// One request for each row that waits for its answer, by the row's id.
    pending: HashMap<&'static str, Pending>,
    /// What the core refused of a row's last change, in words.
    refusals: HashMap<&'static str, String>,
    /// The code of what the core refused of a row's last change, where it gave one.
    codes: HashMap<&'static str, String>,
    /// The rows whose change was answered and whose page has not looked yet
    /// ([`Self::take_ended`]).
    ended: Vec<&'static str>,
}

impl Writes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep a timed-out slot until the next edit so a late answer can still settle it.
    pub fn poll(&mut self, link: &CoreLink) -> bool {
        let now = Instant::now();
        let mut changed = false;
        self.pending.retain(|&id, request| {
            let reply = request.slot.poll(link);
            if reply.is_none() && request.slot.is_pending() {
                if request.expire(now) {
                    self.refusals.insert(id, feedback::SAVE_FAILED.to_string());
                    // A later answer can only describe the value that actually went out.
                    changed = true;
                    if request.next.take().is_some() {
                        self.ended.push(id);
                        return false;
                    }
                }
                return true;
            }
            changed = true;
            self.refusals.remove(id);
            self.codes.remove(id);
            if let Some(reply) = reply {
                if let Some(queued) = request.next.take()
                    && link.is_ready()
                {
                    *request = Pending::new(queued.command.endpoint());
                    request.slot.send_command(link, queued.command);
                    request.draft = queued.draft;
                    return true;
                }
                if let Err(error) = &reply.outcome {
                    self.refusals.insert(id, refusal_words(error, &reply.endpoint));
                    if let Some(code) = error.error_code() {
                        self.codes.insert(id, code.to_owned());
                    }
                }
            } else {
                self.refusals.insert(id, feedback::SAVE_FAILED.to_string());
            }
            if !self.ended.contains(&id) { self.ended.push(id); }
            false
        });
        changed
    }

    /// Never replay an action or a credential. Ordinary edits are serialized per row.
    pub fn send_command(&mut self, link: &CoreLink, id: &'static str, mut command: CoreCommand) -> bool {
        if !link.is_ready() {
            self.refusals.insert(id, feedback::SAVE_FAILED.to_string());
            return false;
        }
        let endpoint = command.endpoint();
        if self.is_pending(id) {
            if !endpoint.starts_with("/set/") || endpoint.contains("auth_key") {
                return false;
            }
            if let Some(request) = self.pending.get_mut(id) {
                if let CoreCommand::SetVoiceSettings(Some(ref mut patch)) = command
                    && let Some(QueuedWrite {
                        command: CoreCommand::SetVoiceSettings(Some(previous)),
                        ..
                    }) = &request.next
                {
                    patch.fill_missing_from(previous);
                }
                let draft = command_draft(&command);
                request.next = Some(QueuedWrite { command, draft });
            }
            return true;
        }
        self.clear_refusal(id);
        self.take_ended(id);
        let mut request = Pending::new(endpoint);
        let draft = command_draft(&command);
        request.slot.send_command(link, command);
        request.draft = draft;
        self.pending.insert(id, request);
        true
    }

    pub(crate) fn latest(&self, id: &str) -> Option<&Value> {
        let request = self.pending.get(id).filter(|p| !p.expired)?;
        request.next.as_ref().and_then(QueuedWrite::draft).or(request.draft.as_ref())
    }

    pub(crate) fn apply_patch(&self, id: &str, saved: &mut Value) {
        if let Some(request) = self.pending.get(id).filter(|p| !p.expired) {
            for patch in [request.draft.as_ref(), request.next.as_ref().and_then(QueuedWrite::draft)].into_iter().flatten() {
                if let (Some(settings), Some(fields)) = (saved.as_object_mut(), patch.as_object()) {
                    settings.extend(fields.clone());
                }
            }
        }
    }

    pub(crate) fn disconnected(&mut self) -> Self {
        for (id, _) in self.pending.drain() {
            self.refusals.insert(id, feedback::SAVE_FAILED.to_string());
            self.codes.remove(id);
        }
        std::mem::take(self)
    }

    /// Whether the core has answered a change of the row since this was last asked, saved or
    /// refused: once for each answer. For a row whose value is not in the settings and is read
    /// again after a change. It tells of an answer however short the wait was, also one that
    /// came and was taken between two frames.
    pub fn take_ended(&mut self, id: &str) -> bool {
        let before = self.ended.len();
        self.ended.retain(|row| *row != id);
        self.ended.len() != before
    }

    /// Whether any row's change still waits for the core's answer.
    pub fn has_pending(&self) -> bool {
        self.pending.values().any(|request| !request.expired)
    }

    /// Whether the row's change still waits for the core's answer.
    pub fn is_pending(&self, id: &str) -> bool {
        self.pending.get(id).is_some_and(|request| !request.expired)
    }

    /// Whether the row has any in-flight or queued write that has not yet settled with the core,
    /// including one that timed out waiting for a reply.
    pub(crate) fn has_unsettled(&self, id: &str) -> bool {
        self.pending.contains_key(id)
    }

    pub(crate) fn switch_value(&self, id: &str, saved: bool) -> bool {
        self.pending.get(id).filter(|p| !p.expired).and_then(Pending::switch).unwrap_or(saved)
    }

    pub(crate) fn list_state(&self, owner: &str, loading: bool, failed: bool) -> Key {
        if loading || self.is_pending(owner) { feedback::LOADING }
        else if failed || self.refusal(owner).is_some() { feedback::LIST_FAILED }
        else { feedback::NO_MODELS }
    }

    /// A different control has accepted a new choice for this row.
    pub(crate) fn clear_refusal(&mut self, id: &str) {
        self.refusals.remove(id);
        self.codes.remove(id);
    }

    /// Why the row's last change was refused, until its next change.
    pub fn refusal(&self, id: &str) -> Option<&str> {
        self.refusals.get(id).map(String::as_str)
    }

    /// The code of the row's last refusal, where the core gave one, until its next change.
    pub fn refusal_code(&self, id: &str) -> Option<&str> {
        self.codes.get(id).map(String::as_str)
    }

    /// Takes a refusal as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn refuse_for_test(&mut self, id: &'static str, words: &str) {
        self.refusals.insert(id, words.to_owned());
    }

    /// Takes a change of the row as sent and not yet answered, for a screen drawn without a core.
    /// As [`Self::send`] does, it takes away the row's last refusal.
    #[doc(hidden)]
    pub fn hold_for_test(&mut self, id: &'static str) {
        self.clear_refusal(id);
        self.pending.insert(id, Pending::new(""));
    }

    /// Takes the core's answer to a change held by [`Self::hold_for_test`] as given: saved, or
    /// refused with `refused`.
    #[doc(hidden)]
    pub fn answer_for_test(&mut self, id: &'static str, refused: Option<&str>) {
        self.pending.remove(id);
        if let Some(words) = refused {
            self.refusals.insert(id, words.to_owned());
        }
        if !self.ended.contains(&id) {
            self.ended.push(id);
        }
    }
}

/// A row with one switch: a setting that is on or off.
pub struct SwitchRow<'a> {
    /// The row's id among the settings the search finds ([`SETTINGS`](crate::settings_frame::SETTINGS)).
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The saved value.
    pub on: bool,
    /// The setting's name in its endpoints (`/set/enable/<name>`, `/set/disable/<name>`).
    pub name: &'static str,
    /// Why the setting cannot be changed now, in words: said under the switch, which takes no
    /// press meanwhile.
    pub blocked: Option<&'a str>,
}

/// A row with one switch whose name is followed by a sentence that stays on screen: what the
/// setting sends out of the PC, or what turning it on changes beyond the switch (`DESIGN.md`).
/// The details are the hint after that sentence, not after the name.
pub struct LeadSwitchRow<'a> {
    /// The row's id among the settings the search finds ([`SETTINGS`](crate::settings_frame::SETTINGS)).
    pub id: &'static str,
    pub label: Key,
    /// The sentence under the name, read before the switch is pressed.
    pub lead: Key,
    /// The hint after the sentence.
    pub details: Key,
    /// The saved value.
    pub on: bool,
    /// The setting's name in its endpoints (`/set/enable/<name>`, `/set/disable/<name>`).
    pub name: &'static str,
    /// Why the setting cannot be changed now, in words: said under the switch, which takes no
    /// press meanwhile.
    pub blocked: Option<&'a str>,
}

/// What a row with a switch says beside the switch.
enum SwitchWords {
    /// The row's description, as the hint of its name.
    Hint(Option<String>),
    /// A sentence that stays on screen under the name, with the details as its hint.
    Lead { lead: String, details: String },
}

/// Draws a row with a switch. A press asks the core for the other value.
pub fn switch_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &mut Writes, link: Option<&CoreLink>, row: SwitchRow<'_>) {
    let words = SwitchWords::Hint(row.description.map(|key| key.to_string()));
    page.row(ui, row.id, 0.0, |ui, page| draw_switch_row(ui, theme, page, writes, link, row, words));
}

/// Draws a row with a switch and a sentence under its name ([`setting_row_trailing_with_lead`]). The
/// switch is described by the sentence, then the details. A press asks the core for the other
/// value.
pub fn switch_row_with_lead(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &mut Writes, link: Option<&CoreLink>, row: LeadSwitchRow<'_>) {
    let words = if row.id == crate::transcription_page::rows::MIC_FAST_TRANSLATION {
        SwitchWords::Hint(Some(format!("{}\n\n{}", row.lead, row.details)))
    } else {
        SwitchWords::Lead { lead: row.lead.to_string(), details: row.details.to_string() }
    };
    let row = SwitchRow { id: row.id, label: row.label, description: None, on: row.on, name: row.name, blocked: row.blocked };
    page.row(ui, row.id, 0.0, |ui, page| draw_switch_row(ui, theme, page, writes, link, row, words));
}

/// Draws a row with a switch that says `words` beside it; the row's own description is not read.
fn draw_switch_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &mut Writes, link: Option<&CoreLink>, row: SwitchRow<'_>, words: SwitchWords) {
    let label = row.label.to_string();
    // What the switch tells assistive technology: the hint's words, or the sentence, then the
    // details.
    let described = match &words {
        SwitchWords::Hint(description) => description.clone(),
        SwitchWords::Lead { lead, details } => Some(lead_description(lead, details)),
    };
    let ready = link.is_some_and(CoreLink::is_ready);
    let disabled = !ready || row.blocked.is_some();
    if writes.is_pending(row.id) { ui.request_repaint_after(Duration::from_millis(100)); }
    let current = writes.switch_value(row.id, row.on);
    let mut switch_resp = None;
    let refusal = writes.refusal(row.id).map(str::to_owned);
    let control = |ui: &mut Ui<'_>| {
        let mut shown = current;
        let response = scaled_switch(
            ui,
            theme,
            &mut shown,
            "",
            SwitchOptions { disabled, name: Some(&label), description: described.as_deref(), at_row_end: true, ..SwitchOptions::default() },
        );
        land(ui, page, row.id, &response, disabled);
        let focused = response.focused();
        switch_resp = Some(response);
        focused
    };
    let under = |ui: &mut Ui<'_>| {
        if row.id == crate::transcription_page::rows::MIC_FAST_TRANSLATION {
            segal_cpui::status_badge(ui, theme, ReadoutTone::Warning, &astarot_i18n::keys::cpui::settings::translation::LOAD_BADGE.to_string());
        }
        said_under(ui, theme, row.blocked, refusal.as_deref());
    };
    let interaction = match &words {
        SwitchWords::Hint(description) => {
            setting_row_trailing(ui, theme, &label, description.as_deref(), TrailingControl::Switch, control, under)
        }
        SwitchWords::Lead { lead, details } => {
            setting_row_trailing_with_lead(ui, theme, &label, lead, details, TrailingControl::Switch, control, under)
        }
    };
    let pressed = switch_resp.as_ref().is_some_and(|switch| interaction.toggle_switch(ui, switch, disabled));
    if pressed
        && !disabled
        && let Some(link) = link
    {
        if let Some(switch) = CoreSwitch::from_name(row.name) {
            writes.send_command(link, row.id, CoreCommand::SetSwitch { switch, enabled: !current });
        } else {
            debug_assert!(false, "unregistered CoreSwitch: {}", row.name);
        }
        ui.request_repaint();
    }
}

/// Tells the page of a row's control: what a search result leads to and a stop of Tab, unless it
/// takes no keyboard now.
pub fn land(ui: &mut Ui<'_>, page: &mut PageUi<'_>, id: &str, control: &Response, disabled: bool) {
    if !disabled {
        page.reveal_target(ui, id, control);
    }
}

/// Rows already named by their page or disclosure do not need a second heading. They stand on a
/// card as the rows with a heading do.
pub(crate) fn page_rows(ui: &mut Ui<'_>, theme: &SegalTheme, body: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().px(theme.spacing.medium).py(theme.spacing.small)
        .gap(theme.spacing.xsmall).bg(theme.palette.surface).rounded(theme.radii.group).children(body);
}

/// Under a row's control: why it cannot be changed now, and what the core refused of its last
/// change. Only what went wrong has the color and the mark of a warning.
pub fn said_under(ui: &mut Ui<'_>, theme: &SegalTheme, blocked: Option<&str>, refusal: Option<&str>) {
    // A reason without words still blocks the row; nothing is said for it.
    if let Some(why) = blocked.filter(|why| !why.is_empty()) {
        let failed = why == feedback::LIST_FAILED.to_string();
        status_readout(ui, theme, if failed { ReadoutTone::Warning } else { ReadoutTone::Info }, why);
    }
    if let Some(refusal) = refusal {
        segal_cpui::view!(ui, theme, {
            <status_readout tone={ReadoutTone::Failed} message={refusal} />
        });
    }
}

/// A row with one button that asks the core to do something once, such as putting a thing back
/// where it was.
pub struct ButtonRow<'a> {
    /// The row's id among the settings the search finds.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<&'a str>,
    /// What the button says.
    pub button: Key,
    /// Why it cannot be pressed now, in words.
    pub blocked: Option<&'a str>,
}

/// Draws a row with a button. Answers whether it was pressed: its host sends what it does, with
/// [`Writes::send_command`] under the row's id, so that the row waits for the answer and says a refusal.
pub fn button_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &Writes, ready: bool, row: ButtonRow<'_>) -> bool {
    let label = row.label.to_string();
    let disabled = !ready || writes.is_pending(row.id) || row.blocked.is_some();
    let mut pressed = false;
    page.row(ui, row.id, 0.0, |ui, page| {
        setting_row_trailing(
            ui,
            theme,
            &label,
            row.description,
            TrailingControl::Button,
            |ui| {
                // The button's own words say what it does; its name adds what it does it to.
                let words = row.button.to_string();
                let said = [label.as_str(), words.as_str()].join(": ");
                let response = ui.button(&words).small().ghost().disabled(disabled).aria_label(&said).row_description(row.description).response();
                land(ui, page, row.id, &response, disabled);
                pressed = response.clicked() && !disabled;
                response.focused()
            },
            |ui| {
                said_under(ui, theme, row.blocked, writes.refusal(row.id));
            },
        );
    });
    pressed
}

/// Navigation link styled identically to [`segal_cpui::text_link`] (`small().link()` with a
/// trailing `>` chevron), while allowing a distinct accessible name and row description.
pub(crate) fn text_link_labeled(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    words: &str,
    aria_label: &str,
    description: Option<&str>,
) -> cpui::Response {
    let quiet = cpui::Theme {
        accent: theme.palette.secondary_text,
        accent_hover: theme.palette.text,
        ..ui.theme()
    };
    ui.with_theme(quiet, |ui| {
        ui.button(words)
            .small()
            .link()
            .icon_end(IconName::ChevronRight)
            .aria_label(aria_label)
            .row_description(description)
            .response()
    })
}

/// A row that leads to another page of the settings: what is set there, and the link that
/// opens it. Answers whether the link was pressed.
pub fn page_pointer(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, label: &str, description: Option<&str>, action: &str) -> bool {
    let mut pressed = false;
    setting_row_trailing(
        ui,
        theme,
        label,
        description,
        TrailingControl::Button,
        |ui| {
            // The link says where it leads; its row says what is set there.
            let said = [label, action].join(": ");
            let response = text_link_labeled(ui, theme, action, &said, description);
            page.tab_stop(&response);
            pressed = response.clicked();
            response.focused()
        },
        |_| {},
    );
    pressed
}

/// The values of a page's sliders that are not the saved ones: what a slider shows while it is
/// held, before it is let go.
#[derive(Debug, Default)]
pub struct Sliders {
    held: HashMap<&'static str, i64>,
}

impl Sliders {
    pub fn new() -> Self {
        Self::default()
    }

    /// The value the slider holds while it is held, before it is let go.
    pub fn held(&self, id: &str) -> Option<i64> {
        self.held.get(id).copied()
    }

    /// Forgets what was held: the page is no longer shown.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    /// Forgets what one slider holds: it is no longer drawn, and a value it held is not saved
    /// when it is drawn again.
    pub fn forget(&mut self, id: &str) {
        self.held.remove(id);
    }
}

/// A row with one slider: a setting that is a number in a range.
pub struct SliderRow<'a> {
    /// Why the control cannot be used. Shown at the control and read with it.
    pub blocked: Option<Key>,
    /// The row's id: among the settings the search finds, and among its page's sliders.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The value to show while the slider is not held: the saved one, or the one sent while the
    /// core has not answered.
    pub value: i64,
    pub min: i64,
    pub max: i64,
    pub step: i64,
    /// The value in words, as it is shown beside the slider and read by assistive technology.
    pub said: &'a dyn Fn(i64) -> String,
    /// Whether the slider takes no change now: the core is not ready, or a change is on its way.
    pub disabled: bool,
    /// What the core refused of the last change, in words.
    pub refusal: Option<&'a str>,
}

/// Draws a row with a slider. Answers the value to save, once: when the slider is let go on a
/// value other than the one shown before, or at once for a step by the keyboard or by assistive
/// technology, which holds nothing (DESIGN.md). Its host sends the change.
pub fn slider_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, sliders: &mut Sliders, row: SliderRow<'_>) -> Option<i64> {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let mut save = None;
    page.row(ui, row.id, 0.0, |ui, page| {
        setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
            let mut focused = false;
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full gap-sm items-center">
                                {
                                    let spec = SliderSpec { blocked: row.blocked, id: row.id, name: &label, description: description.as_deref(), value: row.value, min: row.min, max: row.max, step: row.step, said: row.said, disabled: row.disabled };
                                    let slid = slider_field(ui, page, sliders, spec);
                                    focused = slid.focused;
                                    save = slid.save;
                                    segal_cpui::view!(ui, theme, {
                                        <text class="text-secondary">{(row.said)(slid.shown)}</text>
                                    });
                                }
                            </row>
                        });
                        said_under(ui, theme, row.blocked.map(|key| key.to_string()).as_deref(), row.refusal);
                    }
                </col>
            });
            focused
        });
    });
    save
}

/// One slider of a page's [`Sliders`].
pub struct SliderSpec<'a> {
    /// Why the control cannot be used. Shown at the control and read with it.
    pub blocked: Option<Key>,
    /// The slider's id among its page's sliders: the row's id for a row with one slider.
    pub id: &'static str,
    /// The slider's name for assistive technology.
    pub name: &'a str,
    /// The description of the slider's row, which the slider carries for assistive technology.
    pub description: Option<&'a str>,
    /// The value to show while the slider is not held.
    pub value: i64,
    pub min: i64,
    pub max: i64,
    pub step: i64,
    /// The value in words, as assistive technology reads it.
    pub said: &'a dyn Fn(i64) -> String,
    pub disabled: bool,
}

/// What a slider did in a frame.
pub struct Slid {
    pub focused: bool,
    /// The value it shows now: the held one while it is held.
    pub shown: i64,
    /// The value to save, once: when it is let go on another value than the one shown before,
    /// or at once for a step that holds nothing.
    pub save: Option<i64>,
}

/// Draws a slider, for a row that holds more than the slider. Its host sends the change.
pub fn slider_field(ui: &mut Ui<'_>, page: &mut PageUi<'_>, sliders: &mut Sliders, spec: SliderSpec<'_>) -> Slid {
    slider_control(ui, Some(page), sliders, spec)
}

/// The inspector shares slider editing, but has no settings search target.
pub(crate) fn slider_control(ui: &mut Ui<'_>, page: Option<&mut PageUi<'_>>, sliders: &mut Sliders, spec: SliderSpec<'_>) -> Slid {
    let saved = spec.value.clamp(spec.min, spec.max);
    let mut shown = sliders.held.get(spec.id).copied().unwrap_or(saved);
    let said = (spec.said)(shown);
    let reason = spec.blocked.map(|key| key.to_string());
    let hint = [spec.description, reason.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let response = ui.slider(&mut shown, spec.min..=spec.max).step(spec.step).disabled(spec.disabled).aria_label(spec.name).aria_value(&said).row_description((!hint.is_empty()).then_some(hint.as_str())).response();
    if let Some(page) = page { land(ui, page, spec.id, &response, spec.disabled); }
    if response.changed() {
        sliders.held.insert(spec.id, shown);
        // The words for the value were made before the slider took the change.
        ui.request_repaint();
    }
    let focused = response.focused();
    if response.pressed() {
        return Slid { focused, shown, save: None };
    }
    // Let go, or stepped without being held: saved when it is another value.
    let save = sliders.held.remove(spec.id).filter(|value| *value != saved && !spec.disabled);
    Slid { focused, shown, save }
}

/// A row with one choice. Each option of a [`choice_row`] is what is saved and what is shown.
pub struct ChoiceRow<'a, O = (String, String)> {
    /// Why the control cannot be used. Shown at the control and read with it.
    pub blocked: Option<Key>,
    /// The row's id among the settings the search finds.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The choice to show: the saved one.
    pub value: &'a str,
    /// The choices.
    pub options: &'a [O],
    /// Whether the row takes no change now.
    pub disabled: bool,
    /// What the core refused of the last change, in words.
    pub refusal: Option<&'a str>,
}

/// Draws a row with a select. Answers the choice to save when another one was chosen. Its host
/// sends the change.
pub fn choice_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, row: ChoiceRow<'_>) -> Option<String> {
    let field = select_field(&row);
    choice(ui, theme, page, row, Beside::default(), field).0
}

/// [`choice_row`] for a choice among many, found by typing a part of one of its names.
pub fn found_choice_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, row: ChoiceRow<'_, NamedOption<String>>) -> Option<String> {
    let (saved, options, disabled) = (row.value, row.options, row.disabled);
    choice(ui, theme, page, row, Beside::default(), |ui, label, hint| combo_field(ui, label, hint, saved, options, disabled)).0
}

pub(crate) fn language_choice(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, row: ChoiceRow<'_, NamedOption<String>>, extra: Option<&str>) -> Option<String> {
    let (saved, options, disabled) = (row.value, row.options, row.disabled);
    choice(ui, theme, page, row, Beside { extra, ..Beside::default() }, |ui, label, hint| combo_field(ui, label, hint, saved, options, disabled)).0
}

/// How long a choice is shown before the core's value follows.
const FOLLOWS_WITHIN: Duration = Duration::from_secs(1);

/// What was chosen in a [`combo_field`], and the saved value until then.
struct Asked {
    from: String,
    to: String,
    at: Instant,
    /// Whether the field took no change since: it waits for the answer.
    waited: bool,
}

/// A field with a choice among many, found by typing a part of one of its names. Answers the
/// choice to save when another one was chosen.
///
/// It shows the choice until `value` follows, or until the field takes a change again without
/// it: the old name between the two would leave a part of the new one selected.
pub fn combo_field(ui: &mut Ui<'_>, name: &str, hint: Option<&str>, value: &str, options: &[NamedOption<String>], disabled: bool) -> (Response, Option<String>) {
    let now = ui.input().time.unwrap_or_else(Instant::now);
    let asked = ui.local_mut("asked", || None::<Asked>, |asked| {
        if let Some(it) = asked {
            let answered = it.waited && !disabled;
            it.waited |= disabled;
            if value != it.from || answered || now.saturating_duration_since(it.at) >= FOLLOWS_WITHIN {
                *asked = None;
            }
        }
        asked.as_ref().map(|it| it.to.clone())
    });
    if asked.is_some() {
        ui.request_repaint_after(FOLLOWS_WITHIN);
    }
    let mut shown = asked.unwrap_or_else(|| value.to_owned());
    let before = shown.clone();
    let response = named_choice(ui, name, hint, &mut shown, options, disabled);
    if shown == before || disabled {
        return (response, None);
    }
    ui.local_mut("asked", || None::<Asked>, |asked| {
        *asked = Some(Asked { from: value.to_owned(), to: shown.clone(), at: now, waited: false });
    });
    (response, Some(shown))
}

/// What a row with a choice has besides the choice.
#[derive(Default)]
struct Beside<'a> {
    extra: Option<&'a str>,
    /// Why it takes no choice for now: work that is under way.
    work: Option<&'a FieldWork>,
    /// The button that reads the choices again.
    again: Option<Again>,
}

/// The button beside a choice that reads what there is to choose from again.
#[derive(Clone, Copy)]
pub struct Again {
    /// What it does, for its hint and for assistive technology.
    pub words: Key,
    pub disabled: bool,
}

/// [`choice_row`] for a choice that waits for work: the work shows in the field.
pub fn working_choice_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, row: ChoiceRow<'_>, work: Option<&FieldWork>) -> Option<String> {
    let field = select_field(&row);
    choice(ui, theme, page, row, Beside { work, ..Beside::default() }, field).0
}

/// [`choice_row`] with a button beside the field that reads the choices again. Answers whether it
/// was pressed too.
pub fn listed_choice_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, row: ChoiceRow<'_>, again: Again) -> (Option<String>, bool) {
    let field = select_field(&row);
    choice(ui, theme, page, row, Beside { again: Some(again), ..Beside::default() }, field)
}

/// The reasons that are work under way and not something to put right: what the field offers is
/// being read, or what was chosen is being taken over.
pub fn work_of(blocked: Option<Key>) -> Option<FieldWork> {
    let words = blocked.filter(|key| [feedback::LOADING, feedback::APPLYING].contains(key))?;
    Some(FieldWork { words: words.to_string(), fraction: None, with_amount: None, own: words == feedback::APPLYING })
}

/// Draws the button of [`Again`] for the row `name`, as a stop of Tab.
pub fn again_button(ui: &mut Ui<'_>, page: &mut PageUi<'_>, name: &str, description: Option<&str>, again: Again) -> Response {
    let response = again_icon(ui, page.theme(), name, description, again);
    if !again.disabled {
        page.tab_stop(&response);
    }
    response
}

/// [`again_button`] for a caller that tells the page of the stop itself.
pub fn again_icon(ui: &mut Ui<'_>, theme: &SegalTheme, name: &str, description: Option<&str>, again: Again) -> Response {
    let words = again.words.to_string();
    let (style, side) = crate::icon_square(ui, false);
    let response = ui.with_theme(style, |ui| {
        ui.button("").icon(IconName::Refresh).ghost().w(side).disabled(again.disabled)
            .aria_label([name, words.as_str()].join(": ")).row_description(description).response()
    });
    segal_cpui::tooltip(ui, theme, &response, &words);
    response
}

/// The select of a row: what draws it from the row's name and what describes it.
fn select_field<'a>(row: &ChoiceRow<'a>) -> impl FnOnce(&mut Ui<'_>, &str, Option<&str>) -> (Response, Option<String>) + use<'a> {
    let (saved, options, disabled) = (row.value, row.options, row.disabled);
    move |ui, label, hint| {
        let mut chosen = saved.to_owned();
        let response = ui.select(&mut chosen, options).w_fill().disabled(disabled).aria_label(label).row_description(hint).response();
        (response, (chosen != saved && !disabled).then_some(chosen))
    }
}

/// The row of a choice. `field` draws its control from its name and what describes it.
fn choice<O>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    page: &mut PageUi<'_>,
    row: ChoiceRow<'_, O>,
    beside: Beside<'_>,
    field: impl FnOnce(&mut Ui<'_>, &str, Option<&str>) -> (Response, Option<String>),
) -> (Option<String>, bool) {
    let label = row.label.to_string();
    let mut description = row.description.map(|key| key.to_string());
    if let Some(extra) = beside.extra {
        description = Some(match description {
            Some(hint) => format!("{hint}\n\n{extra}"),
            None => extra.to_string(),
        });
    }
    let (mut save, mut again_pressed) = (None, false);
    let under_way = work_of(row.blocked);
    let blocked = row.blocked.filter(|_| under_way.is_none()).map(|key| key.to_string());
    let work = beside.work.or(under_way.as_ref());
    page.row(ui, row.id, 0.0, |ui, page| {
        let control = |ui: &mut Ui<'_>| {
            let mut focused = false;
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let waits = work.map(|work| work.words.as_str());
                        let hint = [description.as_deref(), blocked.as_deref(), waits].into_iter().flatten().collect::<Vec<_>>().join(" ");
                        let hint = (!hint.is_empty()).then_some(hint.as_str());
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full gap-xs items-center">
                                {
                                    let response;
                                    (response, save) = working_field(ui, theme, work, |ui| field(ui, &label, hint));
                                    land(ui, page, row.id, &response, row.disabled);
                                    focused = response.focused();
                                    if let Some(again) = beside.again {
                                        let button = again_button(ui, page, &label, description.as_deref(), again);
                                        again_pressed = button.clicked() && !again.disabled;
                                        focused |= button.focused();
                                    }
                                }
                            </row>
                        });
                        said_under(ui, theme, blocked.as_deref(), row.refusal);
                    }
                </col>
            });
            focused
        };
        if row.id == crate::rvc_page::rows::SOURCE {
            segal_cpui::components::compact_field_row(ui, theme, &label, description.as_deref(), control);
        } else {
            // Keep the full source name on the control for screen readers and search.
            use crate::transcription_page::rows;
            use astarot_i18n::keys::cpui::settings::translation as words;
            let short = match row.id {
                rows::MIC_MODEL | rows::LISTENING_MODEL => words::SOURCE_MODEL.to_string(),
                rows::MIC_LANGUAGE | rows::LISTENING_LANGUAGE => words::SOURCE_LANGUAGE.to_string(),
                _ => label.clone(),
            };
            setting_row_with_focus(ui, theme, &short, description.as_deref(), control);
        }
    });
    (save, again_pressed)
}

/// A sample value as an empty field shows it, said to be an example. A field that refuses an
/// empty value shows its default this way, so that the sample does not look like the value in
/// use.
pub fn example_placeholder(value: &str) -> String {
    tr!(voice_ui::EXAMPLE, value = value).to_string()
}

/// The range a number field takes, from the definition that checks it. The numbers go in as
/// texts, so that a port reads 65535 and not a number grouped by the language.
pub fn range_placeholder(min: i64, max: i64) -> String {
    tr!(placeholder_text::RANGE, min = min.to_string(), max = max.to_string()).to_string()
}

/// What the text fields of a page hold while they are typed into.
///
/// The rules are the shipping app's for a text or a number entry (`useSettingsLogics.ts`): what
/// is typed is saved on Enter and when the keyboard leaves the field, a text that is the saved
/// one sends nothing, and Escape puts the saved text back. A text its page's check refuses is
/// not sent, and the reason is said under the field until it is typed over or given up.
#[derive(Debug, Default)]
pub struct Texts {
    confirming: Option<&'static str>,
    escaped: Option<&'static str>,
    fields: HashMap<&'static str, TextField>,
}

#[derive(Debug, Default)]
struct TextField {
    secret: bool,
    revised: bool,
    text: String,
    /// The saved value the text was last taken from.
    taken: Option<String>,
    /// Whether the field, or a control that stands with it, had the keyboard in the last frame.
    focused: bool,
    /// Why what is typed was not sent, in words.
    problem: Option<String>,
    /// Whether the text was sent and its answer was not taken into the field yet.
    sent: bool,
    /// The field as it was drawn last, for [`Texts::focus`].
    drawn: Option<Response>,
}

impl Texts {
    pub fn new() -> Self {
        Self::default()
    }

    /// After a field was drawn: the text to save, when Enter was pressed in it or the keyboard
    /// left it (`focused` is whether the field or a control that stands with it has the
    /// keyboard now) and the text is not the saved one.
    pub fn settle(&mut self, id: &'static str, saved: &str, focused: bool, submitted: bool) -> Option<String> {
        let field = self.fields.entry(id).or_default();
        let left = std::mem::replace(&mut field.focused, focused) && !focused;
        if !(submitted || (left && !field.secret)) || field.sent {
            return None;
        }
        field.problem = None;
        // Leaving a field sends only what was typed into it: a field that kept the value it
        // took sends nothing, also when the core saved another value meanwhile. Enter sends
        // what the field holds when it differs from the saved value.
        let edited = field.taken.as_deref() != Some(field.text.as_str());
        (field.revised || ((submitted || edited) && field.text != saved)).then(|| field.text.clone())
    }

    /// The text was sent: once the core has answered, the field takes the saved value again,
    /// also while it has the keyboard. After a refusal that is the value from before.
    pub fn sent(&mut self, id: &'static str) {
        let field = self.fields.entry(id).or_default();
        field.sent = true;
        field.revised = false;
    }

    /// Says under the field why its text was not sent, or stops saying it.
    pub fn set_problem(&mut self, id: &'static str, words: Option<String>) {
        self.fields.entry(id).or_default().problem = words;
    }

    /// Why the field's text was not sent.
    pub fn problem(&self, id: &str) -> Option<&str> {
        self.fields.get(id).and_then(|field| field.problem.as_deref())
    }

    /// Puts a text into the field, as if it was typed: a path a picker chose.
    pub fn put(&mut self, id: &'static str, text: &str) {
        let field = self.fields.entry(id).or_default();
        field.revised |= field.sent;
        field.sent = false;
        field.text = text.to_owned();
        field.problem = None;
    }

    /// Gives the keyboard to the field, from a button that goes away with what it removes: left
    /// there, the keyboard is lost.
    pub(crate) fn focus(&self, ui: &mut Ui<'_>, id: &str) {
        if let Some(drawn) = self.fields.get(id).and_then(|field| field.drawn) {
            ui.focus(&drawn);
        }
    }

    /// What the field holds now.
    pub fn text(&self, id: &str) -> Option<&str> {
        self.fields.get(id).map(|field| field.text.as_str())
    }

    /// Whether the field holds another text than the saved one it was last given: it was typed
    /// into, or a picker's choice was put into it.
    pub fn is_changed(&self, id: &str) -> bool {
        self.fields.get(id).is_some_and(|field| field.taken.as_deref() != Some(field.text.as_str()))
    }

    pub(crate) fn escaped_pair(&mut self, url: &str, key: &str) -> bool {
        if !self.escaped.is_some_and(|id| id == url || id == key) { return false; }
        self.escaped = None;
        self.forget(url);
        self.forget(key);
        true
    }

    pub(crate) fn delete_key(&mut self, ui: &mut Ui<'_>, page: &mut PageUi<'_>, id: &'static str, label: &str, words: &str, off: bool) -> (bool, bool) {
        if self.confirming == Some(id) && (off || ui.key_pressed(cpui::Key::Escape)) { self.confirming = None; }
        let mut button = |ui: &mut Ui<'_>, words: &str| {
            let title = format!("{label}: {words}");
            let icon_only = self.confirming != Some(id);
            let response = if icon_only {
                let (style, side) = crate::icon_square(ui, true);
                ui.with_theme(style, |ui| {
                    ui.button("").w(side).icon(IconName::Trash).small().ghost().disabled(off).aria_label(&title).response()
                })
            } else {
                ui.button(words).small().ghost().disabled(off).aria_label(&title).response()
            };
            if icon_only {
                segal_cpui::tooltip(ui, page.theme(), &response, &title);
            }
            if !off { page.tab_stop(&response); }
            response
        };
        if self.confirming != Some(id) {
            let ask = button(ui, words);
            if ask.clicked() && !off {
                self.confirming = Some(id);
                ui.request_repaint();
            }
            return (false, ask.focused());
        }
        ui.text(feedback::DELETE_PROMPT.to_string()).w_fill();
        let cancel = button(ui, &feedback::DELETE_CANCEL.to_string());
        let confirm = button(ui, &feedback::DELETE_CONFIRM.to_string());
        if cancel.clicked() || confirm.clicked() {
            self.confirming = None;
            ui.request_repaint();
        }
        (confirm.clicked() && !cancel.clicked() && !off, cancel.focused() || confirm.focused())
    }

    /// One field is no longer drawn while its page is: it gives up the keyboard, and what was
    /// typed into it is dropped for the saved value.
    pub fn forget(&mut self, id: &str) {
        if self.confirming == Some(id) { self.confirming = None; }
        self.fields.remove(id);
    }

    /// The page is no longer shown: the fields that had the keyboard and were changed, with what
    /// they hold. The page saves them as when the keyboard leaves a field, since a field that
    /// is not drawn cannot notice that it left. A field that only had the keyboard sends
    /// nothing, as on leaving it.
    pub fn take_left(&mut self) -> Vec<(&'static str, String)> {
        self.confirming = None;
        self.fields.retain(|_, field| !field.secret);
        let mut left = Vec::new();
        for (id, field) in &mut self.fields {
            if std::mem::take(&mut field.focused) && !field.sent && (field.revised || field.taken.as_deref() != Some(field.text.as_str())) {
                left.push((*id, field.text.clone()));
            }
        }
        left.sort_by_key(|(id, _)| *id);
        left
    }
}

/// One text field of a page's [`Texts`].
pub struct TextSpec<'a> {
    /// Why the control cannot be used. Shown at the control and read with it.
    pub blocked: Option<Key>,
    /// Inclusive limits, kept visible even when the field has a value.
    pub range: Option<(i64, i64)>,
    /// The field's id among its page's texts: the row's id for a row with one field.
    pub id: &'static str,
    /// The field's name for assistive technology.
    pub name: &'a str,
    /// The description of the field's row, which the field carries for assistive technology.
    pub description: Option<&'a str>,
    /// The saved value.
    pub saved: &'a str,
    /// What the field shows while it is empty: what empty means there, or the shape of a value
    /// it takes. None only where the row already says that beside the field, or where a sample
    /// would read as a value of the user's.
    pub placeholder: Option<&'a str>,
    /// The field's width; none fills the row.
    pub width: Option<f32>,

    /// Whether the field takes no typing now: the core is not ready.
    pub disabled: bool,
    /// Whether a change of the field waits for the core's answer: it keeps what was sent and
    /// takes no typing meanwhile.
    pub pending: bool,
}

/// Draws a text field. Answers whether it has the keyboard and whether Enter was pressed in it;
/// its host then asks [`Texts::settle`] for the text to save.
pub fn text_field(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>) -> (bool, bool) {
    text_field_opts(ui, page, texts, spec, InputKind::Plain)
}

/// [`text_field`], for a filesystem path: monospace face so backslashes stay backslashes in
/// Japanese fonts (`DESIGN.md`), and a tooltip showing the full path when it is clipped inside the
/// input box.
pub fn path_text_field(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>) -> (bool, bool) {
    text_field_opts(ui, page, texts, spec, InputKind::Path)
}

/// [`text_field`], that hides what is typed when `secret`: a key or a password.
pub fn text_field_with(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>, secret: bool) -> (bool, bool) {
    text_field_opts(ui, page, texts, spec, if secret { InputKind::Secret } else { InputKind::Plain })
}

pub(crate) fn multiline_field(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>) -> (bool, bool) {
    text_field_opts(ui, page, texts, spec, InputKind::Multiline)
}

enum InputKind { Plain, Secret, Path, Multiline }

fn text_field_opts(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>, kind: InputKind) -> (bool, bool) {
    if spec.pending { ui.request_repaint_after(Duration::from_millis(100)); }
    let field = texts.fields.entry(spec.id).or_default();
    field.secret = matches!(kind, InputKind::Secret);
    // What is typed is not replaced under the keyboard, nor what was sent while it waits. Once
    // what was sent is answered, the field shows what the core kept.
    let answered = !spec.pending && std::mem::take(&mut field.sent);
    if answered || (!spec.pending && !field.focused && field.taken.as_deref().is_none_or(|old| old == field.text && old != spec.saved)) {
        // What was typed is given up for the saved value, and so is what was said of it.
        if field.text != spec.saved {
            field.problem = None;
        }
        field.text = spec.saved.to_owned();
        field.taken = Some(spec.saved.to_owned());
    }
    let disabled = spec.disabled;
    let before = field.text.clone();
    let reason = spec.blocked.map(|key| key.to_string());
    let range = spec.range.map(|(min, max)| range_placeholder(min, max));
    let hint = [spec.description, reason.as_deref(), range.as_deref(), field.problem.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let mut style = ui.theme();
    if field.problem.is_some() {
        style.border = style.danger;
        style.border_strong = style.danger;
        style.ring = style.danger;
    }
    let response = ui.with_theme(style, |ui| {
        let input = ui.text_input(&mut field.text).disabled(disabled).aria_label(spec.name).row_description((!hint.is_empty()).then_some(hint.as_str()));
        // CPUI draws the placeholder only while the value is empty, and it hides what is typed
        // into a secret field, never the placeholder.
        let input = match spec.placeholder { Some(placeholder) => input.placeholder(placeholder), None => input };
        let input = match kind {
            InputKind::Plain => input,
            InputKind::Multiline => input.multiline(4),
            InputKind::Secret => input.password(),
            InputKind::Path => input.mono(),
        };
        match spec.width {
            Some(width) => input.w(width).response(),
            None => input.w_fill().response(),
        }
    });
    let tip = match kind {
        InputKind::Path if !before.is_empty() => Some(before.as_str()),
        _ => field.problem.as_deref(),
    };
    if let Some(tip) = tip {
        segal_cpui::tooltip(ui, page.theme(), &response, tip);
    }
    if let Some(words) = range {
        ui.text(words).text_color(style.muted_foreground);
    }
    if let Some(words) = reason {
        ui.text(words).w_fill().text_color(style.warning);
    }

    if field.text != before {
        field.revised |= field.sent;
        field.sent = false;
        // Typed over: what was said of the text before no longer holds.
        field.problem = None;
    }
    land(ui, page, spec.id, &response, disabled);
    field.drawn = Some(response);
    let focused = response.focused();
    // CPUI takes the keyboard out of the field on Escape, in the same frame.
    if (focused || response.lost_focus()) && ui.key_pressed(cpui::Key::Escape) {
        // The saved text again, and nothing is sent. It is what an edit is told from from now
        // on: a text typed after it that differs is an edit, even when it is the one before.
        field.revised = false;
        texts.escaped = Some(spec.id);
        texts.confirming = None;
        field.text = spec.saved.to_owned();
        field.taken = Some(spec.saved.to_owned());
        field.problem = None;
        ui.request_repaint();
        return (focused, false);
    }
    (focused, response.submitted())
}

/// A row with one text field: a setting that is a text or a number.
pub struct TextRow<'a> {
    /// Why the control cannot be used. Shown at the control and read with it.
    pub blocked: Option<Key>,
    /// Inclusive limits, kept visible even when the field has a value.
    pub range: Option<(i64, i64)>,
    /// The row's id: among the settings the search finds, and among its page's texts.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The saved value, as the field shows it.
    pub saved: &'a str,
    /// What the field shows while it is empty ([`TextSpec::placeholder`]).
    pub placeholder: Option<String>,
    pub width: f32,
    /// Whether the row takes no change now: the core is not ready.
    pub disabled: bool,
    /// Whether the row's last change waits for the core's answer.
    pub pending: bool,
    /// What the core refused of the last change, in words.
    pub refusal: Option<&'a str>,
}

/// Draws a row with a text field. Answers the text to save, once: on Enter or when the keyboard
/// leaves the field, when it is not the saved one. Its host checks the text, and sends it
/// ([`Texts::sent`]) or says why it is not sent ([`Texts::set_problem`]).
pub fn text_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, texts: &mut Texts, row: TextRow<'_>) -> Option<String> {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let (mut focused, mut submitted) = (false, false);
    page.row(ui, row.id, 0.0, |ui, page| {
        setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let spec = TextSpec { blocked: row.blocked, range: row.range, id: row.id, name: &label, description: description.as_deref(), saved: row.saved, placeholder: row.placeholder.as_deref(), width: (row.width > 0.).then_some(row.width), disabled: row.disabled, pending: row.pending };
                        (focused, submitted) = text_field(ui, page, texts, spec);
                        said_under(ui, theme, None, texts.problem(row.id).or(row.refusal));
                    }
                </col>
            });
            focused
        });
    });
    texts.settle(row.id, row.saved, focused, submitted)
}

/// A row with an API key.
pub struct KeyRow<'a> {
    /// The row's id: among the settings the search finds, and among its page's texts.
    pub id: &'static str,
    /// The key's name in its endpoints (`/set/data/<name>`, `/delete/data/<name>`).
    pub name: &'static str,
    pub label: Key,
    pub description: Option<&'a str>,
    /// Whether a key is saved. The key itself is never read.
    pub has_key: bool,
    /// Where the user gets a key, when the service has such a page.
    pub page_url: Option<&'static str>,
    /// An address of the service that the core did not save alone because a key is saved: a
    /// key typed now goes with it (`/set/data/<name>_and_url`), so that it never reaches the
    /// address saved before.
    pub pair_url: Option<&'a str>,
    /// What the empty field shows, where pasting an API key is not what it asks for (a client
    /// secret, or a server that needs no key). None asks for the API key, or for a new one
    /// while a key is saved.
    pub placeholder: Option<Key>,
}

/// What a key field shows while it is empty, which is how it is always drawn: the words its row
/// asks for, else the API key to paste, or a new one to replace the saved key with. Never a
/// sample that looks like a key.
pub fn key_placeholder(has_key: bool, asked: Option<Key>) -> String {
    asked.unwrap_or(if has_key { placeholder_text::API_KEY_REPLACE } else { placeholder_text::API_KEY }).to_string()
}

/// Draws a row with an API key: whether one is saved, a field that hides what is typed, and the
/// way to delete the saved key. What is typed is sent only on Enter; an empty field keeps the saved key. Answers what was done ([`KeyAction`]).
#[allow(clippy::too_many_arguments)]
pub fn key_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, texts: &mut Texts, writes: &mut Writes, link: Option<&CoreLink>, ready: bool, row: KeyRow<'_>) -> KeyAction {
    service_key_row(ui, theme, page, texts, writes, link, ready, row, false)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn service_key_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, texts: &mut Texts, writes: &mut Writes, link: Option<&CoreLink>, ready: bool, row: KeyRow<'_>, compact: bool) -> KeyAction {
    use astarot_i18n::keys::config_page::common as common_text;
    use astarot_i18n::keys::cpui::settings::translation as key_text;

    let label = row.label.to_string();
    let placeholder = key_placeholder(row.has_key, row.placeholder);
    let pending = writes.is_pending(row.id);
    let refusal = writes.refusal(row.id).map(str::to_owned);
    let (mut focused, mut submitted, mut delete, mut get_key) = (false, false, false, false);
    let mut sent_with = None;
    let details = row.description;
    setting_row_with_focus(ui, theme, &label, details, |ui| {
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-xs">
                {
                    let state = if pending { feedback::SAVING } else if row.has_key { key_text::KEY_SAVED } else { key_text::KEY_NONE };
                    if !compact {
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full text-description text-secondary">{state.to_string()}</text>
                        });
                    }
                    // Where the key typed next goes, while it is not the address saved.
                    if let Some(url) = row.pair_url {
                        let words = tr!(key_text::KEY_WITH_URL, url = url).to_string();
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full text-description text-state-failed">{words}</text>
                        });
                    }
                    let spec = TextSpec { blocked: None, range: None, id: row.id, name: &label, description: row.description, saved: "", placeholder: Some(&placeholder), width: None, disabled: !ready, pending };
                    let controls = if compact && texts.confirming != Some(row.id) && ui.available_width() > 260. * theme.ui_scaling_percent as f32 / 100. {
                        ui.row().items_center()
                    } else {
                        ui.column()
                    };
                    controls.w_fill().gap(theme.spacing.xsmall).children(|ui| {
                        (focused, submitted) = text_field_with(ui, page, texts, spec, true);
                        if compact {
                            let short = if pending { feedback::SAVING } else if row.has_key { key_text::SAVED_SHORT } else { key_text::EMPTY_SHORT };
                            let color = if row.has_key && !pending { theme.palette.success } else { theme.palette.secondary_text };
                            ui.row().rounded(theme.radii.group).bg(theme.palette.canvas).px(theme.spacing.small).children(|ui| {
                                ui.text(short.to_string()).text_size(theme.typography.description).text_color(color);
                            });
                        }
                        if row.has_key {
                            let words = key_text::DELETE_KEY.to_string();
                            let (confirmed, active) = texts.delete_key(ui, page, row.id, &label, &words, !ready || pending);
                            delete = confirmed;
                            focused |= active;
                        }
                        if row.page_url.is_some() {
                            // Short on the button, so that it fits a narrow window; whole for
                            // assistive technology.
                            let said = [label.to_string(), common_text::OPEN_AUTH_KEY_WEBPAGE.to_string()].join(": ");
                            let (style, side) = crate::icon_square(ui, true);
                            let button = ui.with_theme(style, |ui| {
                                ui.button("").w(side).icon(IconName::ExternalLink).small().ghost().aria_label(&said).row_description(row.description).response()
                            });
                            segal_cpui::tooltip(ui, theme, &button, &said);
                            page.tab_stop(&button);
                            get_key = button.clicked();
                            focused |= button.focused();
                        }
                    });
                    said_under(ui, theme, None, texts.problem(row.id).or(refusal.as_deref()));
                }
            </col>
        });
        focused
    });
    if let Some(typed) = texts.settle(row.id, "", focused, submitted)
        && ready && !pending && !delete
        && !typed.trim().is_empty()
        && let Some(link) = link
    {
        let sent = if let Some(provider) = CredentialProvider::from_auth_key_endpoint(row.name) {
            let command = match row.pair_url {
                Some(url) => {
                    let payload = serde_json::json!({ "url": url, "auth_key": typed });
                    let input = Result::<KeyAndUrl, KeyAndUrlError>::from_request(&payload);
                    CoreCommand::SetCredentialWithUrl { provider, input }
                }
                None => CoreCommand::SetCredential { provider, key: SecretKeyInput(Some(typed)) },
            };
            writes.send_command(link, row.id, command)
        } else {
            debug_assert!(false, "unregistered CredentialProvider: {}", row.name);
            false
        };
        if sent {
            texts.sent(row.id);
            sent_with = row.pair_url.map(str::to_owned);
        }
    }
    if delete && let Some(link) = link {
        // What was typed over the saved key is given up with it: it is not sent later when the
        // keyboard leaves the row.
        texts.focus(ui, row.id);
        texts.forget(row.id);
        if let Some(provider) = CredentialProvider::from_auth_key_endpoint(row.name) {
            writes.send_command(link, row.id, CoreCommand::DeleteCredential(provider));
        } else {
            debug_assert!(false, "unregistered CredentialProvider: {}", row.name);
        }
        ui.request_repaint();
    }
    KeyAction { get_key, sent_with }
}

/// What a key row did in a frame.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KeyAction {
    /// The page that gives keys was asked for: its host opens it.
    pub get_key: bool,
    /// A key was sent together with this address (`/set/data/<name>_and_url`). A key sent alone
    /// or a deletion leaves it `None`.
    pub sent_with: Option<String>,
}

/// Whether `url` uses plain HTTP or plain WebSocket to a non-loopback address (LAN),
/// where traffic crosses the local network without transport encryption (ADR-030).
pub fn is_plaintext_lan_url(url: &str) -> bool {
    let trimmed = url.trim();
    let rest = if let Some(prefix) = trimmed.get(..7).filter(|p| p.eq_ignore_ascii_case("http://")) {
        &trimmed[prefix.len()..]
    } else if let Some(prefix) = trimmed.get(..5).filter(|p| p.eq_ignore_ascii_case("ws://")) {
        &trimmed[prefix.len()..]
    } else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty() && !astarot_core::net_policy::is_loopback_url(trimmed)
}

/// Whether `url` is a valid API URL targeting this PC or the LAN (plain HTTP or HTTPS),
/// where an OpenAI-compatible server may be used without an API key (ADR-030).
pub fn is_local_or_lan_url(url: &str) -> bool {
    let trimmed = url.trim();
    if astarot_core::net_policy::validate_api_url(trimmed, false).is_err() {
        return false;
    }
    let Some((_, after)) = trimmed.split_once("://") else { return false };
    let authority = after.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    astarot_core::net_policy::is_local_host(host)
}

/// Shows an unencrypted LAN transmission warning when `url` is a plain `http://` or `ws://`
/// address targeting another PC on the LAN (ADR-030).
pub fn show_plaintext_lan_warning(ui: &mut Ui<'_>, theme: &SegalTheme, url: &str) {
    if is_plaintext_lan_url(url) {
        segal_cpui::view!(ui, theme, {
            <status_readout tone={ReadoutTone::Warning} message={&feedback::PLAINTEXT_LAN_WARNING.to_string()} />
        });
    }
}

/// Shows a copyable minimal startup command hint for a remote server on another PC.
pub fn show_remote_command_hint(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, command: &str) {
    let hint = feedback::REMOTE_COMMAND_HINT.to_string();
    ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
        page.tab_stop(&crate::resources_page::info(ui, theme, &hint, &hint));
        ui.text(command).mono().truncate().w_fill().text_size(theme.typography.description).selectable();
        let copy = segal_cpui::copy_button(ui, theme, &astarot_i18n::keys::cpui::settings::translation::COPY_COMMAND.to_string(), command);
        page.tab_stop(&copy);
        segal_cpui::tooltip(ui, theme, &copy, command);
    });
}

/// Cached metadata for an optional remote speech.cpp Bearer key stored in the OS secret store.
/// Never holds or displays the raw secret.
#[derive(Default)]
pub struct RemoteSecret {
    pub configured: bool,
    pub stored: bool,
    pub loaded: bool,
    slot: RequestSlot,
}

impl RemoteSecret {
    pub fn read(&mut self, link: &CoreLink, name: &str) {
        if let Some(target) = RemoteSecretTarget::from_endpoint_name(name) {
            self.slot.send_command(link, CoreCommand::GetRemoteSecretStatus(target));
        } else {
            debug_assert!(false, "unregistered RemoteSecretTarget: {name}");
        }
    }

    pub fn poll(&mut self, link: &CoreLink) -> bool {
        if let Some(reply) = self.slot.poll(link) {
            if let Ok(value) = reply.outcome {
                self.configured = value["configured"] == true;
                self.stored = value["stored"] == true;
                self.loaded = true;
            }
            return true;
        }
        false
    }

    pub fn is_pending(&self) -> bool {
        self.slot.is_pending()
    }
}

/// Parameters for an optional external speech.cpp Bearer API key row.
pub struct RemoteSecretRow<'a> {
    pub id: &'static str,
    /// Endpoint suffix (e.g. `"realtime_asr_auth_key"`, `"tts_japanese_auth_key"`).
    pub name: &'static str,
    pub label: Key,
    pub pair_url: Option<&'a str>,
}

/// Draws an optional external speech.cpp Bearer API key row backed by `/get|set|delete/data/<name>`.
/// Sends a plain key string on Enter, or `{"url", "auth_key"}` when `pair_url` is set after
/// `CREDENTIAL_REENTRY_REQUIRED`. Returns `sent_with` if a paired key was submitted.
#[allow(clippy::too_many_arguments)]
pub fn remote_secret_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    page: &mut PageUi<'_>,
    texts: &mut Texts,
    writes: &mut Writes,
    secret: &RemoteSecret,
    link: Option<&CoreLink>,
    ready: bool,
    row: RemoteSecretRow<'_>,
) -> Option<String> {
    let label = row.label.to_string();
    let placeholder = if secret.configured {
        placeholder_text::API_KEY_REPLACE.to_string()
    } else {
        feedback::REMOTE_KEY_PLACEHOLDER.to_string()
    };
    let pending = writes.is_pending(row.id) || secret.is_pending();
    let refusal = writes.refusal(row.id).map(str::to_owned);
    let (mut focused, mut submitted, mut delete) = (false, false, false);
    let mut sent_with = None;
    setting_row_with_focus(ui, theme, &label, None, |ui| {
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-xs">
                {
                    let state = if writes.is_pending(row.id) {
                        feedback::SAVING
                    } else if !secret.configured {
                        feedback::REMOTE_KEY_NOT_SET
                    } else if secret.stored {
                        feedback::REMOTE_KEY_STORED
                    } else {
                        feedback::REMOTE_KEY_MEMORY
                    };
                    ui.text(state.to_string())
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                    if let Some(url) = row.pair_url {
                        let words = tr!(feedback::KEY_WITH_URL, url = url).to_string();
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full text-description text-state-failed">{words}</text>
                        });
                    }
                    let spec = TextSpec {
                        blocked: None,
                        range: None,
                        id: row.id,
                        name: &label,
                        description: None,
                        saved: "",
                        placeholder: Some(&placeholder),
                        width: None,
                        disabled: !ready,
                        pending,
                    };
                    (focused, submitted) = text_field_with(ui, page, texts, spec, true);
                    if secret.configured {
                        let words = feedback::DELETE_KEY.to_string();
                        let (confirmed, active) = texts.delete_key(ui, page, row.id, &label, &words, !ready || pending);
                        delete = confirmed;
                        focused |= active;
                    }
                    said_under(ui, theme, None, texts.problem(row.id).or(refusal.as_deref()));
                }
            </col>
        });
        focused
    });
    if let Some(typed) = texts.settle(row.id, "", focused, submitted)
        && ready
        && !pending
        && !delete
        && !typed.trim().is_empty()
        && let Some(link) = link
    {
        let payload = match row.pair_url {
            Some(url) => serde_json::json!({ "url": url, "auth_key": typed.trim() }),
            None => serde_json::json!(typed.trim()),
        };
        let sent = if let Some(target) = RemoteSecretTarget::from_endpoint_name(row.name) {
            let request = Result::<SpeechRemoteAuthKey, SpeechRemoteAuthKeyError>::from_request(&payload);
            writes.send_command(link, row.id, CoreCommand::SetRemoteSecret { target, request })
        } else {
            debug_assert!(false, "unregistered RemoteSecretTarget: {}", row.name);
            false
        };
        if sent {
            texts.sent(row.id);
            sent_with = row.pair_url.map(str::to_owned);
        }
    }
    if delete && let Some(link) = link {
        texts.focus(ui, row.id);
        texts.forget(row.id);
        if let Some(target) = RemoteSecretTarget::from_endpoint_name(row.name) {
            writes.send_command(link, row.id, CoreCommand::DeleteRemoteSecret(target));
        } else {
            debug_assert!(false, "unregistered RemoteSecretTarget: {}", row.name);
        }
        ui.request_repaint();
    }
    sent_with
}

pub(crate) fn api_heading(label: Key, count: usize, total: usize) -> String {
    let state = tr!(astarot_i18n::keys::cpui::settings::translation::CONFIGURED_COUNT, count = count, total = total);
    format!("{label} · {state}")
}

pub(crate) fn save_keys_hint(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>) {
    use astarot_i18n::keys::cpui::settings::translation as text;
    let line = crate::resources_page::quiet_line_with_hint(ui, theme, &text::SAVE_KEY.to_string(), &text::KEY_ENTER.to_string());
    page.tab_stop(&line);
}

pub(crate) fn recommendation(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, reason: &str) {
    let label = astarot_i18n::keys::recommended::BADGE.to_string();
    ui.row().items_center().gap(theme.spacing.xsmall).children(|ui| {
        segal_cpui::status_badge(ui, theme, ReadoutTone::Active, &label);
        page.tab_stop(&crate::resources_page::info(ui, theme, &label, reason));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_states_and_disconnection_are_specific_to_the_row() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut writes = Writes::new();
        writes.hold_for_test("provider");
        assert_eq!(writes.list_state("provider", false, false), feedback::LOADING);
        assert_eq!(writes.list_state("other", false, false), feedback::NO_MODELS);
        let writes = writes.disconnected();
        assert!(!writes.has_pending());
        assert_eq!(writes.list_state("provider", false, false), feedback::LIST_FAILED);
        assert_eq!(writes.refusal("provider"), Some(feedback::SAVE_FAILED.to_string().as_str()));
    }

    #[test]
    fn a_choice_stays_in_its_field_until_the_core_has_it_or_refuses_it() {
        use cpui::{Context, Key as Button, Offscreen};

        struct Field {
            value: String,
            busy: bool,
            asked: Vec<String>,
        }
        impl cpui::App for Field {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let options = [("ja", "日本語"), ("en", "英語（アイルランド）"), ("ko", "韓国語")].map(|(id, name)| NamedOption { value: id.to_owned(), label: name.to_owned(), also: Vec::new() });
                let (_, chosen) = ui.key("field", |ui| combo_field(ui, "言語", None, &self.value, &options, self.busy));
                if let Some(chosen) = chosen {
                    self.asked.push(chosen);
                    self.busy = true;
                }
            }
        }
        let mut field = Field { value: "ja".into(), busy: false, asked: Vec::new() };
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(400.0, 400.0, 1.0).expect("offscreen");
        let start = Instant::now();
        let mut ms = 0;
        let mut frame = |ctx: &mut Context, field: &mut Field, key: Option<Button>| {
            ms += 16;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            if let Some(key) = key {
                ctx.input.push_key(key);
            }
            let _ = ctx.frame(&mut target, field);
            ctx.accessibility().nodes.iter().find(|(_, n)| n.label() == Some("言語")).and_then(|(_, n)| n.value().map(str::to_owned)).expect("the field")
        };
        frame(&mut ctx, &mut field, None);
        // While the list is open, a reader hears the option the arrows are on.
        for (key, heard) in [(Button::Tab, "日本語"), (Button::Down, "日本語"), (Button::Down, "英語（アイルランド）"), (Button::Escape, "日本語")] {
            assert_eq!(frame(&mut ctx, &mut field, Some(key)), heard);
        }
        assert!(field.asked.is_empty(), "nothing was chosen yet");
        for key in [Button::Tab, Button::Down, Button::Down] {
            frame(&mut ctx, &mut field, Some(key));
        }
        assert_eq!(frame(&mut ctx, &mut field, Some(Button::Enter)), "英語（アイルランド）");
        assert_eq!(field.asked, ["en"], "asked once");
        for _ in 0..3 {
            assert_eq!(frame(&mut ctx, &mut field, None), "英語（アイルランド）", "the old name does not come back");
        }
        (field.value, field.busy) = ("en".into(), false);
        assert_eq!(frame(&mut ctx, &mut field, None), "英語（アイルランド）");

        // Refused: the field takes a change again, and the core kept what it had.
        for key in [Button::Down, Button::Down, Button::Enter] {
            frame(&mut ctx, &mut field, Some(key));
        }
        assert_eq!(field.asked, ["en", "ko"]);
        assert_eq!(frame(&mut ctx, &mut field, None), "韓国語");
        field.busy = false;
        assert_eq!(frame(&mut ctx, &mut field, None), "英語（アイルランド）");
    }

    #[test]
    fn a_save_expires_once_at_five_seconds_and_keeps_the_latest_switch_position() {
        let mut save = Pending::new("/set/enable/example");
        assert_eq!(save.switch(), Some(true));
        save.next = Some(QueuedWrite {
            command: CoreCommand::SetSwitch {
                switch: astarot_core::dispatch::CoreSwitch::OverlayDesktop,
                enabled: false,
            },
            draft: None,
        });
        assert_eq!(save.switch(), Some(false));
        save.next = Some(QueuedWrite {
            command: CoreCommand::SetSwitch {
                switch: astarot_core::dispatch::CoreSwitch::OverlayDesktop,
                enabled: true,
            },
            draft: None,
        });
        assert_eq!(save.switch(), Some(true));
        assert!(!save.expire(save.since + Duration::from_millis(4999)));
        assert!(save.expire(save.since + Duration::from_secs(5)));
        assert!(!save.expire(save.since + Duration::from_secs(6)));
    }

    #[test]
    fn browser_sign_in_waits_for_the_core_while_sign_out_keeps_the_save_deadline() {
        for command in [CoreCommand::ChatgptPlanSignIn, CoreCommand::TalkAiChatgptPlanSignIn] {
            let mut request = Pending::new(command.endpoint());
            assert!(!request.expire(request.since + Duration::from_secs(5)));
            assert!(!request.expire(request.since + Duration::from_secs(180)));
            assert!(!request.expired);
        }
        let mut sign_out = Pending::new(CoreCommand::TalkAiChatgptPlanSignOut.endpoint());
        assert!(sign_out.expire(sign_out.since + Duration::from_secs(5)));
    }

    #[test]
    fn escape_discards_the_key_and_a_late_reentry_reply_for_either_service() {
        for (url, key) in [("translation.openai_compatible_url", "translation.openai_compatible_auth_key"),
            ("transcription.custom_whisper_url", "transcription.custom_whisper_auth_key")] {
            for focus in [url, key] {
                let mut texts = Texts::new();
                let mut writes = Writes::new();
                let mut target = Destination { sent: Some("https://cancelled.invalid".into()), ..Destination::default() };
                texts.put(key, "synthetic");
                texts.escaped = Some(focus);
                target.cancel_escape(&mut texts, &mut writes, url, key);
                writes.codes.insert(url, CREDENTIAL_REENTRY_REQUIRED.into());
                writes.answer_for_test(url, Some("re-enter"));
                target.poll(&mut writes, url, key);
                assert_eq!(target.candidate, None);
                assert_eq!(texts.text(key), None);
            }
        }
    }

    #[test]
    fn a_secret_requires_enter_and_never_repeats_on_blur_or_page_exit() {
        let mut texts = Texts::new();
        let field = texts.fields.entry("key").or_default();
        field.secret = true;
        field.text = "synthetic".into();
        assert_eq!(texts.settle("key", "", true, false), None);
        assert_eq!(texts.settle("key", "", false, false), None);
        assert_eq!(texts.settle("key", "", true, true).as_deref(), Some("synthetic"));
        texts.sent("key");
        assert_eq!(texts.settle("key", "", true, true), None);
        assert!(texts.take_left().is_empty());
        assert_eq!(texts.text("key"), None);
    }

    #[test]
    fn a_row_that_was_refused_says_so_until_it_is_changed_again() {
        let mut writes = Writes::new();
        assert_eq!(writes.refusal("a"), None);
        assert!(!writes.is_pending("a"));
        writes.refuse_for_test("a", "No.");
        assert_eq!(writes.refusal("a"), Some("No."));
        assert_eq!(writes.refusal("b"), None, "a refusal is its row's alone");
        writes.codes.insert("a", "settings_changed".into());
        writes.refuse_for_test("b", "Keep this.");
        writes.clear_refusal("a");
        assert!(writes.refusal("a").is_none() && writes.refusal_code("a").is_none());
        assert_eq!(writes.refusal("b"), Some("Keep this."));
    }

    #[test]
    fn a_text_is_saved_on_enter_or_when_the_keyboard_leaves_and_only_when_it_changed() {
        let mut texts = Texts::new();
        texts.put("port", "9001");
        // Typing, with the keyboard in the field: nothing to save yet.
        assert_eq!(texts.settle("port", "9000", true, false), None);
        // Enter.
        assert_eq!(texts.settle("port", "9000", true, true), Some("9001".to_owned()));
        // The keyboard leaves: once, and not again while it stays away.
        assert_eq!(texts.settle("port", "9000", false, false), Some("9001".to_owned()));
        assert_eq!(texts.settle("port", "9000", false, false), None);
        // The saved text sends nothing, on Enter or on leaving.
        assert_eq!(texts.settle("port", "9001", true, true), None);
        assert_eq!(texts.settle("port", "9001", false, false), None);

        // Why a text was not sent is said until the next try or until it is put right.
        texts.set_problem("port", Some("No.".to_owned()));
        assert_eq!(texts.problem("port"), Some("No."));
        assert_eq!(texts.problem("address"), None, "a problem is its field's alone");
        assert_eq!(texts.settle("port", "9000", true, true), Some("9001".to_owned()));
        assert_eq!(texts.problem("port"), None);
    }

    #[test]
    fn the_fields_that_had_the_keyboard_are_given_once_when_their_page_goes() {
        let mut texts = Texts::new();
        texts.put("port", "9001");
        texts.put("address", "127.0.0.2");
        texts.settle("port", "9000", true, false);
        texts.settle("address", "127.0.0.1", false, false);
        assert!(texts.is_changed("port"));
        assert_eq!(texts.take_left(), [("port", "9001".to_owned())]);
        assert!(texts.take_left().is_empty());
        assert_eq!(texts.text("address"), Some("127.0.0.2"));

        // A field that had the keyboard and still holds the saved text it was given sends
        // nothing: the path of the default folder is not written as a folder of the user's.
        let field = texts.fields.entry("folder").or_default();
        (field.text, field.taken) = ("C:\\logs".to_owned(), Some("C:\\logs".to_owned()));
        texts.settle("folder", "C:\\logs", true, false);
        assert!(!texts.is_changed("folder"));
        assert!(texts.take_left().is_empty());
    }

    #[test]
    fn an_empty_field_says_what_empty_means_and_a_sample_says_it_is_one() {
        let _language = astarot_i18n::testing::use_language("en");
        // A default a field refuses empty for is a sample, not the value in use.
        assert_eq!(example_placeholder("127.0.0.1"), "e.g. 127.0.0.1");
        // The numbers are not grouped by the language: a port is 65535.
        assert_eq!(range_placeholder(1, 65535), "1 to 65535");
        assert_eq!(range_placeholder(-24, 24), "-24 to 24");
        // A key field asks for a key, and for a new one while one is saved.
        assert_eq!(key_placeholder(false, None), "Paste the API key");
        assert_eq!(key_placeholder(true, None), "Replace with a new key");
        // The words a row asks for stand in both states: a client secret is not an API key.
        assert_eq!(key_placeholder(false, Some(placeholder_text::PAPAGO_SECRET)), "Paste the Client Secret");
        assert_eq!(key_placeholder(true, Some(placeholder_text::PAPAGO_SECRET)), "Paste the Client Secret");
    }

    #[test]
    fn the_placeholders_of_the_shared_rows_are_japanese_too() {
        let _language = astarot_i18n::testing::use_language("ja");
        assert_eq!(example_placeholder("127.0.0.1"), "例: 127.0.0.1");
        assert_eq!(range_placeholder(1, 65535), "1〜65535");
        assert_eq!(key_placeholder(false, None), "APIキーを貼り付け");
        assert_eq!(key_placeholder(true, None), "新しいキーで置き換える");
    }

    /// P2 #13 of the impeccable critique: CPUI's switch keeps its 36 × 20 px target at any UI
    /// scaling, so every switch of these screens is `segal_cpui::scaled_switch`, whose target
    /// grows with the scaling.
    #[test]
    fn every_switch_takes_a_target_that_grows_with_the_ui_scaling() {
        // Put together here, so that this test does not find itself.
        let bare = ["ui", ".switch("].concat();
        let mut folders = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut checked = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("the sources") {
                let path = entry.expect("a source").path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.extension().is_none_or(|extension| extension != "rs") {
                    continue;
                }
                let source = std::fs::read_to_string(&path).expect("a source");
                // Read without spaces, so a call split over lines is found too.
                let code: String = source.chars().filter(|c| !c.is_whitespace()).collect();
                assert!(!code.contains(&bare), "{} places CPUI's switch on its own target", path.display());
                checked += 1;
            }
        }
        assert!(checked > 40, "the sources were read ({checked})");
    }

    #[test]
    fn plaintext_lan_and_local_url_helpers_distinguish_loopback_lan_and_https() {
        assert!(!is_plaintext_lan_url(""));
        assert!(!is_plaintext_lan_url("http://"));
        assert!(!is_plaintext_lan_url("http://127.0.0.1:8080"));
        assert!(!is_plaintext_lan_url("http://localhost:11434"));
        assert!(!is_plaintext_lan_url("http://[::1]:8080"));
        assert!(!is_plaintext_lan_url("https://192.168.1.10:8443/v1"));
        assert!(!is_plaintext_lan_url("https://api.openai.com/v1"));
        assert!(is_plaintext_lan_url("http://192.168.1.10:8080"));
        assert!(is_plaintext_lan_url("HTTP://10.0.0.5:50021"));
        assert!(is_plaintext_lan_url("http://studio.local:8080/asr"));
        assert!(is_plaintext_lan_url("ws://192.168.1.10:8080/v1/realtime"));

        assert!(is_local_or_lan_url("http://127.0.0.1:8000/v1"));
        assert!(is_local_or_lan_url("http://192.168.1.10:8000/v1"));
        assert!(is_local_or_lan_url("https://192.168.1.10:8443/v1"));
        assert!(is_local_or_lan_url("http://studio.local:8000/v1"));
        assert!(!is_local_or_lan_url("https://api.openai.com/v1"));
        assert!(!is_local_or_lan_url("http://100.64.0.1:8000/v1"));
    }
}
