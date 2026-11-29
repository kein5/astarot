//! The avatar link (#382): avatar parameters between ASTAROT and the user's own avatar in VRChat,
//! over OSC. It is the experimental feature `avatar_parameters` (`EXPERIMENTAL_FEATURES`), off until
//! the user turns it on; each part has its own switch and each value its own parameter name
//! (`AVATAR_PARAMETERS`, [`crate::config::schema::AVATAR_PARAMETER_NAMES`]).
//!
//! - Speech (`speech`): `speaking` is true while text to speech is heard; `emotion` is the number of
//!   the first Irodori-TTS emoji in the spoken text, its place in [`EMOJIS`] (1 to 39), and 0
//!   without one. The same emoji gives the voice its style and the avatar its expression.
//! - State (`state`): `translating` follows the translation switch; `rvc` is true while the voice
//!   changer runs.
//! - Controls (`controls`): a button of the avatar's menu (a bool or int parameter that goes from
//!   off to on) works the translation, text to speech or single-line captions switch, or picks the
//!   language of the user or of the other person (the name's prefix, `/` and a BCP-47 tag). The main
//!   window does it (`/run/avatar_parameter_control`), through the same code as its own switch or
//!   language choice, so its checks and notices apply. What an avatar sends as it loads only sets
//!   where the buttons start: nothing is worked by it.
//!
//! What is sent: a value only when it changes, and every value again after an avatar change, as
//! VRChat sets a new avatar's parameters to their defaults. A part turned off, a renamed
//! parameter and the whole link turned off reset what they had sent (false, 0) once, so the avatar
//! does not keep showing an old state. Receiving needs VRChat on this PC and OSCQuery on, as mic
//! mute sync does; sending goes to the OSC destination.
//!
//! Nothing here logs text, names or values.

use super::Core;
use super::adapters::AVATAR_CHANGE;
use crate::config::schema::AVATAR_PARAMETER_NAMES;
use astarot_adapters::osc::{AVATAR_PARAMETERS, OscArg};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often the link looks at the app's state while it is on.
const TICK: Duration = Duration::from_millis(100);
/// How often it looks while it is off, for the switch.
const IDLE_TICK: Duration = Duration::from_millis(500);
/// How long after an avatar change the values from the avatar are taken as its defaults loading.
const LOADING: Duration = Duration::from_secs(2);

/// Irodori-TTS's emojis, in the order of its list ([EMOJI_ANNOTATIONS.md] of Irodori-TTS-500M-v2,
/// MIT). `emotion` is an emoji's place here, from 1. Text-style variation selectors (U+FE0F) are
/// ignored when the text is read.
///
/// [EMOJI_ANNOTATIONS.md]: https://huggingface.co/Aratako/Irodori-TTS-500M-v2/blob/main/EMOJI_ANNOTATIONS.md
pub const EMOJIS: [&str; 39] = [
    "\u{1F442}",                   // 1 whisper
    "\u{1F62E}\u{200D}\u{1F4A8}", // 2 breath, sigh
    "\u{23F8}",                    // 3 pause
    "\u{1F92D}",                   // 4 giggle
    "\u{1F975}",                   // 5 panting
    "\u{1F4E2}",                   // 6 echo
    "\u{1F60F}",                   // 7 teasing
    "\u{1F97A}",                   // 8 trembling, unsure
    "\u{1F32C}",                   // 9 out of breath
    "\u{1F62E}",                   // 10 gasp
    "\u{1F445}",                   // 11 licking, chewing
    "\u{1F48B}",                   // 12 lip noise
    "\u{1FAF6}",                   // 13 gently
    "\u{1F62D}",                   // 14 sobbing, sadness
    "\u{1F631}",                   // 15 scream
    "\u{1F62A}",                   // 16 sleepy
    "\u{23E9}",                    // 17 fast
    "\u{1F4DE}",                   // 18 over a phone
    "\u{1F422}",                   // 19 slowly
    "\u{1F964}",                   // 20 gulp
    "\u{1F927}",                   // 21 coughing, sneezing
    "\u{1F612}",                   // 22 tut
    "\u{1F630}",                   // 23 flustered
    "\u{1F606}",                   // 24 joyful
    "\u{1F620}",                   // 25 angry
    "\u{1F632}",                   // 26 surprised
    "\u{1F971}",                   // 27 yawn
    "\u{1F616}",                   // 28 in pain
    "\u{1F61F}",                   // 29 worried
    "\u{1FAE3}",                   // 30 shy
    "\u{1F644}",                   // 31 exasperated
    "\u{1F60A}",                   // 32 cheerful
    "\u{1F44C}",                   // 33 nodding
    "\u{1F64F}",                   // 34 pleading
    "\u{1F974}",                   // 35 drunk
    "\u{1F3B5}",                   // 36 humming
    "\u{1F910}",                   // 37 muffled
    "\u{1F60C}",                   // 38 relieved
    "\u{1F914}",                   // 39 questioning
];

