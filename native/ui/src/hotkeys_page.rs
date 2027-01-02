//! The Hotkeys page of the settings: the keys that work while another program, such as VRChat,
//! has the keyboard.
//!
//! The actions this app carries out ([`SERVED`]) follow these rules:
//!
//! - Every action has one row: the keys it has, a button that waits for new keys, and a button
//!   that clears them. The keys are saved in `HOTKEYS` through the core, one action at a time.
//! - The keys are taken as a chord: the modifiers held (Ctrl, Shift, Alt) and one other key. A
//!   single key is taken too. Esc and Tab are never taken: Esc stops waiting, and Tab moves on.
//! - Keys another action has already are refused. Windows and X11 also try the key before
//!   saving it. Wayland submits one batch and shows what the desktop actually assigned.
//! - The hotkeys are paused while the page is focused, so that a key pressed here only sets a key.
//!   They are bound again, as saved, when the window loses focus, another page is shown or the
//!   window closes.
//!
//! The page changes no key by being shown.

use std::cell::Cell;

use astarot_core::config::{Config, keys, schema::{EXTRA_HOTKEYS, TALK_AI_HOTKEYS}};
use astarot_i18n::keys::config_page::hotkeys as text;
use astarot_i18n::keys::cpui::settings::hotkeys as own_text;
use astarot_i18n::keys::config_page::saved_phrases as phrase_text;
use astarot_i18n::keys::config_page::experimental_features::items as feature_text;
use astarot_i18n::keys::{main_page, quick_chat};
use astarot_i18n::tr;
use astarot_platform::hotkey::ShortcutStatus;
use astarot_platform::{Chord, HotkeyBinding, HotkeyError, HotkeyId, HotkeyService};
use cpui::{IconName, Key, KeyCode, Shortcut, Sizing, Ui};
use segal_cpui::{ReadoutTone, RowDescription, SegalTheme, TrailingControl, setting_row_trailing, status_readout};
use serde_json::{Value, json};

use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{FromRequest, HotkeysChange, HotkeysExtraChange};
use crate::core_link::CoreLink;
use crate::drawn_button::{HotkeyFace, drawn_button};
use crate::setting_rows::{Writes, land, said_under};
use crate::settings_frame::{PageUi, REPEAT_GAP, sections};

/// The hotkey actions (the names in both hotkey tables) this app carries out. Only these are bound and
/// shown: a key bound for nothing would be taken from every other program for no effect.
pub const SERVED: [&str; 17] = [
    "swap_translation_languages",
    "next_language_preset",
    "stop_recognition_translation_tts",
    "stop_all",
    "stop_voice",
    "toggle_voice_mute",
    "open_quick_chat",
    "toggle_vrct_visibility",
    "toggle_translation",
    "toggle_transcription_send",
    "toggle_transcription_receive",
    "toggle_tts",
    "toggle_rvc",
    "talk_ai_stop",
    "talk_ai_interrupt",
    "talk_ai_end_turn",
    "talk_ai_resume",
];

/// Bind Talk AI and saved phrases only while their features are on.
pub fn served_actions(config: &Config) -> Vec<&'static str> {
    let mut served = SERVED.to_vec();
    let features = config.read(keys::EXPERIMENTAL_FEATURES);
    if !features.talk_ai_enabled() {
        served.retain(|action| !TALK_AI_HOTKEYS.contains(action));
    } else if !features.talk_ai_proxy_enabled() {
        served.retain(|&action| action != "talk_ai_resume");
    }
    if crate::saved_phrases_page::is_on(config) {
        served.extend(crate::saved_phrases_page::SLOTS);
    }
    served.sort_by_key(|id| EXTRA_HOTKEYS.contains(id));
    served
}

/// Reuse the editor's categories. Registration order gives precedence to shortcuts
/// in conflict and need not be the order in which people look for them.
fn list_groups() -> [(astarot_i18n::Key, &'static [&'static str]); 5] {
    use astarot_i18n::keys::config_page::side_menu_labels;
    [
        (text::SECTION_LABEL_STOP, &STOP),
        (text::SECTION_LABEL_QUICK_CHAT, &[QUICK_CHAT]),
        (side_menu_labels::TALK_AI, &TALK_AI_HOTKEYS),
        (text::SECTION_LABEL_TOGGLES, &TOGGLES),
        (crate::settings_frame::PageId::SavedPhrases.label(), &crate::saved_phrases_page::SLOTS),
    ]
}

/// A portal can assign a different chord, or leave a requested shortcut unassigned.
/// Keep the desktop's localized description intact.
fn displayed_keys<'a>(status: &'a ShortcutStatus, action: &str, requested: Vec<&'a str>) -> Vec<&'a str> {
    match status {
        ShortcutStatus::Active { assigned, .. } => assigned.get(action).map(String::as_str).into_iter().collect(),
        _ => requested,
    }
}

fn shortcut_row(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, keys: &[&str]) {
    let assigned = !keys.is_empty();
    let p = theme.palette;
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    ui.row()
        .w_fill()
        .min_h((40.0 * scale).round())
        .items_center()
        .gap(theme.spacing.large)
        .py(theme.spacing.small)
        .children(|ui| {
            let name = ui.text(label).w_fill().text_size(theme.typography.body);
            if assigned {
                name.font_weight(cpui::FontWeight::SEMIBOLD).text_color(p.text);
                segal_cpui::kbd(ui, theme, keys);
            } else {
                // Keep unassigned rows clearly legible while quieter than assigned shortcuts.
                name.text_color(p.secondary_text);
                ui.text(text::UNASSIGNED_PLACEHOLDER.to_string())
                    .text_size(theme.typography.description)
                    .text_color(p.description_text);
            }
        });
}

impl HotkeysPage {
    fn collect_list_sections(&self, config: &Config, hotkeys: &dyn HotkeyService) -> Vec<(String, Vec<(String, Vec<String>)>)> {
        use astarot_i18n::keys::node_graph::sidebar;
        let status = hotkeys.desktop().map(|desktop| desktop.status()).unwrap_or_default();
        let bindings = config.hotkey_bindings();
        let served = served_actions(config);

        let mut sections: Vec<(String, Vec<(String, Vec<String>)>)> = Vec::new();
        for (title, actions) in list_groups() {
            let rows: Vec<(String, Vec<String>)> = actions
                .iter()
                .filter(|action| served.contains(action))
                .map(|action| {
                    let saved = saved_keys(&bindings, action).unwrap_or_default();
                    let shown: Vec<String> = displayed_keys(&status, action, saved.iter().map(String::as_str).collect())
                        .into_iter()
                        .map(str::to_owned)
                        .collect();
                    (action_label(action), shown)
                })
                .collect();
            if !rows.is_empty() {
                sections.push((title.to_string(), rows));
            }
        }
        if !self.workflow.is_empty() {
            let rows: Vec<(String, Vec<String>)> = self
                .workflow
                .iter()
                .map(|binding| {
                    let label = self.workflow_labels.get(&binding.id.0).map_or_else(
                        || action_label(&binding.id.0),
                        |name| format!("{} · {name}", action_label(&binding.id.0)),
                    );
                    let shown: Vec<String> = displayed_keys(&status, &binding.id.0, binding.accelerator.split('+').collect())
                        .into_iter()
                        .map(str::to_owned)
                        .collect();
                    (label, shown)
                })
                .collect();
            sections.push((sidebar::WORKFLOWS.to_string(), rows));
        }
        sections
    }

