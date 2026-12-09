//! Rows of the settings that show a value the core keeps and ask the core to change it.
//!
//! The rules are the ones the shipping app's settings follow (`useSettingsLogics.ts`):
//!
//! - A row shows the saved value as it is now. It is read from the settings each frame, so a
//!   change another screen made shows without a request.
//! - A press asks the core for the change by the setting's endpoint, and the row takes no other
//!   press until the core has answered. Drawing a row sends nothing.
//! - A refusal is said under the row, in the words of its code, until the row is changed again.
//!   The row then shows the saved value again, which is what the core kept.
//!
//! [`Writes`] keeps the changes on their way and what was refused; the row functions draw one
//! row each with it.

use std::collections::HashMap;

use astarot_i18n::{Key, errors};
use cpui::{Response, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, setting_row_with_focus, status_readout};
use serde_json::Value;

use crate::core_link::{CoreError, CoreLink, RequestSlot, endpoint};
use crate::settings_frame::PageUi;

/// Why the core refused a change, in words: the notice of its code where it has one that needs
/// no value, else the general words with the code to report.
pub fn refusal_words(error: &CoreError, endpoint: &str) -> String {
    let code = error.error_code().unwrap_or_default();
    match errors::notice_key(code).filter(|key| key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => errors::unexpected_error_key().message().arg("code", if code.is_empty() { endpoint } else { code }).to_string(),
    }
}

/// The changes of a page's rows on their way to the core, and what the core refused.
#[derive(Default)]
pub struct Writes {
    /// One request for each row that waits for its answer, by the row's id.
    pending: Vec<(&'static str, RequestSlot)>,
    /// What the core refused of a row's last change, in words.
    refusals: HashMap<&'static str, String>,
    /// The rows whose change was answered and whose page has not looked yet
    /// ([`Self::take_ended`]).
    ended: Vec<&'static str>,
}

impl Writes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Once a frame: takes the answers that came. A row whose request is gone without an answer
    /// (the link was replaced under it) is free again. Answers whether a row's wait ended.
    pub fn poll(&mut self, link: &CoreLink) -> bool {
        let before = self.pending.len();
        let (refusals, ended) = (&mut self.refusals, &mut self.ended);
        self.pending.retain_mut(|(id, slot)| match slot.poll(link) {
            Some(reply) => {
                if let Err(error) = &reply.outcome {
                    refusals.insert(*id, refusal_words(error, &reply.endpoint));
                }
                if !ended.contains(id) {
                    ended.push(*id);
                }
                false
            }
            None => slot.is_pending(),
        });
        self.pending.len() != before
    }

    /// Asks the core for a change of the row `id`. Not sent while the core is not ready or the
    /// row's last change still waits. True when it was sent.
    pub fn send(&mut self, link: &CoreLink, id: &'static str, endpoint: &str, data: Option<&Value>) -> bool {
        if !link.is_ready() || self.is_pending(id) {
            return false;
        }
        self.refusals.remove(id);
        let mut slot = RequestSlot::new();
        slot.send(link, endpoint, data);
        self.pending.push((id, slot));
        true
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

    /// Whether the row's change still waits for the core's answer.
    pub fn is_pending(&self, id: &str) -> bool {
        self.pending.iter().any(|(row, _)| *row == id)
    }

    /// Why the row's last change was refused, until its next change.
    pub fn refusal(&self, id: &str) -> Option<&str> {
        self.refusals.get(id).map(String::as_str)
    }

    /// Takes a refusal as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn refuse_for_test(&mut self, id: &'static str, words: &str) {
        self.refusals.insert(id, words.to_owned());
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

/// Draws a row with a switch. A press asks the core for the other value.
pub fn switch_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &mut Writes, link: Option<&CoreLink>, row: SwitchRow<'_>) {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let ready = link.is_some_and(CoreLink::is_ready);
    let disabled = !ready || writes.is_pending(row.id) || row.blocked.is_some();
    let mut pressed = false;
    setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
        let mut focused = false;
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            let mut shown = row.on;
            let response = ui.switch(&mut shown, "").disabled(disabled).aria_label(&label).response();
            land(ui, page, row.id, &response, disabled);
            pressed = response.changed();
            focused = response.focused();
            said_under(ui, theme, row.blocked, writes.refusal(row.id));
        });
        focused
    });
    if pressed
        && !disabled
        && let Some(link) = link
    {
        writes.send(link, row.id, &endpoint::set_enabled(row.name, !row.on), None);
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

/// Under a row's control: why it cannot be changed now, and what the core refused of its last
/// change.
pub fn said_under(ui: &mut Ui<'_>, theme: &SegalTheme, blocked: Option<&str>, refusal: Option<&str>) {
    // A reason without words still blocks the row; nothing is said for it.
    if let Some(why) = blocked.filter(|why| !why.is_empty()) {
        status_readout(ui, theme, ReadoutTone::Warning, why);
    }
    if let Some(refusal) = refusal {
        status_readout(ui, theme, ReadoutTone::Failed, refusal);
    }
}

/// A row with one button that asks the core to do something once, such as putting a thing back
/// where it was.
pub struct ButtonRow<'a> {
    /// The row's id among the settings the search finds.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// What the button says.
    pub button: Key,
    /// Why it cannot be pressed now, in words.
    pub blocked: Option<&'a str>,
}