/// The number of the first of [`EMOJIS`] in `text`, or 0. Where two start at the same place, the
/// longer one counts (the sigh before the gasp it starts with).
pub fn emotion_of(text: &str) -> i32 {
    let text: String = text.chars().filter(|c| *c != '\u{FE0F}').collect();
    let mut best: Option<(usize, usize, usize)> = None;
    for (index, emoji) in EMOJIS.iter().enumerate() {
        if let Some(at) = text.find(emoji) {
            let better = match best {
                None => true,
                Some((best_at, best_len, _)) => at < best_at || (at == best_at && emoji.len() > best_len),
            };
            if better {
                best = Some((at, emoji.len(), index));
            }
        }
    }
    best.map_or(0, |(_, _, index)| index as i32 + 1)
}

/// `AVATAR_PARAMETERS` as the link reads it, with whether the experimental feature is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSettings {
    /// The experimental feature `avatar_parameters` is on.
    pub enabled: bool,
    pub speech: bool,
    pub state: bool,
    pub controls: bool,
    /// Each part's parameter name; an empty one sends and hears nothing.
    pub names: HashMap<&'static str, String>,
}

/// The experimental feature's id (`EXPERIMENTAL_FEATURE_IDS`).
pub const FEATURE_ID: &str = "avatar_parameters";

impl LinkSettings {
    /// `value` is `AVATAR_PARAMETERS`, `features` is `EXPERIMENTAL_FEATURES`: only a confirmed
    /// `true` turns the link on.
    pub fn read(value: &Value, features: &Value) -> Self {
        let switch = |part: &str, default: bool| value.get(part).and_then(Value::as_bool).unwrap_or(default);
        let names = AVATAR_PARAMETER_NAMES
            .iter()
            .map(|(part, default)| {
                let name = value.get("names").and_then(|names| names.get(*part)).and_then(Value::as_str).unwrap_or(default);
                (*part, name.to_string())
            })
            .collect();
        let enabled = features.get(FEATURE_ID).and_then(Value::as_bool) == Some(true);
        Self { enabled, speech: switch("speech", true), state: switch("state", true), controls: switch("controls", true), names }
    }

    fn name(&self, part: &str) -> Option<&str> {
        self.names.get(part).map(String::as_str).filter(|name| !name.is_empty())
    }
}

/// What the link sees of the app at a look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Observed {
    /// Text to speech is heard now.
    pub speaking: bool,
    /// The spoken text's emotion ([`emotion_of`]); 0 while nothing is heard.
    pub emotion: i32,
    pub translating: bool,
    pub rvc: bool,
}