    /// Pinned header toolbar for the read-only Hotkeys modal: assigned count pill, assigned-only
    /// filter switch, and Edit hotkeys button. Returns `true` when Edit hotkeys is clicked.
    pub(crate) fn show_list_toolbar(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, hotkeys: &dyn HotkeyService) -> bool {
        use astarot_i18n::keys::node_graph::sidebar;
        let sections = self.collect_list_sections(config, hotkeys);
        let total: usize = sections.iter().map(|(_, rows)| rows.len()).sum();
        let assigned: usize = sections.iter().flat_map(|(_, rows)| rows.iter()).filter(|(_, keys)| !keys.is_empty()).count();

        let mut edit_clicked = false;
        let toggle_label = sidebar::HOTKEYS_ASSIGNED_ONLY.to_string();
        ui.row().w_fill().items_center().flex_wrap().gap(theme.spacing.small).children(|ui| {
            let count_text = tr!(sidebar::HOTKEYS_ASSIGNED_COUNT, assigned = assigned, total = total).to_string();
            ui.row()
                .px(theme.spacing.small)
                .py(3.0)
                .rounded(theme.radii.control)
                .bg(theme.palette.surface)
                .border(1.0, theme.palette.border.alpha(0.6))
                .children(|ui| {
                    ui.text(&count_text)
                        .tabular_nums(true)
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.text)
                        .aria_role(cpui::accesskit::Role::Status)
                        .aria_label(&count_text);
                });
            ui.column().w_fill().children(|_| {});
            let (mut sw_resp, row_resp) = ui.row().items_center().gap(theme.spacing.small).children_with_response(|ui| {
                ui.text(&toggle_label).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                segal_cpui::scaled_switch(
                    ui,
                    theme,
                    &mut self.list_assigned_only,
                    "",
                    segal_cpui::SwitchOptions { name: Some(&toggle_label), ..segal_cpui::SwitchOptions::default() },
                )
            });
            if !sw_resp.changed() && row_resp.clicked() {
                self.list_assigned_only = !self.list_assigned_only;
                sw_resp.mark_changed();
                ui.focus(&sw_resp);
                ui.request_repaint();
            }
            if ui.button(sidebar::EDIT_HOTKEYS.to_string()).icon(IconName::Settings).outline().small().clicked() {
                edit_clicked = true;
            }
        });
        edit_clicked
    }

    /// Scrollable category cards for the read-only Hotkeys modal. Category headings sit outside
    /// their bordered surface cards (matching Settings groups) with row dividers and generous
    /// row height for fast scanning.
    pub(crate) fn show_list_body(&self, ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, hotkeys: &dyn HotkeyService) {
        use astarot_i18n::keys::node_graph::sidebar;
        let sections = self.collect_list_sections(config, hotkeys);
        let p = theme.palette;

        let mut shown_any = false;
        ui.column().w_fill().gap(theme.spacing.large).children(|ui| {
            for (title, rows) in &sections {
                let visible: Vec<&(String, Vec<String>)> = rows
                    .iter()
                    .filter(|(_, keys)| !self.list_assigned_only || !keys.is_empty())
                    .collect();
                if visible.is_empty() {
                    continue;
                }
                shown_any = true;
                let section_assigned = rows.iter().filter(|(_, keys)| !keys.is_empty()).count();
                ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                    ui.row().w_fill().items_center().px(theme.spacing.xsmall).gap(theme.spacing.small).children(|ui| {
                        ui.text(title)
                            .w_fill()
                            .font_semibold()
                            .text_size(theme.typography.subheading)
                            .text_color(p.secondary_text)
                            .aria_role(cpui::accesskit::Role::Heading)
                            .aria_label(title);
                        let badge = format!("{section_assigned} / {}", rows.len());
                        ui.text(&badge)
                            .tabular_nums(true)
                            .text_size(theme.typography.description)
                            .text_color(if section_assigned > 0 { p.primary } else { p.description_text });
                    });
                    ui.column()
                        .w_fill()
                        .px(theme.spacing.medium)
                        .py(theme.spacing.xsmall)
                        .bg(p.surface)
                        .border(1.0, p.border.alpha(0.6))
                        .rounded(theme.radii.group)
                        .children(|ui| {
                            for (idx, (label, keys)) in visible.iter().enumerate() {
                                if idx > 0 {
                                    ui.canvas(cpui::Sizing::FILL, 1.0).paint(|painter| {
                                        let (w, h) = painter.size();
                                        painter.rect(cpui::Rect::new(0.0, 0.0, w, h), p.border.alpha(0.35));
                                    });
                                }
                                let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
                                shortcut_row(ui, theme, label, &key_refs);
                            }
                        });
                });
            }
        });
        if !shown_any {
            ui.column().w_fill().py(theme.spacing.large).items_center().children(|ui| {
                ui.text(sidebar::HOTKEYS_NONE_ASSIGNED.to_string())
                    .text_size(theme.typography.body)
                    .text_color(p.secondary_text);
            });
        }
    }

    /// Reading the list neither enters recording mode nor pauses global shortcuts.
    /// Returns `true` when the user clicks the Edit hotkeys button in the modal header.
    #[cfg(test)]
    pub(crate) fn show_list(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, hotkeys: &dyn HotkeyService) -> bool {
        let edit_clicked = self.show_list_toolbar(ui, theme, config, hotkeys);
        self.show_list_body(ui, theme, config, hotkeys);
        edit_clicked
    }
}

/// The actions of the "Stop and mute" part, first on the page.
const STOP: [&str; 4] = ["stop_voice", "stop_recognition_translation_tts", "toggle_voice_mute", "stop_all"];
/// The action of the "Quick Chat" part, shown on the Hotkeys page alongside "Stop and mute"
/// because Quick Chat carries the default shortcut.
const QUICK_CHAT: &str = "open_quick_chat";
const QUICK_CHAT_KEYS: [&str; 3] = ["Ctrl", "Shift", "Q"];

fn quick_chat_conflict(saved: &Value) -> Option<String> {
    let chord = Chord::from_keys(&QUICK_CHAT_KEYS).expect("valid Quick Chat default");
    taken_by(saved, QUICK_CHAT, &chord)
}

pub(crate) fn quick_chat_default(saved: &Value) -> Option<Value> {
    quick_chat_conflict(saved).is_none().then(|| json!(QUICK_CHAT_KEYS))
}
/// The actions of the "Window and feature toggles" part, in the page's "More settings" fold.
const TOGGLES: [&str; 9] = ["toggle_vrct_visibility", "toggle_translation", "swap_translation_languages", "next_language_preset", "toggle_transcription_send", "hold_mic_input", "toggle_transcription_receive", "toggle_tts", "toggle_rvc"];

/// Whether `key` presses a button: the key that may have started a wait for keys.
fn is_starter_key(key: KeyCode) -> bool {
    matches!(key, KeyCode::Named(Key::Enter | Key::Space) | KeyCode::Char(' '))
}

/// The id the keys are tried under before they are saved: none of the actions'.
const TRIAL: &str = "hotkeys_page.trial";

/// The row of an action, by its id among the settings the search finds.
pub fn row_id(action: &str) -> &'static str {
    match action {
        "swap_translation_languages" => "hotkeys.swap_translation_languages",
        "next_language_preset" => "hotkeys.next_language_preset",
        "stop_recognition_translation_tts" => "hotkeys.stop_recognition_translation_tts",
        "hold_mic_input" => "hotkeys.hold_mic_input",
        "stop_all" => "hotkeys.stop_all",
        "stop_voice" => "hotkeys.stop_voice",
        "toggle_voice_mute" => "hotkeys.toggle_voice_mute",
        "open_quick_chat" => "hotkeys.open_quick_chat",
        "toggle_vrct_visibility" => "hotkeys.toggle_vrct_visibility",
        "toggle_translation" => "hotkeys.toggle_translation",
        "toggle_transcription_send" => "hotkeys.toggle_transcription_send",
        "toggle_transcription_receive" => "hotkeys.toggle_transcription_receive",
        "toggle_tts" => "hotkeys.toggle_tts",
        "toggle_rvc" => "hotkeys.toggle_rvc",
        "saved_phrase_1" => "hotkeys.saved_phrase_1",
        "saved_phrase_2" => "hotkeys.saved_phrase_2",
        "saved_phrase_3" => "hotkeys.saved_phrase_3",
        "saved_phrase_4" => "hotkeys.saved_phrase_4",
        "saved_phrase_5" => "hotkeys.saved_phrase_5",
        "saved_phrase_6" => "hotkeys.saved_phrase_6",
        "saved_phrase_7" => "hotkeys.saved_phrase_7",
        "saved_phrase_8" => "hotkeys.saved_phrase_8",
        "talk_ai_stop" => "hotkeys.talk_ai_stop",
        "talk_ai_interrupt" => "hotkeys.talk_ai_interrupt",
        "talk_ai_end_turn" => "hotkeys.talk_ai_end_turn",
        "talk_ai_resume" => "hotkeys.talk_ai_resume",
        _ => "hotkeys.other",
    }
}

