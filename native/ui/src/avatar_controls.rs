//! What the toggles of the user's avatar ask of the app, through the avatar link (the experimental
//! feature `avatar_parameters`, with its part `controls` on).
//!
//! The core hears the toggles and says what each asks for (`/run/avatar_parameter_control`); the
//! app does it with its own switches and language choices, as the shipping app's main window does
//! (`AvatarParametersController.tsx`, `avatarParameters.ts`):
//!
//! - `toggle_translation`, `toggle_tts`, `toggle_captions` set the translation switch, the text to
//!   speech switch and the single-line captions to the toggle's value. A switch is pressed only
//!   when it is not there already, with the same press as the control panel's, so its checks
//!   apply. A value that comes while the switch is still changing waits, and the last one is
//!   applied once the switch has settled: the core says a toggle's value once.
//! - `your_language` and `target_language` choose the language of the user, or of the first
//!   target, in the preset in use, by its BCP-47 tag. A tag no language has is passed over.
//! - `avatar_changed` comes before the new avatar's toggles: every value that waits is dropped.
//! - While the link or its controls are off, nothing is done, and what waits is dropped.

use astarot_core::config::{Config, keys};
use serde_json::Value;

use crate::core_link::{CoreLink, Push};

/// The line the core says a toggle's request on.
pub const CONTROL_LINE: &str = "/run/avatar_parameter_control";

/// A switch an avatar toggle sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Translation,
    Tts,
    Captions,
}

impl Target {
    const ALL: [Target; 3] = [Target::Translation, Target::Tts, Target::Captions];

    fn index(self) -> usize {
        match self {
            Target::Translation => 0,
            Target::Tts => 1,
            Target::Captions => 2,
        }
    }
}

/// What a toggle asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// A switch set to the toggle's value.
    Set(Target, bool),
    /// The user's language, by its BCP-47 tag.
    YourLanguage(String),
    /// The other person's language, by its BCP-47 tag.
    TargetLanguage(String),
    /// The avatar changed: the values that wait are dropped.
    AvatarChanged,
}

/// What a line of the core asks for; none for one the app does not know.
pub fn control_of(payload: &Value) -> Option<Control> {
    let action = payload.get("action")?.as_str()?;
    let on = payload.get("on").and_then(Value::as_bool);
    let language = payload.get("language").and_then(Value::as_str).filter(|tag| !tag.is_empty());
    match (action, on, language) {
        ("toggle_translation", Some(on), _) => Some(Control::Set(Target::Translation, on)),
        ("toggle_tts", Some(on), _) => Some(Control::Set(Target::Tts, on)),
        ("toggle_captions", Some(on), _) => Some(Control::Set(Target::Captions, on)),
        ("your_language", _, Some(tag)) => Some(Control::YourLanguage(tag.to_owned())),
        ("target_language", _, Some(tag)) => Some(Control::TargetLanguage(tag.to_owned())),
        ("avatar_changed", ..) => Some(Control::AvatarChanged),
        _ => None,
    }
}

/// The language and the country a BCP-47 tag names, as the language choices name them; none for
/// a tag no language has. Case does not matter.
pub fn language_of_tag(tag: &str) -> Option<(String, String)> {
    for (language, countries) in astarot_core::languages::transcription() {
        let Some(countries) = countries.as_object() else { continue };
        for (country, codes) in countries {
            if codes.get("Google").and_then(Value::as_str).is_some_and(|code| code.eq_ignore_ascii_case(tag)) {
                return Some((language.clone(), country.clone()));
            }
        }
    }
    None
}

/// Whether the avatar's toggles work the app now: the link and its controls are on.
pub fn controls_on(config: &Config) -> bool {
    let link_on = config.read_json(keys::EXPERIMENTAL_FEATURES).get("avatar_parameters").and_then(Value::as_bool).unwrap_or(false);
    let controls = config.read_json(keys::AVATAR_PARAMETERS).get("controls").and_then(Value::as_bool).unwrap_or(true);
    link_on && controls
}

/// A switch as a toggle reads it: its value, and whether it is still changing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchNow {
    pub on: bool,
    pub changing: bool,
}