/// The values the avatar should have now, by parameter name.
pub fn desired(settings: &LinkSettings, observed: Observed) -> Vec<(String, OscArg)> {
    if !settings.enabled {
        return Vec::new();
    }
    let mut values = Vec::new();
    let mut put = |part: &str, value: OscArg| {
        if let Some(name) = settings.name(part) {
            values.push((name.to_string(), value));
        }
    };
    if settings.speech {
        put("speaking", OscArg::Bool(observed.speaking));
        put("emotion", OscArg::Int(if observed.speaking { observed.emotion } else { 0 }));
    }
    if settings.state {
        put("translating", OscArg::Bool(observed.translating));
        put("rvc", OscArg::Bool(observed.rvc));
    }
    values
}

/// A value's reset: false for a bool, 0 for a number.
fn reset(value: &OscArg) -> OscArg {
    match value {
        OscArg::Int(_) => OscArg::Int(0),
        OscArg::Float(_) => OscArg::Float(0.0),
        _ => OscArg::Bool(false),
    }
}

/// What to send to go from `sent` to `desired`: the values that changed, then a reset for each
/// name sent before that is no longer wanted.
pub fn plan(sent: &HashMap<String, OscArg>, desired: &[(String, OscArg)]) -> Vec<(String, OscArg)> {
    let mut sends: Vec<(String, OscArg)> =
        desired.iter().filter(|(name, value)| sent.get(name) != Some(value)).cloned().collect();
    let mut gone: Vec<(String, OscArg)> = sent
        .iter()
        .filter(|(name, _)| !desired.iter().any(|(wanted, _)| wanted == *name))
        .map(|(name, value)| (name.clone(), reset(value)))
        .collect();
    gone.sort_by(|a, b| a.0.cmp(&b.0));
    sends.extend(gone);
    sends
}

/// What a button of the avatar asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    ToggleTranslation,
    ToggleTts,
    ToggleCaptions,
    /// The user's own language, by BCP-47 tag.
    YourLanguage(String),
    /// The other person's language, by BCP-47 tag.
    TargetLanguage(String),
}

impl Control {
    pub fn to_json(&self) -> Value {
        match self {
            Self::ToggleTranslation => json!({ "action": "toggle_translation" }),
            Self::ToggleTts => json!({ "action": "toggle_tts" }),
            Self::ToggleCaptions => json!({ "action": "toggle_captions" }),
            Self::YourLanguage(tag) => json!({ "action": "your_language", "language": tag }),
            Self::TargetLanguage(tag) => json!({ "action": "target_language", "language": tag }),
        }
    }
}

/// A BCP-47 tag as a language button carries it: letters, digits and `-`, at most 35 characters.
fn valid_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 35 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The control a parameter `name` (below `/avatar/parameters/`) is, for these settings.
pub fn control_for(settings: &LinkSettings, name: &str) -> Option<Control> {
    if !settings.enabled || !settings.controls {
        return None;
    }
    let is = |part: &str| settings.name(part) == Some(name);
    if is("toggle_translation") {
        return Some(Control::ToggleTranslation);
    }
    if is("toggle_tts") {
        return Some(Control::ToggleTts);
    }
    if is("toggle_captions") {
        return Some(Control::ToggleCaptions);
    }
    let below = |part: &str| {
        settings.name(part).and_then(|prefix| name.strip_prefix(prefix)).and_then(|rest| rest.strip_prefix('/')).filter(|tag| valid_tag(tag))
    };
    if let Some(tag) = below("your_language") {
        return Some(Control::YourLanguage(tag.to_string()));
    }
    below("target_language").map(|tag| Control::TargetLanguage(tag.to_string()))
}

/// Whether a button is pressed: a bool as it is, a number when it is not 0 (an int) or at least
/// one half (a float). Anything else says nothing.
pub fn pressed(value: Option<&OscArg>) -> Option<bool> {
    match value? {
        OscArg::Bool(on) => Some(*on),
        OscArg::Int(value) => Some(*value != 0),
        OscArg::Float(value) => Some(*value >= 0.5),
        _ => None,
    }
}