/// The name of an action, as its row says it.
pub fn action_label(action: &str) -> String {
    match action {
        value if value.starts_with("workflow:") => astarot_i18n::keys::node_graph::settings::TRIGGER_HOTKEY.to_string(),
        "stop_all" => astarot_i18n::keys::io_flow::STOP_ALL.to_string(),
        "swap_translation_languages" => text::swap_translation_languages::LABEL.to_string(),
        "next_language_preset" => text::next_language_preset::LABEL.to_string(),
        "stop_recognition_translation_tts" => text::stop_recognition_translation_tts::LABEL.to_string(),
        "hold_mic_input" => text::hold_mic_input::LABEL.to_string(),
        "stop_voice" => text::stop_voice::LABEL.to_string(),
        "toggle_voice_mute" => text::toggle_voice_mute::LABEL.to_string(),
        "open_quick_chat" => quick_chat::LABEL.to_string(),
        "talk_ai_stop" => text::talk_ai_stop::LABEL.to_string(),
        "talk_ai_interrupt" => text::talk_ai_interrupt::LABEL.to_string(),
        "talk_ai_end_turn" => text::talk_ai_end_turn::LABEL.to_string(),
        "talk_ai_resume" => text::talk_ai_resume::LABEL.to_string(),
        "toggle_vrct_visibility" => text::toggle_vrct_visibility::LABEL.to_string(),
        "toggle_translation" => tr!(text::toggle_translation::LABEL, translation = main_page::TRANSLATION.to_string()).to_string(),
        "toggle_transcription_send" => {
            tr!(text::toggle_transcription_send::LABEL, transcription_send = main_page::TRANSCRIPTION_SEND.to_string()).to_string()
        }
        "toggle_transcription_receive" => {
            tr!(text::toggle_transcription_receive::LABEL, transcription_receive = main_page::TRANSCRIPTION_RECEIVE.to_string()).to_string()
        }
        "toggle_tts" => tr!(text::toggle_voice_switch::LABEL, name = main_page::TTS.to_string()).to_string(),
        "toggle_rvc" => tr!(text::toggle_voice_switch::LABEL, name = main_page::RVC.to_string()).to_string(),
        other => match crate::saved_phrases_page::slot_number(other) {
            Some(number) => tr!(phrase_text::hotkey::LABEL, number = number).to_string(),
            None => other.to_owned(),
        },
    }
}

/// The key names saved for `action`, when every part is a name.
pub fn saved_keys(saved: &Value, action: &str) -> Option<Vec<String>> {
    saved.get(action)?.as_array()?.iter().map(|name| name.as_str().map(str::to_owned)).collect()
}

/// Key names as the page shows them: joined with " + ".
pub fn shown_keys(names: &[String]) -> String {
    names.join(" + ")
}

/// The key names a key press gives, as the shipping screen records them: the modifiers in the
/// order Ctrl, Shift, Alt, then the key. None for Esc and Tab, which are never taken, and for a
/// key no hotkey can use.
pub fn names_of(shortcut: &Shortcut) -> Option<Vec<String>> {
    let key = match shortcut.key {
        KeyCode::Char(' ') => "Space".to_owned(),
        KeyCode::Char(character) if character.is_ascii_alphabetic() => character.to_ascii_uppercase().to_string(),
        KeyCode::Char(character) if character.is_ascii_graphic() => character.to_string(),
        KeyCode::Char(_) => return None,
        KeyCode::Named(named) => match named {
            Key::Space => "Space",
            Key::Enter => "Enter",
            Key::Backspace => "Backspace",
            Key::Delete => "Delete",
            Key::Insert => "Insert",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::Up => "ArrowUp",
            Key::Down => "ArrowDown",
            Key::Left => "ArrowLeft",
            Key::Right => "ArrowRight",
            Key::F1 => "F1",
            Key::F2 => "F2",
            Key::F3 => "F3",
            Key::F4 => "F4",
            Key::F5 => "F5",
            Key::F6 => "F6",
            Key::F7 => "F7",
            Key::F8 => "F8",
            Key::F9 => "F9",
            Key::F10 => "F10",
            Key::F11 => "F11",
            Key::F12 => "F12",
            _ => return None,
        }
        .to_owned(),
    };
    let mut names = Vec::new();
    for (held, name) in [(shortcut.mods.ctrl, "Ctrl"), (shortcut.mods.shift, "Shift"), (shortcut.mods.alt, "Alt")] {
        if held {
            names.push(name.to_owned());
        }
    }
    names.push(key);
    Some(names)
}

/// Why keys that `owner` has cannot be given to another action. An action whose experimental feature is
/// off has no row to clear its keys in, so the words name the feature to turn on first.
fn taken_words(owner: &str, keys: &str, config: &Config) -> String {
    let action = action_label(owner);
    if served_actions(config).contains(&owner) {
        return tr!(own_text::TAKEN, keys = keys, action = action).to_string();
    }
    let feature = if !TALK_AI_HOTKEYS.contains(&owner) {
        feature_text::saved_phrases::LABEL
    } else if !config.read(keys::EXPERIMENTAL_FEATURES).talk_ai_enabled() {
        feature_text::talk_ai_conversation::LABEL
    } else {
        feature_text::talk_ai_proxy::LABEL
    };
    tr!(own_text::TAKEN_WHILE_OFF, keys = keys, action = action, feature = feature.to_string()).to_string()
}