/// The toggles' requests that wait.
#[derive(Debug, Default)]
pub struct AvatarControls {
    /// The number of the last line read.
    seq: u64,
    /// The value each switch waits to be set to.
    waiting: [Option<bool>; 3],
    /// The languages asked for and not chosen yet: (the user's, the language's key).
    languages: Vec<(bool, String)>,
    /// How many languages were asked for so far: the choices read for one ask are not used for
    /// a later one.
    language_asks: u64,
}

impl AvatarControls {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads what the core said since the last look. While the controls are off, what was said
    /// and what waits is dropped.
    pub fn hear(&mut self, link: &CoreLink, on: bool) {
        let pushes = link.pushes_since(self.seq);
        for push in &pushes {
            if on && push.endpoint == CONTROL_LINE && push.status == 200 && push.result["action"] == "phrase" {
                // Each edge is a separate input, even if two presses arrive in one frame.
                let payload = serde_json::json!({
                    "id": format!("avatar-{}", push.seq),
                    "avatar_phrase": push.result["slot"],
                    "epoch": push.result["epoch"],
                });
                let request = <astarot_core::protocol::input::SendMessageBoxRequest as astarot_core::protocol::input::FromRequest>::from_request(&payload);
                link.send_command(astarot_core::dispatch::CoreCommand::SendMessageBox(request));
            }
        }
        self.take(pushes, on);
    }

    /// Takes the lines the core said since the last look, oldest first.
    fn take(&mut self, pushes: Vec<Push>, on: bool) {
        for push in pushes {
            // Lines were lost from the kept ones while this did not look: an avatar change may
            // be among them, so nothing that waits is kept for the avatar worn now.
            if self.seq > 0 && push.seq > self.seq + 1 {
                self.forget();
            }
            self.seq = push.seq;
            if push.endpoint != CONTROL_LINE || push.status != 200 || !on {
                continue;
            }
            match control_of(&push.result) {
                Some(Control::Set(target, value)) => self.waiting[target.index()] = Some(value),
                Some(Control::YourLanguage(tag)) => self.ask_language(true, &tag),
                Some(Control::TargetLanguage(tag)) => self.ask_language(false, &tag),
                Some(Control::AvatarChanged) => self.forget(),
                None => {}
            }
        }
        if !on {
            self.forget();
        }
    }

    fn ask_language(&mut self, yours: bool, tag: &str) {
        if let Some((language, country)) = language_of_tag(tag) {
            self.languages.retain(|(asked, _)| *asked != yours);
            self.languages.push((yours, format!("{language}\u{1f}{country}")));
            self.language_asks += 1;
        }
    }

    /// How many languages were asked for so far.
    pub fn language_asks(&self) -> u64 {
        self.language_asks
    }

    /// Drops every value that waits, and the languages asked for.
    pub fn forget(&mut self) {
        self.waiting = [None; 3];
        self.languages.clear();
    }

    /// Whether a language waits to be chosen.
    pub fn has_language(&self) -> bool {
        !self.languages.is_empty()
    }

    /// The switches to press now, given each one as it is: the ones whose value waits and that
    /// have settled somewhere else. A switch that has settled where its toggle is leaves it be.
    /// What is answered no longer waits.
    pub fn presses(&mut self, now: impl Fn(Target) -> SwitchNow) -> Vec<Target> {
        let mut presses = Vec::new();
        for target in Target::ALL {
            let Some(wanted) = self.waiting[target.index()] else { continue };
            let switch = now(target);
            if switch.changing {
                continue;
            }
            self.waiting[target.index()] = None;
            if switch.on != wanted {
                presses.push(target);
            }
        }
        presses
    }

    /// Whether a value waits for its switch.
    pub fn is_waiting(&self) -> bool {
        self.waiting.iter().any(Option::is_some) || !self.languages.is_empty()
    }

    /// The next language to choose, once the language choices are read: (the user's, the key).
    /// One at a time: the choices take one change while another is answered.
    pub fn take_language(&mut self) -> Option<(bool, String)> {
        (!self.languages.is_empty()).then(|| self.languages.remove(0))
    }