/// What the link keeps between looks.
#[derive(Default)]
struct LinkState {
    /// What the avatar was last sent, by parameter name.
    sent: HashMap<String, OscArg>,
    /// What the avatar's buttons last said, by parameter name.
    heard: HashMap<String, bool>,
    /// Until then, the avatar's values only set where its buttons start (an avatar loading).
    loading_until: Option<Instant>,
    /// Text to speech became audible in the speech in progress.
    audible: bool,
    emotion: i32,
}

/// The link's thread and the right to stop it.
struct Watch {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: JoinHandle<()>,
}

#[derive(Default)]
pub(crate) struct AvatarLink {
    /// The core the link works for, set with the routes ([`add`]).
    core: OnceLock<Weak<Core>>,
    state: Mutex<LinkState>,
    watch: Mutex<Option<Watch>>,
}

impl AvatarLink {
    fn state(&self) -> std::sync::MutexGuard<'_, LinkState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Core {
    fn avatar_settings(&self) -> LinkSettings {
        LinkSettings::read(&self.config().get("AVATAR_PARAMETERS"), &self.config().get("EXPERIMENTAL_FEATURES"))
    }

    /// Text to speech became audible (the voice's first audio): the speech's emotion comes from
    /// its text.
    pub(crate) fn avatar_speech_heard(&self, original: &str, translated: Option<&str>) {
        let emotion = match emotion_of(original) {
            0 => translated.map_or(0, emotion_of),
            found => found,
        };
        let mut state = self.avatar.state();
        state.audible = true;
        state.emotion = emotion;
    }

    /// VRChat sent an avatar parameter, or changed the avatar (OSC's receive thread).
    fn avatar_heard(&self, address: &str, args: &[OscArg]) {
        if address == AVATAR_CHANGE {
            let mut state = self.avatar.state();
            // The new avatar starts at its defaults: everything is sent again, and what it sends
            // as it loads presses no button.
            state.sent.clear();
            state.heard.clear();
            state.loading_until = Some(Instant::now() + LOADING);
            return;
        }
        let Some(name) = address.strip_prefix(AVATAR_PARAMETERS) else { return };
        let Some(control) = control_for(&self.avatar_settings(), name) else { return };
        let Some(on) = pressed(args.first()) else { return };
        let press = {
            let mut state = self.avatar.state();
            let before = state.heard.insert(name.to_string(), on);
            let loading = state.loading_until.is_some_and(|until| Instant::now() < until);
            on && before != Some(true) && !loading
        };
        if press {
            self.notify("avatar_parameter_control", control.to_json());
        }
    }

    /// One look: what the avatar should have now, sent where it changed.
    fn avatar_look(&self) {
        let settings = self.avatar_settings();
        let Some(adapters) = self.adapters() else { return };
        let (active, rvc) = self.voice().map_or((false, false), |voice| (voice.speech_active(), voice.conversion_active()));
        let translating = self.config().get_bool("ENABLE_TRANSLATION");
        let mut state = self.avatar.state();
        if !active {
            state.audible = false;
            state.emotion = 0;
        }
        let observed = Observed { speaking: active && state.audible, emotion: state.emotion, translating, rvc };
        let wanted = desired(&settings, observed);
        for (name, value) in plan(&state.sent, &wanted) {
            if adapters.send_avatar_parameter(&name, value.clone()) {
                if wanted.iter().any(|(wanted, _)| *wanted == name) {
                    state.sent.insert(name, value);
                } else {
                    state.sent.remove(&name);
                }
            }
        }
    }