/// The action other than `action` whose saved keys are the same chord as `chord`.
pub fn taken_by(saved: &Value, action: &str, chord: &Chord) -> Option<String> {
    let actions = saved.as_object()?;
    actions.iter().filter(|(name, _)| name.as_str() != action).find_map(|(name, _)| {
        let names = saved_keys(saved, name)?;
        (Chord::from_keys(&names).ok()? == *chord).then(|| name.clone())
    })
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct UnboundHotkey {
    pub action: String,
    keys: String,
    keymap_conflict: bool,
    other_app: bool,
}

impl UnboundHotkey {
    pub fn words(&self) -> String {
        let action = action_label(&self.action);
        if self.keymap_conflict {
            tr!(own_text::KEYMAP_CONFLICT, action_name = action, hotkey = &self.keys).to_string()
        } else {
            tr!(text::ERROR_FAILED_TO_REGISTER_AT_LAUNCH, action_name = action, hotkey = &self.keys).to_string()
        }
    }
}

/// Replace the saved keys of the actions in `served`. A desktop portal reports
/// its grants asynchronously through `DesktopShortcuts::status`.
/// `saved` is the `HOTKEYS` setting. Answers the actions whose key could not be bound, with why:
/// the caller tells the user or the log, and the other keys stay bound.
pub fn bind_saved_hotkeys(service: &dyn HotkeyService, saved: &Value, served: &[&str]) -> Vec<(String, HotkeyError)> {
    bind_with_workflow(service, saved, served, &[])
}

fn bind_with_workflow(
    service: &dyn HotkeyService,
    saved: &Value,
    served: &[&str],
    workflow: &[HotkeyBinding],
) -> Vec<(String, HotkeyError)> {
    let desktop = service.desktop();
    let mut batch: Vec<(HotkeyBinding, String)> = Vec::new();
    if desktop.is_none() {
        service.unregister_all();
    }
    let mut failed = Vec::new();
    for action in served {
        // No desktop backend proves uninterrupted key-down through capture yet.
        if *action == "hold_mic_input" { continue }
        // `null`, or an action this version of the settings does not have: no key.
        let Some(names) = saved.get(action).and_then(Value::as_array) else { continue };
        // Every part has to be a key name. Leaving out one that is not would bind what is left
        // (`["Ctrl", "T", 7]` as Ctrl+T): a key taken from other programs that nobody chose.
        let Some(names) = names.iter().map(Value::as_str).collect::<Option<Vec<&str>>>() else {
            failed.push(((*action).to_owned(), HotkeyError::InvalidAccelerator("not key names".to_owned())));
            continue;
        };
        // Read as key names first, so that the forms older settings stored (a space for Space,
        // what Shift typed for a symbol) become the chord they meant; joining them with `+`
        // would not read back.
        let bound = Chord::from_keys(&names).and_then(|chord| {
            if EXTRA_HOTKEYS.contains(action) && taken_by(saved, action, &chord).is_some_and(|id| !EXTRA_HOTKEYS.contains(&id.as_str())) {
                return Err(HotkeyError::AlreadyRegistered(chord.accelerator()));
            }
            let binding = HotkeyBinding { id: HotkeyId((*action).to_owned()), accelerator: chord.accelerator() };
            if desktop.is_none() {
                return service.register(binding);
            }
            if batch.iter().any(|(other, _)| other.accelerator == binding.accelerator) {
                return Err(HotkeyError::AlreadyRegistered(binding.accelerator));
            }
            let label = match crate::saved_phrases_page::slot_number(action) {
                Some(number) => tr!(phrase_text::HOTKEY_ACTION, number = number).to_string(),
                None => action_label(action),
            };
            batch.push((binding, label));
            Ok(())
        });
        if let Err(error) = bound {
            failed.push(((*action).to_owned(), error));
        }
    }
    // Existing bindings, especially Stop all, always get the first choice.
    for binding in workflow {
        if desktop.is_some() {
            if batch.iter().any(|(other, _)| other.accelerator == binding.accelerator) {
                failed.push((binding.id.0.clone(), HotkeyError::AlreadyRegistered(binding.accelerator.clone())));
            } else {
                batch.push((binding.clone(), binding.accelerator.clone()));
            }
        } else if let Err(error) = service.register(binding.clone()) {
            failed.push((binding.id.0.clone(), error));
        }
    }
    if let Some(desktop) = desktop {
        desktop.replace(batch);
    }
    failed
}

pub(crate) fn desktop_controls(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, hotkeys: &dyn HotkeyService) {
    let Some(desktop) = hotkeys.desktop() else { return };
    segal_cpui::view!(ui, theme, {
        <status_readout tone={ReadoutTone::Info} message={&own_text::DESKTOP_HINT.to_string()} />
    });
    match desktop.status() {
        ShortcutStatus::Empty => {}
        ShortcutStatus::Pending => status_readout(ui, theme, ReadoutTone::Info, &own_text::DESKTOP_PENDING.to_string()),
        ShortcutStatus::Active { configurable: true, .. } => {
            let configure = ui.button(own_text::DESKTOP_CONFIGURE.to_string()).small().outline().response();
            page.tab_stop(&configure);
            if configure.clicked() { desktop.configure(); }
        }
        ShortcutStatus::Active { .. } => status_readout(ui, theme, ReadoutTone::Info, &own_text::DESKTOP_SETTINGS.to_string()),
        status => {
            let words = match status {
                ShortcutStatus::Cancelled => own_text::DESKTOP_CANCELLED.to_string(),
                ShortcutStatus::RegistrationFailed => own_text::DESKTOP_ID_FAILED.to_string(),
                _ => own_text::DESKTOP_FAILED.to_string(),
            };
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&words} />
            });
            let retry = ui.button(own_text::DESKTOP_RETRY.to_string()).small().outline().response();
            page.tab_stop(&retry);
            if retry.clicked() { desktop.retry(); }
        }
    }
}

/// What the page says under a row.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Said {
    /// The keys were refused before anything was sent.
    Refused(String),
}