/// Draws a row with a button. Answers whether it was pressed: its host sends what it does, with
/// [`Writes::send`] under the row's id, so that the row waits for the answer and says a refusal.
pub fn button_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &Writes, ready: bool, row: ButtonRow<'_>) -> bool {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let disabled = !ready || writes.is_pending(row.id) || row.blocked.is_some();
    let mut pressed = false;
    setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
        let mut focused = false;
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            // The button's own words say what it does; its name adds what it does it to.
            let words = row.button.to_string();
            let said = [label.as_str(), words.as_str()].join(": ");
            let response = ui.button(&words).small().outline().disabled(disabled).aria_label(&said).response();
            land(ui, page, row.id, &response, disabled);
            pressed = response.clicked() && !disabled;
            focused = response.focused();
            said_under(ui, theme, row.blocked, writes.refusal(row.id));
        });
        focused
    });
    pressed
}

/// A row that leads to another page of the settings: what is set there, and the button that
/// opens it. Answers whether the button was pressed.
pub fn page_pointer(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, label: &str, description: Option<&str>, action: &str) -> bool {
    let mut pressed = false;
    setting_row_with_focus(ui, theme, label, description, |ui| {
        // The button says where it leads; its row says what is set there.
        let said = [label, action].join(": ");
        let response = ui.button(action).small().outline().aria_label(&said).response();
        page.tab_stop(&response);
        pressed = response.clicked();
        response.focused()
    });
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

    /// Whether the slider is held now, or was in the last frame.
    pub fn is_held(&self, id: &str) -> bool {
        self.held.contains_key(id)
    }

    /// Forgets what was held: the page is no longer shown.
    pub fn clear(&mut self) {
        self.held.clear();
    }
}

/// A row with one slider: a setting that is a number in a range.
pub struct SliderRow<'a> {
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
    let saved = row.value.clamp(row.min, row.max);
    let mut shown = sliders.held.get(row.id).copied().unwrap_or(saved);
    let mut pressed = false;
    setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
        let mut focused = false;
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                let said = (row.said)(shown);
                let response =
                    ui.slider(&mut shown, row.min..=row.max).step(row.step).disabled(row.disabled).aria_label(&label).aria_value(&said).response();
                land(ui, page, row.id, &response, row.disabled);
                if response.changed() {
                    sliders.held.insert(row.id, shown);
                    // The words for the value were made before the slider took the change.
                    ui.request_repaint();
                }
                pressed = response.pressed();
                focused = response.focused();
                ui.text((row.said)(shown)).text_color(theme.palette.secondary_text);
            });
            said_under(ui, theme, None, row.refusal);
        });
        focused
    });
    if pressed {
        return None;
    }
    // Let go, or stepped without being held: saved when it is another value.
    let value = sliders.held.remove(row.id)?;
    (value != saved && !row.disabled).then_some(value)
}

/// A row with one choice among a few.
pub struct ChoiceRow<'a> {
    /// The row's id among the settings the search finds.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The choice to show: the saved one.
    pub value: &'a str,
    /// The choices: what is saved, and what is shown.
    pub options: &'a [(String, String)],
    /// Whether the row takes no change now.
    pub disabled: bool,
    /// What the core refused of the last change, in words.
    pub refusal: Option<&'a str>,
}

/// Draws a row with a select. Answers the choice to save when another one was chosen. Its host
/// sends the change.
pub fn choice_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, row: ChoiceRow<'_>) -> Option<String> {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let mut chosen = row.value.to_owned();
    setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
        let mut focused = false;
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            let response = ui.select(&mut chosen, row.options).w_fill().disabled(row.disabled).aria_label(&label).response();
            land(ui, page, row.id, &response, row.disabled);
            focused = response.focused();
            said_under(ui, theme, None, row.refusal);
        });
        focused
    });
    (chosen != row.value && !row.disabled).then_some(chosen)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_that_was_refused_says_so_until_it_is_changed_again() {
        let mut writes = Writes::new();
        assert_eq!(writes.refusal("a"), None);
        assert!(!writes.is_pending("a"));
        writes.refuse_for_test("a", "No.");
        assert_eq!(writes.refusal("a"), Some("No."));
        assert_eq!(writes.refusal("b"), None, "a refusal is its row's alone");
    }
}