    /// Starts the link: it hears VRChat through the adapters and looks at the app's state. Once
    /// per run.
    pub(crate) fn start_avatar_link(&self) {
        let Some(core) = self.avatar.core.get().cloned() else { return };
        let mut watch = self.avatar.watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if watch.is_some() {
            return;
        }
        if let Some(adapters) = self.adapters() {
            let ear = core.clone();
            adapters.set_avatar_hook(Arc::new(move |address: &str, args: &[OscArg]| {
                if let Some(core) = ear.upgrade() {
                    core.avatar_heard(address, args);
                }
            }));
        }
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let stopping = Arc::clone(&stop);
        let thread = std::thread::Builder::new().name("avatar-parameters".into()).spawn(move || {
            loop {
                let Some(core) = core.upgrade() else { return };
                if *stopping.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) {
                    return;
                }
                core.avatar_look();
                let wait = if core.avatar_settings().enabled { TICK } else { IDLE_TICK };
                drop(core);
                let stopped = stopping.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let (stopped, _) = stopping.1.wait_timeout_while(stopped, wait, |stopped| !*stopped).unwrap_or_else(|poisoned| poisoned.into_inner());
                if *stopped {
                    return;
                }
            }
        });
        if let Ok(thread) = thread {
            *watch = Some(Watch { stop, thread });
        }
    }

    /// Stops the link and waits for its thread. What it had sent is reset first, so the avatar
    /// does not keep showing the app's state after it has quit.
    pub(crate) fn stop_avatar_link(&self) {
        let watch = self.avatar.watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(watch) = watch {
            *watch.stop.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
            watch.stop.1.notify_all();
            if watch.thread.thread().id() != std::thread::current().id() {
                let _ = watch.thread.join();
            }
        }
        let Some(adapters) = self.adapters() else { return };
        let mut state = self.avatar.state();
        for (name, value) in plan(&state.sent, &[]) {
            adapters.send_avatar_parameter(&name, value);
        }
        state.sent.clear();
    }
}