/// The page over a [`CoreLink`] and the app's hotkeys.
#[derive(Default)]
pub struct HotkeysPage {
    workflow_epoch: Option<u64>,
    workflow: Vec<HotkeyBinding>,
    workflow_labels: std::collections::HashMap<String, String>,
    writes: Writes,
    /// The action whose row waits for keys.
    recording: Option<&'static str>,
    /// The key that started the wait (Enter or Space, pressed on the row's button), and when it
    /// came last: it repeats while it is held, and is not taken as the keys to use. None when
    /// the pointer started the wait.
    starter: Option<(KeyCode, std::time::Instant)>,
    /// What was said under a row, by its action.
    said: Option<(&'static str, Said)>,
    /// Whether the hotkeys were paused for the page.
    paused: bool,
    /// The actions whose saved keys could not be bound the last time, with the keys.
    unbound: Vec<UnboundHotkey>,
    /// Conflicts that have not been announced yet.
    newly_unbound: Vec<UnboundHotkey>,
    /// The button that opens Quick Chat was pressed: its host opens the window.
    open_quick_chat: bool,
    /// Filter toggle in the read-only Hotkeys modal: default false shows all with unassigned dimmed.
    list_assigned_only: bool,
}

impl HotkeysPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The action whose row waits for keys.
    pub fn recording(&self) -> Option<&'static str> {
        self.recording
    }

    /// Whether the hotkeys are paused for the page.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Whether the button that opens Quick Chat was pressed since the last call.
    pub fn take_open_quick_chat(&mut self) -> bool {
        std::mem::take(&mut self.open_quick_chat)
    }

    pub(crate) fn take_newly_unbound(&mut self) -> Vec<UnboundHotkey> {
        std::mem::take(&mut self.newly_unbound)
    }

    pub(crate) fn keymap_changed(&mut self, config: &Config, binding: HotkeyBinding, conflicted: bool) {
        let action = binding.id.0;
        let Some(names) = config.hotkeys().hotkeys.keys(&action).map(<[String]>::to_vec) else { return };
        // The user may have edited the shortcut while the event was in the inbox.
        if !Chord::from_keys(&names).is_ok_and(|chord| chord.accelerator() == binding.accelerator) {
            return;
        }
        let failed = UnboundHotkey { action, keys: shown_keys(&names), keymap_conflict: true, other_app: false };
        if conflicted {
            if !self.unbound.contains(&failed) {
                self.newly_unbound.push(failed.clone());
                self.unbound.push(failed);
            }
        } else {
            self.unbound.retain(|item| item != &failed);
            self.newly_unbound.retain(|item| item != &failed);
        }
    }

    /// Once a frame while the page is shown: takes the core's answers.
    pub fn poll(&mut self, link: &CoreLink) {
        self.writes.poll(link);
    }

    /// Whether a change of the keys still waits for the core's answer: the app waits for it
    /// before it stops the core, so that a change made just before quitting is saved.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// The page is no longer shown, or the window closes: the hotkeys are bound again as saved,
    /// and a row that waited for keys stops waiting. Its host calls this for every frame that
    /// draws another page, and while the window is hidden; it binds once after the page was
    /// shown. A change still on its way to the core is waited for: the keys are bound as the
    /// core saved them, or as they were when it refused.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        self.recording = None;
        if !self.paused {
            return;
        }
        if let Some(link) = link {
            self.writes.poll(link);
            if self.writes.has_pending() {
                return;
            }
        }
        self.paused = false;
        self.bind(config, hotkeys);
    }

    pub(crate) fn follow_workflow(&mut self, link: &CoreLink) -> bool {
        let core = link.backend().core();
        let epoch = core.delivery_epoch();
        if self.workflow_epoch == Some(epoch) {
            return false;
        }
        self.workflow_epoch = Some(epoch);
        let had_keys = !self.workflow.is_empty();
        self.workflow.clear();
        self.workflow_labels.clear();
        if let Some(project) = core.active_project() {
            for node in &project.graph.nodes {
                if node.kind != astarot_core::controller::messages::plan::free_graph::TRIGGER_HOTKEY_KIND
                    || !project.graph.node_is_enabled_in_graph(&node.id)
                {
                    continue;
                }
                let combo = node.trigger_hotkey().trim();
                let Ok(chord) = Chord::parse(combo) else { continue };
                let accelerator = chord.accelerator();
                if !self.workflow.iter().any(|other| other.accelerator == accelerator) {
                    let id = format!("workflow:{epoch}:{combo}");
                    let name = node.custom_name().map_or_else(|| node.id.clone(), |name| format!("{name} ({})", node.id));
                    self.workflow_labels.insert(id.clone(), format!("{} · {}", project.name, name));
                    self.workflow.push(HotkeyBinding {
                        id: HotkeyId(id),
                        accelerator,
                    });
                }
            }
        }
        had_keys || !self.workflow.is_empty()
    }

    pub(crate) fn fire_workflow(&self, link: &CoreLink, id: &HotkeyId) {
        let core = link.backend().core();
        if self.paused || self.workflow_epoch != Some(core.delivery_epoch()) {
            return;
        }
        if self.workflow.iter().any(|binding| binding.id == *id)
            && let Some(combo) = id.0.splitn(3, ':').nth(2)
        {
            core.fire_hotkey_trigger(combo);
        }
    }

    fn bind(&mut self, config: &Config, hotkeys: &dyn HotkeyService) {
        let failed = bind_with_workflow(hotkeys, &config.hotkey_bindings(), &served_actions(config), &self.workflow);
        self.could_not_bind(config, failed);
    }

    /// Keeps which actions [`bind_saved_hotkeys`] could not bind, to say so under their rows.
    pub fn could_not_bind(&mut self, config: &Config, failed: Vec<(String, HotkeyError)>) {
        let saved = config.hotkey_bindings();
        let mut unbound = Vec::new();
        for (action, error) in failed {
            // No key works in this session: the page says that once, over the rows.
            if error == HotkeyError::Unsupported {
                continue;
            }
            let keys = self.workflow.iter().find(|binding| binding.id.0 == action)
                .map(|binding| binding.accelerator.clone())
                .or_else(|| saved_keys(&saved, &action).map(|names| shown_keys(&names))).unwrap_or_default();
            let keymap_conflict = matches!(error, HotkeyError::KeymapConflict(_));
            let failed = UnboundHotkey { action, keys, keymap_conflict, other_app: matches!(error, HotkeyError::AlreadyRegistered(_)) };
            if (keymap_conflict || matches!(error, HotkeyError::AlreadyRegistered(_))) && !self.unbound.contains(&failed) {
                self.newly_unbound.push(failed.clone());
            }
            unbound.push(failed);
        }
        self.unbound = unbound;
    }

    /// Another page that sets keys is shown (the Saved phrases page): the hotkeys are paused
    /// while it is, as for this page, and bound again by [`Self::left`] when it goes.
    pub fn pause(&mut self, hotkeys: &dyn HotkeyService) {
        if !self.paused {
            if let Some(desktop) = hotkeys.desktop() {
                desktop.pause();
            } else {
                hotkeys.unregister_all();
            }
            self.paused = true;
        }
    }

    /// The row of `action`'s keys, drawn on another page that sets keys while the hotkeys are
    /// paused ([`Self::pause`]): the Saved phrases page draws each phrase's key with it.
    #[allow(clippy::too_many_arguments)]
    pub fn action_row(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, action: &'static str, config: &Config, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let busy = self.writes.has_pending();
        self.row(ui, theme, page, action, config, link, hotkeys, ready, busy);
    }

    /// Compact inline hotkey control for dense tables (such as Saved phrases): shows keycaps and
    /// an icon-only clear button when assigned, a compact keyboard icon button when unassigned,
    /// and a waiting frame while recording keys. Call [`Self::action_notices`] underneath the row
    /// to show recording hints, conflicts, or desktop shortcut status.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn compact_control(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        action: &'static str,
        config: &Config,
        link: Option<&CoreLink>,
        hotkeys: &dyn HotkeyService,
    ) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let busy = self.writes.has_pending();
        let saved = &config.hotkey_bindings();
        let label = action_label(action);
        let keys = saved_keys(saved, action);
        let id = row_id(action);
        let recording = self.recording == Some(action);
        let disabled = !ready || busy;
        let words = if recording {
            text::INPUT_PLACEHOLDER.to_string()
        } else {
            keys.as_deref().map(shown_keys).unwrap_or_else(|| text::UNASSIGNED_PLACEHOLDER.to_string())
        };
        let said = [label.as_str(), words.as_str()].join(": ");
        let mut pressed: Option<cpui::Response> = None;
        let mut cleared = false;

        segal_cpui::view!(ui, theme, {
            <row class="gap-[2.0] items-center">
                {
                    let field = if !recording && keys.is_none() {
                        let mut s = ui.theme();
                        let side = s.control_height_sm;
                        s.spacing = 0.0;
                        ui.with_theme(s, |ui| {
                            ui.button("")
                                .w(side)
                                .icon(IconName::Keyboard)
                                .small()
                                .ghost()
                                .disabled(disabled)
                                .aria_label(&said)
                                .tooltip(&said)
                                .response()
                        })
                    } else {
                        let face = if recording {
                            HotkeyFace::Waiting(&words)
                        } else {
                            HotkeyFace::Keys(keys.as_deref().unwrap_or(&[]))
                        };
                        let factor = theme.ui_scaling_percent as f32 / 100.0;
                        let size = (Sizing::from(face.width(ui, theme, factor)), ui.theme().control_height_sm);
                        drawn_button(ui, theme, size, |painter| face.paint(painter, theme, factor, disabled), |ui| {
                            ui.button(&words).small().ghost().w_fill().disabled(disabled).aria_label(&said).tooltip(&said).response()
                        })
                    };
                    land(ui, page, id, &field, disabled);
                    if saved.get(action).is_some_and(|keys| !keys.is_null()) {
                        let clear_words = tr!(quick_chat::CLEAR_SHORTCUT, action = &label).to_string();
                        let mut s = ui.theme();
                        let side = (s.control_height_sm - 4.0).max(20.0);
                        s.control_height_sm = side;
                        s.spacing = 0.0;
                        let clear = ui.with_theme(s, |ui| {
                            ui.button("")
                                .w(side)
                                .icon(IconName::Close)
                                .small()
                                .ghost()
                                .disabled(disabled)
                                .aria_label(&clear_words)
                                .tooltip(&clear_words)
                                .response()
                        });
                        if !disabled {
                            page.tab_stop(&clear);
                        }
                        if clear.clicked() && !disabled {
                            cleared = true;
                            page.hand_over(ui, &field);
                        }
                    }
                    pressed = Some(field);
                }
            </row>
        });

        self.finish_hotkey_press(ui, action, pressed, cleared, recording, disabled, config, link, hotkeys);
    }

    /// Handles recording start/listen and clearing after a hotkey button and optional clear
    /// button have been drawn.
    #[allow(clippy::too_many_arguments)]
    fn finish_hotkey_press(
        &mut self,
        ui: &mut Ui<'_>,
        action: &'static str,
        pressed: Option<cpui::Response>,
        cleared: bool,
        recording: bool,
        disabled: bool,
        config: &Config,
        link: Option<&CoreLink>,
        hotkeys: &dyn HotkeyService,
    ) {
        if let Some(field) = pressed {
            if recording {
                self.listen(ui, action, &field, config, link, hotkeys);
            } else if field.clicked() && !disabled {
                self.recording = Some(action);
                let started_by = ui
                    .input()
                    .shortcuts
                    .iter()
                    .find(|shortcut| shortcut.mods == cpui::Mods::default() && is_starter_key(shortcut.key))
                    .map(|shortcut| shortcut.key);
                self.starter = started_by.map(|key| (key, std::time::Instant::now()));
                self.said = None;
                ui.focus(&field);
            }
        }
        if cleared {
            self.recording = None;
            self.send(action, Value::Null, link);
        }
    }

    /// Renders recording hints, conflicts, save refusals, or Wayland desktop-shortcut status
    /// beneath a row that uses [`Self::compact_control`].
    pub(crate) fn action_notices(&self, ui: &mut Ui<'_>, theme: &SegalTheme, action: &'static str, config: &Config, hotkeys: &dyn HotkeyService) {
        let saved = &config.hotkey_bindings();
        let keys = saved_keys(saved, action);
        let id = row_id(action);
        if let Some(ShortcutStatus::Active { assigned, .. }) = hotkeys.desktop().map(|desktop| desktop.status()) {
            if let Some(actual) = assigned.get(action) {
                let words = tr!(own_text::DESKTOP_ASSIGNED, keys = actual).to_string();
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Info} message={&words} />
                });
            } else if keys.is_some() {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Warning} message={&own_text::DESKTOP_UNASSIGNED.to_string()} />
                });
            }
        }
        if self.recording == Some(action) {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&own_text::RECORDING_HINT.to_string()} />
            });
        }
        if let Some((said_for, Said::Refused(words))) = &self.said
            && *said_for == action
        {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={words} />
            });
        }
        said_under(ui, theme, None, self.writes.refusal(id));
        if let Some(item) = self.unbound.iter().find(|item| item.action == action) {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&item.words()} />
            });
        }
    }

    /// Binds the saved keys of the actions served now again, where the page is not shown and the
    /// actions served changed: the Saved phrases feature was turned on or off.
    pub fn rebind(&mut self, config: &Config, hotkeys: &dyn HotkeyService) {
        if !self.paused {
            self.bind(config, hotkeys);
        }
    }

    /// Takes the keys `names` for `action`: checks them, tries them, and sends them.
    fn take(&mut self, action: &'static str, names: Vec<String>, config: &Config, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        let keys = shown_keys(&names);
        let Ok(chord) = Chord::from_keys(&names) else {
            self.said = Some((action, Said::Refused(own_text::KEY_UNUSABLE.to_string())));
            return;
        };
        if let Some(owner) = taken_by(&config.hotkey_bindings(), action, &chord) {
            self.said = Some((action, Said::Refused(taken_words(&owner, &keys, config))));
            return;
        }
        // On Windows and X11, the keys are tried first: the system or another
        // program may hold them. The page's own keys are dropped while it is shown.
        if hotkeys.is_supported() && hotkeys.desktop().is_none() {
            let trial = HotkeyId(TRIAL.to_owned());
            match hotkeys.register(HotkeyBinding { id: trial.clone(), accelerator: chord.accelerator() }) {
                Ok(()) => {
                    let _ = hotkeys.unregister(&trial);
                }
                Err(_) => {
                    let words = tr!(text::ERROR_IN_USE, action_name = action_label(action), hotkey = keys).to_string();
                    self.said = Some((action, Said::Refused(words)));
                    return;
                }
            }
        }
        self.send(action, json!(names), link);
    }

    fn send(&mut self, action: &'static str, keys: Value, link: Option<&CoreLink>) {
        let Some(link) = link.filter(|link| link.is_ready()) else { return };
        let mut change = serde_json::Map::new();
        change.insert(action.to_owned(), keys);
        let payload = Value::Object(change);
        let command = if EXTRA_HOTKEYS.contains(&action) {
            CoreCommand::SetHotkeysExtra(Option::<HotkeysExtraChange>::from_request(&payload))
        } else {
            CoreCommand::SetHotkeys(Option::<HotkeysChange>::from_request(&payload))
        };
        if self.writes.send_command(link, row_id(action), command) {
            self.said = None;
            self.unbound.retain(|item| item.action != action);
        }
    }

    /// Draws the page. Hotkeys are paused only while the window holds focus so keys pressed
    /// outside ASTAROT (including while the desktop's shortcut settings are open or the window is
    /// minimized on Wayland) still work.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        if ui.window_focused() {
            self.pause(hotkeys);
        } else {
            self.left(config, link, hotkeys);
        }
        let ready = link.is_some_and(CoreLink::is_ready);
        // One change at a time: every row waits while one is on its way.
        let busy = SERVED.iter().any(|action| self.writes.is_pending(row_id(action)));

        page.section(ui, sections::HOTKEYS_STOP, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-md">
                    {
                        // Keep the rows under the pointer when the window regains focus.
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full justify-end">
                                <text class="text-description text-secondary">{text::FOCUS_NOTICE.to_string()}</text>
                            </row>
                        });
                        if hotkeys.desktop().is_some() || !hotkeys.is_supported() {
                            segal_cpui::components::status_banner(ui, theme, ReadoutTone::Warning, |ui| {
                                desktop_controls(ui, theme, page, hotkeys);
                                if !hotkeys.is_supported() {
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Warning} message={&own_text::UNSUPPORTED.to_string()} />
                                    });
                                }
                            });
                        }
                        segal_cpui::view!(ui, theme, {
                            <setting_group title={&text::SECTION_LABEL_STOP.to_string()}>
                                {
                                    for action in STOP {
                                        self.row(ui, theme, page, action, config, link, hotkeys, ready, busy);
                                    }
                                }
                            </setting_group>
                        });
                    }
                </col>
            });
        });
        page.section(ui, sections::HOTKEYS_QUICK_CHAT, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&text::SECTION_LABEL_QUICK_CHAT.to_string()}>
                    {
                        self.row(ui, theme, page, QUICK_CHAT, config, link, hotkeys, ready, busy);
                        // The window opens from here too, with or without a key: as its hotkey
                        // opens it, while the hotkeys are paused for this page.
                        let open_label = quick_chat::OPEN.to_string();
                        let mut open_clicked = false;
                        setting_row_trailing(ui, theme, &open_label, None, TrailingControl::Button, |ui| {
                            let mut s = ui.theme();
                            let side = s.control_height_sm;
                            s.spacing = 0.0;
                            let open = ui.with_theme(s, |ui| {
                                ui.button("")
                                    .w(side)
                                    .icon(cpui::IconName::ArrowRight)
                                    .icon_only()
                                    .small()
                                    .outline()
                                    .aria_label(&open_label)
                                    .tooltip(&open_label)
                                    .response()
                            });
                            page.tab_stop(&open);
                            open_clicked = open.clicked();
                            open.focused()
                        }, |_| {});
                        if open_clicked {
                            self.open_quick_chat = true;
                        }
                    }
                </setting_group>
            });
        });
        page.advanced(ui, |ui, page| {
            let features = config.read(keys::EXPERIMENTAL_FEATURES);
            if features.talk_ai_enabled() {
                page.section(ui, sections::HOTKEYS_TALK, |ui, page| {
                    let title = astarot_i18n::keys::config_page::side_menu_labels::TALK_AI.to_string();
                    segal_cpui::view!(ui, theme, {
                        <setting_group title={&title}>
                            {
                                for action in TALK_AI_HOTKEYS {
                                    if action == "talk_ai_resume" {
                                        if features.talk_ai_proxy_enabled() {
                                            page.section(ui, sections::HOTKEYS_PROXY, |ui, page| {
                                                self.row(ui, theme, page, action, config, link, hotkeys, ready, busy);
                                            });
                                        }
                                    } else {
                                        self.row(ui, theme, page, action, config, link, hotkeys, ready, busy);
                                    }
                                }
                            }
                        </setting_group>
                    });
                });
            }
            page.section(ui, sections::HOTKEYS_TOGGLES, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&text::SECTION_LABEL_TOGGLES.to_string()}>
                        {
                            for action in TOGGLES {
                                self.row(ui, theme, page, action, config, link, hotkeys, ready, busy);
                            }
                        }
                    </setting_group>
                });
            });
        });
    }

    /// The row of one action: its keys, the button that waits for new ones, and the one that
    /// clears them.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        action: &'static str,
        config: &Config,
        link: Option<&CoreLink>,
        hotkeys: &dyn HotkeyService,
        ready: bool,
        busy: bool,
    ) {
        let saved = &config.hotkey_bindings();
        let label = action_label(action);
        let keys = saved_keys(saved, action);
        let id = row_id(action);
        let recording = self.recording == Some(action);
        let unsupported = action == "hold_mic_input";
        let disabled = !ready || busy || unsupported;
        let cannot_clear = !ready || busy;
        let description = match action {
            "hold_mic_input" => Some(text::HOLD_UNAVAILABLE.to_string()),
            QUICK_CHAT => Some(quick_chat::SHORTCUT_HINT.to_string()),
            _ => None,
        };
        // The button of the keys, and whether the ✕ beside it was pressed.
        let pressed: Cell<Option<cpui::Response>> = Cell::new(None);
        let cleared = Cell::new(false);
        let conflict = self.unbound.iter().any(|item| item.action == action && item.other_app);
        let mut control = |ui: &mut Ui<'_>| {
            let mut focused = false;
            segal_cpui::view!(ui, theme, {
                <row class="gap-xs items-center">
                    {
                        let words = if recording {
                            text::INPUT_PLACEHOLDER.to_string()
                        } else {
                            keys.as_deref().map(shown_keys).unwrap_or_else(|| text::UNASSIGNED_PLACEHOLDER.to_string())
                        };
                        let said = [label.as_str(), words.as_str()].join(": ");
                        let face = match keys.as_deref() {
                            _ if recording => HotkeyFace::Waiting(&words),
                            Some(keys) => HotkeyFace::Keys(keys),
                            None => HotkeyFace::Unassigned(&words),
                        };
                        let factor = theme.ui_scaling_percent as f32 / 100.0;
                        if !recording && keys.is_none() {
                            segal_cpui::components::state_chip(ui, theme, &words, ReadoutTone::Info);
                        } else {
                            let width = face.width(ui, theme, factor);
                            ui.row().rounded(theme.radii.small).when(conflict, |row| row.border(1., theme.palette.state_failed)).children(|ui| {
                                ui.canvas(width, ui.theme().control_height_sm).paint(|painter| face.paint(painter, theme, factor, disabled));
                            });
                        }
                        let verb = if keys.is_some() { text::CHANGE_KEY } else { text::ASSIGN_KEY };
                        let field = ui.button(verb.to_string()).small().outline().disabled(disabled).aria_label(&said).row_description(description.as_deref()).response();
                        if let Some(hint) = &description { ui.tooltip(&field, hint); }
                        land(ui, page, id, &field, disabled);
                        focused |= field.focused();
                        pressed.set(Some(field));
                        // A saved value this screen cannot read is still keys to clear. With none saved
                        // there is nothing to clear and nothing to press: the words end the row.
                        if saved.get(action).is_some_and(|keys| !keys.is_null()) {
                            let clear_words = tr!(quick_chat::CLEAR_SHORTCUT, action = &label).to_string();
                            let clear = ui
                                .button("")
                                .icon(IconName::Close)
                                .icon_only()
                                .small()
                                .ghost()
                                .disabled(cannot_clear)
                                .aria_label(&clear_words)
                                .row_description(description.as_deref())
                                .tooltip(&clear_words)
                                .response();
                            if !cannot_clear {
                                page.tab_stop(&clear);
                            }
                            focused |= clear.focused();
                            if clear.clicked() && !cannot_clear {
                                cleared.set(true);
                                // The ✕ goes away with the keys.
                                page.hand_over(ui, &field);
                            }
                        }
                    }
                </row>
            });
            focused
        };
        ui.row().w_fill().min_h(44. * theme.ui_scaling_percent as f32 / 100.).flex_wrap().items_center().gap(theme.spacing.small).children(|ui| {
            segal_cpui::view!(ui, theme, {
                <row class="w-full items-center gap-sm">
                    {
                        segal_cpui::view!(ui, theme, {
                            <text>{&label}</text>
                        });
                        if conflict {
                            segal_cpui::components::state_chip(ui, theme, &text::APP_CONFLICT.to_string(), ReadoutTone::Failed);
                        }
                    }
                </row>
            });
            control(ui);
        });
        segal_cpui::view!(ui, theme, {
            <col class="w-full">
                {
                    self.finish_hotkey_press(ui, action, pressed.take(), cleared.get(), recording, disabled, config, link, hotkeys);
                    self.action_notices(ui, theme, action, config, hotkeys);
                    if action == QUICK_CHAT && keys.is_none() && let Some(owner) = quick_chat_conflict(saved) {
                        let words = tr!(own_text::QUICK_CHAT_CONFLICT, action = action_label(&owner)).to_string();
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&words} />
                        });
                    }
                }
            </col>
        });
    }

    /// While the row of `action` waits for keys: takes the first key pressed with the modifiers
    /// held, or stops waiting on Esc, on Tab, on a press of the pointer elsewhere, or on a press
    /// of the button itself.
    fn listen(&mut self, ui: &mut Ui<'_>, action: &'static str, field: &cpui::Response, config: &Config, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        // The first key of the frame that counts ends the wait. The key that started the wait,
        // alone, within REPEAT_GAP of its last coming, is that key repeating while it is held:
        // it is passed over, and the keys after it in the same frame are looked at. Pressed
        // again after a pause, or any other key, is taken.
        let shortcuts: Vec<Shortcut> = ui.input().shortcuts.clone();
        let mut first: Option<Shortcut> = None;
        let mut repeated = false;
        for shortcut in shortcuts {
            if shortcut.mods == cpui::Mods::default()
                && let Some((key, seen)) = self.starter
                && shortcut.key == key
            {
                let now = std::time::Instant::now();
                if now.duration_since(seen) < REPEAT_GAP {
                    self.starter = Some((key, now));
                    repeated = true;
                    continue;
                }
            }
            first = Some(shortcut);
            break;
        }
        if let Some(shortcut) = first {
            self.recording = None;
            if !matches!(shortcut.key, KeyCode::Named(Key::Escape | Key::Tab)) {
                match names_of(&shortcut) {
                    Some(names) => self.take(action, names, config, link, hotkeys),
                    None => self.said = Some((action, Said::Refused(own_text::KEY_UNUSABLE.to_string()))),
                }
            }
            return;
        }
        let pointer_elsewhere = ui.input().pressed && !field.hovered();
        // A repeat of the starting key also presses the button it rests on: that press is the
        // repeat passed over, and the wait goes on. The pointer still ends it.
        let pointer_used = ui.input().pressed || ui.input().released;
        let pressed_by_repeat = repeated && !pointer_used;
        if pointer_elsewhere || (field.clicked() && !pressed_by_repeat) {
            self.recording = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use cpui::Mods;

    use super::*;

    #[test]
    fn workflow_hotkeys_pause_and_reject_queued_presses_after_a_switch() {
        use astarot_core::config::{Environment, Platform};
        use astarot_core::controller::messages::plan::node_values::NodeValue;
        let dir = tempfile::tempdir().unwrap();
        let mut options = astarot_core::backend::Options::new(Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().into(),
            data_dir: dir.path().into(),
            app_dir: dir.path().into(),
            platform: Platform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        let link = CoreLink::start(options, crate::core_link::Hooks::default());
        let core = link.backend().core();
        let mut draft = core.default_project().duplicate("Shortcut".into());
        let key = draft.graph.add_node("core.trigger.hotkey", [100, 200]).unwrap();
        draft.graph.nodes.iter_mut().find(|n| n.id == key).unwrap().set_own(&NodeValue::TriggerHotkey("Ctrl+F9".into()));
        let gate = draft.graph.add_node("core.toggle_gate", [300, 200]).unwrap();
        draft.graph.connect_ports(&key, "event", &gate, "toggle").unwrap();
        let saved = core.save_project(draft).unwrap();
        assert!(core.select_project(saved.clone(), core.revoke_delivery()));
        let mut page = HotkeysPage::new();
        assert!(page.follow_workflow(&link));
        let id = page.workflow[0].id.clone();
        assert_eq!(page.workflow[0].accelerator, "Ctrl+F9");
        assert!(page.workflow_labels[&id.0].contains(&key));
        page.fire_workflow(&link, &id);
        assert_eq!(core.toggle_gate_node(&gate), Some(true));
        page.paused = true;
        page.fire_workflow(&link, &id);
        assert_eq!(core.toggle_gate_node(&gate), Some(false));
        page.paused = false;
        assert!(core.select_project(saved, core.revoke_delivery()));
        assert!(page.follow_workflow(&link));
        page.fire_workflow(&link, &id);
        assert_eq!(core.toggle_gate_node(&gate), Some(false));
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    fn press(key: impl Into<KeyCode>, ctrl: bool, shift: bool, alt: bool) -> Shortcut {
        Shortcut { mods: Mods { cmd: false, ctrl, alt, shift }, key: key.into() }
    }

    #[test]
    fn a_press_is_named_as_the_shipping_screen_records_it() {
        assert_eq!(names_of(&press('q', true, true, false)), Some(vec!["Ctrl".into(), "Shift".into(), "Q".into()]));
        assert_eq!(names_of(&press('/', false, true, true)), Some(vec!["Shift".into(), "Alt".into(), "/".into()]));
        assert_eq!(names_of(&press(Key::F5, false, false, false)), Some(vec!["F5".into()]));
        assert_eq!(names_of(&press(Key::Up, true, false, false)), Some(vec!["Ctrl".into(), "ArrowUp".into()]));
        assert_eq!(names_of(&press(' ', true, false, false)), Some(vec!["Ctrl".into(), "Space".into()]));
        assert_eq!(names_of(&press(Key::Escape, false, false, false)), None);
        assert_eq!(names_of(&press(Key::Tab, false, false, false)), None);
        assert_eq!(names_of(&press(Key::Copy, true, false, false)), None);
        // Every name it gives is one the hotkeys read.
        for shortcut in [press('q', true, true, false), press(Key::PageDown, false, false, true), press('1', true, false, false)] {
            assert!(Chord::from_keys(&names_of(&shortcut).unwrap()).is_ok(), "{shortcut:?}");
        }
    }

    #[test]
    fn the_same_chord_saved_for_another_action_is_found_in_any_form() {
        let saved = json!({ "toggle_tts": ["Shift", "Ctrl", "T"], "stop_voice": null, "toggle_rvc": ["Ctrl", "R", 3] });
        let chord = Chord::from_keys(&["Ctrl", "Shift", "T"]).unwrap();
        assert_eq!(taken_by(&saved, "toggle_translation", &chord).as_deref(), Some("toggle_tts"));
        // Its own keys are not another action's.
        assert_eq!(taken_by(&saved, "toggle_tts", &chord), None);
        assert_eq!(taken_by(&saved, "toggle_translation", &Chord::from_keys(&["Ctrl", "R"]).unwrap()), None);
    }

    #[test]
    fn the_list_uses_the_desktop_assignment_even_when_the_request_was_different() {
        let status = ShortcutStatus::Active {
            configurable: true,
            assigned: std::sync::Arc::new([("toggle_translation".into(), "Ctrl+Y".into())].into()),
        };
        assert_eq!(displayed_keys(&status, "toggle_translation", vec!["Ctrl", "T"]), ["Ctrl+Y"]);
        assert!(displayed_keys(&status, "stop_all", vec!["Ctrl", "S"]).is_empty());
        assert_eq!(displayed_keys(&ShortcutStatus::Empty, "toggle_translation", vec!["Ctrl", "T"]), ["Ctrl", "T"]);
    }

    #[test]
    fn every_served_action_has_a_row_and_a_name() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut ids: Vec<&str> = SERVED.iter().map(|action| row_id(action)).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), SERVED.len());
        assert!(!ids.contains(&"hotkeys.other"));
        assert_eq!(STOP.len() + 1 + TOGGLES.len() + TALK_AI_HOTKEYS.len(), SERVED.len() + 1);
        assert!(!SERVED.contains(&"hold_mic_input"));
        for action in SERVED.into_iter().chain(crate::saved_phrases_page::SLOTS) {
            assert_eq!(list_groups().iter().filter(|(_, group)| group.contains(&action)).count(), 1, "{action}");
        }
        assert!(STOP.contains(&"stop_all"));
        assert_eq!(action_label("stop_all"), "Stop all");
        assert!(SERVED.contains(&QUICK_CHAT));
        assert_eq!(action_label(QUICK_CHAT), "Open quick chat");
        assert_eq!(action_label("toggle_translation"), "Toggle Translation");
        assert_eq!(action_label("toggle_rvc"), "Toggle Voice changer (RVC)");
    }

    #[test]
    fn hotkey_list_shows_hierarchy_and_filters_assigned_only() {
        let _language = astarot_i18n::testing::use_language("ja");
        let dir = tempfile::tempdir().expect("tempdir");
        let env = astarot_core::config::Environment {
            version: "0.13.0-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: astarot_core::config::Platform::current(),
            compute_devices: vec![astarot_core::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = Config::open_with(env, astarot_core::config::secrets::MemoryStore::new());
        config.write_json(keys::HOTKEYS, json!({ "open_quick_chat": ["Ctrl", "Shift", "Q"] })).unwrap();
        let platform = astarot_platform::Platform::noop("0.13.0-test", true);
        let theme = SegalTheme::default();
        let font_set = segal_cpui::FontConfig::default().to_cpui_font_set();
        let mut target = cpui::Offscreen::with_fonts(960.0, 760.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = cpui::Context::new(theme.to_cpui_theme());

        struct Harness {
            page: HotkeysPage,
            theme: SegalTheme,
            config: std::sync::Arc<Config>,
            platform: astarot_platform::Platform,
        }
        impl cpui::App for Harness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(self.theme.spacing.medium).gap(self.theme.spacing.medium).bg(self.theme.palette.canvas).children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(self.theme.spacing.medium).children(|ui| {
                            let _ = self.page.show_list(ui, &self.theme, &self.config, self.platform.hotkeys.as_ref());
                        });
                    });
                });
            }
        }
        let mut app = Harness { page: HotkeysPage::new(), theme, config, platform };
        let _ = ctx.frame(&mut target, &mut app);
        let texts_all: Vec<String> = ctx
            .accessibility()
            .nodes
            .into_iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(texts_all.iter().any(|t| t.contains("割当済み 1 /")), "expected assigned count badge, got {texts_all:?}");
        assert!(texts_all.iter().any(|t| t == "停止とミュート"));
        assert!(texts_all.iter().any(|t| t == "入力の小窓"));

        let save = |name: &str, target: &cpui::Offscreen| {
            if let Ok(dir) = std::env::var("ASTAROT_UI_SHOT_DIR") {
                let pic = target.snapshot();
                let mut rgb = Vec::with_capacity((pic.width * pic.height * 3) as usize);
                for &px in &pic.pixels {
                    rgb.extend([(px >> 16) as u8, (px >> 8) as u8, px as u8]);
                }
                image::RgbImage::from_raw(pic.width, pic.height, rgb)
                    .expect("rgb")
                    .save(std::path::Path::new(&dir).join(name))
                    .expect("save png");
            }
        };
        save("hotkeys-all-after.png", &target);

        app.page.list_assigned_only = true;
        let _ = ctx.frame(&mut target, &mut app);
        let texts_only: Vec<String> = ctx
            .accessibility()
            .nodes
            .into_iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(!texts_only.iter().any(|t| t == "停止とミュート"), "empty categories should hide in assigned-only mode");
        assert!(texts_only.iter().any(|t| t == "入力の小窓"), "assigned category stays visible");
        assert!(!texts_only.iter().any(|t| t == "ウィンドウと機能の切り替え"), "empty categories should hide in assigned-only mode");
        save("hotkeys-assigned-only-after.png", &target);
    }
}