    /// Puts a language back that could not be chosen yet.
    pub fn keep_language(&mut self, yours: bool, key: String) {
        self.languages.insert(0, (yours, key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_cores_lines_are_read_as_the_shipping_app_reads_them() {
        assert_eq!(control_of(&json!({ "action": "toggle_translation", "on": true })), Some(Control::Set(Target::Translation, true)));
        assert_eq!(control_of(&json!({ "action": "toggle_tts", "on": false })), Some(Control::Set(Target::Tts, false)));
        assert_eq!(control_of(&json!({ "action": "toggle_captions", "on": true })), Some(Control::Set(Target::Captions, true)));
        assert_eq!(control_of(&json!({ "action": "your_language", "language": "ja-JP" })), Some(Control::YourLanguage("ja-JP".into())));
        assert_eq!(control_of(&json!({ "action": "target_language", "language": "en-US" })), Some(Control::TargetLanguage("en-US".into())));
        assert_eq!(control_of(&json!({ "action": "avatar_changed" })), Some(Control::AvatarChanged));
        for unknown in [json!({ "action": "toggle_tts" }), json!({ "action": "your_language", "language": "" }), json!({ "action": "other" }), json!("x")] {
            assert_eq!(control_of(&unknown), None, "{unknown}");
        }
    }

    #[test]
    fn a_tag_names_its_language_and_country_whatever_its_case() {
        assert_eq!(language_of_tag("ja-JP"), Some(("Japanese".into(), "Japan".into())));
        assert_eq!(language_of_tag("EN-us"), Some(("English".into(), "United States".into())));
        assert_eq!(language_of_tag("xx-YY"), None);
    }

    #[test]
    fn a_switch_is_pressed_only_where_it_is_not_and_a_value_waits_while_it_changes() {
        let mut controls = AvatarControls::new();
        controls.waiting = [Some(true), Some(false), None];
        // Translation is still changing; text to speech is off already.
        let presses = controls.presses(|target| match target {
            Target::Translation => SwitchNow { on: false, changing: true },
            _ => SwitchNow { on: false, changing: false },
        });
        assert!(presses.is_empty());
        assert_eq!(controls.waiting, [Some(true), None, None], "the value waits for the switch that changes");
        // Settled off: pressed once, and then no more.
        assert_eq!(controls.presses(|_| SwitchNow { on: false, changing: false }), [Target::Translation]);
        assert!(controls.presses(|_| SwitchNow { on: false, changing: false }).is_empty());
        // The avatar changed: what waited is dropped, the languages asked for too.
        controls.waiting = [Some(true), Some(true), Some(true)];
        controls.ask_language(true, "ja-JP");
        assert!(controls.has_language());
        controls.forget();
        assert!(!controls.is_waiting() && !controls.has_language());
    }

    #[test]
    fn lines_lost_from_the_kept_ones_drop_what_waits() {
        let line = |seq: u64, result: Value| Push { seq, endpoint: CONTROL_LINE.to_owned(), status: 200, result };
        let mut controls = AvatarControls::new();
        controls.take(vec![line(1, json!({ "action": "toggle_translation", "on": true })), line(2, json!({ "action": "your_language", "language": "ja-JP" }))], true);
        assert!(controls.is_waiting() && controls.has_language());
        // The next lines follow on: what waits stays.
        controls.take(vec![line(3, json!({ "action": "other" }))], true);
        assert!(controls.is_waiting() && controls.has_language());
        // Lines 4 to 9 were pushed out before this looked (an avatar change may be among them):
        // what waited is dropped, and what comes after the gap is taken.
        controls.take(vec![line(10, json!({ "action": "toggle_tts", "on": false }))], true);
        assert!(!controls.has_language());
        assert_eq!(controls.waiting, [None, Some(false), None]);
    }

    #[test]
    fn each_language_asked_for_is_counted_also_after_the_avatar_changed() {
        let mut controls = AvatarControls::new();
        controls.ask_language(true, "ja-JP");
        assert_eq!(controls.language_asks(), 1);
        // Dropped with the avatar, then asked for again: a new ask, whose choices are read anew.
        controls.forget();
        controls.ask_language(true, "ja-JP");
        assert_eq!(controls.language_asks(), 2);
        // A tag no language has asks for nothing.
        controls.ask_language(false, "xx-YY");
        assert_eq!(controls.language_asks(), 2);
    }
}