/// Makes the link know its core (an entry of `routes::AREAS`). The setting's endpoints are plain
/// ones ([`super::routes`]).
pub(crate) fn add(b: &mut super::routes::Builder<'_>) {
    let _ = b.core.avatar.core.set(Arc::downgrade(b.core));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> LinkSettings {
        LinkSettings::read(&json!({}), &json!({ "avatar_parameters": true }))
    }

    fn with(value: Value) -> LinkSettings {
        LinkSettings::read(&value, &json!({ "avatar_parameters": true }))
    }

    #[test]
    fn the_first_irodori_emoji_of_the_text_is_its_emotion() {
        assert_eq!(emotion_of("こんにちは"), 0);
        assert_eq!(emotion_of("やった😊"), 32);
        assert_eq!(emotion_of("😭でも😊"), 14, "the first one counts");
        assert_eq!(emotion_of("ふう\u{1F62E}\u{200D}\u{1F4A8}"), 2, "the sigh, not the gasp it starts with");
        assert_eq!(emotion_of("えっ\u{1F62E}"), 10);
        assert_eq!(emotion_of("\u{23F8}\u{FE0F}"), 3, "a variation selector does not hide it");
        assert_eq!(emotion_of("🙂"), 0, "an emoji Irodori-TTS does not list");
        assert_eq!(EMOJIS.iter().collect::<std::collections::HashSet<_>>().len(), EMOJIS.len());
    }

    #[test]
    fn the_settings_read_their_defaults_and_names() {
        let settings = LinkSettings::read(&json!({}), &json!({}));
        assert!(!settings.enabled && settings.speech && settings.state && settings.controls);
        assert_eq!(settings.names["speaking"], "ASTAROT/Speaking");
        assert!(!LinkSettings::read(&json!({}), &json!({ "avatar_parameters": "yes" })).enabled, "only a true turns it on");
        let renamed = with(json!({ "names": { "speaking": "Talking", "rvc": "" } }));
        assert_eq!(renamed.name("speaking"), Some("Talking"));
        assert_eq!(renamed.name("rvc"), None, "an empty name is that part off");
    }

    #[test]
    fn the_avatar_gets_what_the_switches_and_names_ask_for() {
        let seen = Observed { speaking: true, emotion: 32, translating: true, rvc: false };
        assert_eq!(desired(&LinkSettings::read(&json!({}), &json!({})), seen), Vec::new(), "off by default");
        assert_eq!(desired(&on(), seen), vec![
            ("ASTAROT/Speaking".to_string(), OscArg::Bool(true)),
            ("ASTAROT/Emotion".to_string(), OscArg::Int(32)),
            ("ASTAROT/Translating".to_string(), OscArg::Bool(true)),
            ("ASTAROT/RVC".to_string(), OscArg::Bool(false)),
        ]);
        let quiet = Observed { speaking: false, emotion: 32, ..seen };
        assert_eq!(desired(&on(), quiet)[1].1, OscArg::Int(0), "no emotion while nothing is heard");
        let state_only = with(json!({ "speech": false, "names": { "rvc": "" } }));
        assert_eq!(desired(&state_only, seen), vec![("ASTAROT/Translating".to_string(), OscArg::Bool(true))]);
    }

    #[test]
    fn only_changes_are_sent_and_what_is_no_longer_wanted_is_reset() {
        let mut sent = HashMap::new();
        let wanted = vec![("A".to_string(), OscArg::Bool(true)), ("E".to_string(), OscArg::Int(3))];
        assert_eq!(plan(&sent, &wanted), wanted);
        sent.extend(wanted.clone());
        assert_eq!(plan(&sent, &wanted), Vec::new(), "nothing changed");
        let changed = vec![("A".to_string(), OscArg::Bool(false)), ("E".to_string(), OscArg::Int(3))];
        assert_eq!(plan(&sent, &changed), vec![("A".to_string(), OscArg::Bool(false))]);
        assert_eq!(plan(&sent, &[("A".to_string(), OscArg::Bool(true))]), vec![("E".to_string(), OscArg::Int(0))], "a part no longer sent");
        assert_eq!(plan(&sent, &[]), vec![("A".to_string(), OscArg::Bool(false)), ("E".to_string(), OscArg::Int(0))], "the link turned off");
    }

    #[test]
    fn a_button_is_a_switch_or_a_language_by_its_name() {
        let settings = on();
        assert_eq!(control_for(&settings, "ASTAROT/Toggle/Translation"), Some(Control::ToggleTranslation));
        assert_eq!(control_for(&settings, "ASTAROT/Toggle/TTS"), Some(Control::ToggleTts));
        assert_eq!(control_for(&settings, "ASTAROT/Toggle/Captions"), Some(Control::ToggleCaptions));
        assert_eq!(control_for(&settings, "ASTAROT/Lang/Mine/ja-JP"), Some(Control::YourLanguage("ja-JP".into())));
        assert_eq!(control_for(&settings, "ASTAROT/Lang/Theirs/en-US"), Some(Control::TargetLanguage("en-US".into())));
        for other in ["ASTAROT/Lang/Mine", "ASTAROT/Lang/Mine/", "ASTAROT/Lang/MineX/ja", "ASTAROT/Lang/Mine/ja/JP", "MuteSelf", "ASTAROT/Speaking"] {
            assert_eq!(control_for(&settings, other), None, "{other}");
        }
        let off = with(json!({ "controls": false }));
        assert_eq!(control_for(&off, "ASTAROT/Toggle/TTS"), None);
        assert_eq!(control_for(&LinkSettings::read(&json!({}), &json!({})), "ASTAROT/Toggle/TTS"), None);
        assert_eq!(Control::TargetLanguage("en-US".into()).to_json(), json!({ "action": "target_language", "language": "en-US" }));
    }

    #[test]
    fn a_button_is_pressed_by_a_true_bool_a_number_or_half_a_float() {
        assert_eq!(pressed(Some(&OscArg::Bool(true))), Some(true));
        assert_eq!(pressed(Some(&OscArg::Bool(false))), Some(false));
        assert_eq!(pressed(Some(&OscArg::Int(2))), Some(true));
        assert_eq!(pressed(Some(&OscArg::Int(0))), Some(false));
        assert_eq!(pressed(Some(&OscArg::Float(0.5))), Some(true));
        assert_eq!(pressed(Some(&OscArg::Float(0.25))), Some(false));
        assert_eq!(pressed(Some(&OscArg::String("1".into()))), None);
        assert_eq!(pressed(None), None);
    }
}
