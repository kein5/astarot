//! The avatar link (#382): avatar parameters between ASTAROT and the user's own avatar in VRChat,
//! over OSC. It is the experimental feature `avatar_parameters` (`EXPERIMENTAL_FEATURES`), off until
//! the user turns it on; each part has its own switch and each value its own parameter name
//! (`AVATAR_PARAMETERS`, [`crate::config::schema::AVATAR_PARAMETER_NAMES`]).
//!
//! A workflow with Avatar Link nodes also requires one enabled, confirmed node.
//! All nodes share the OSC adapter and its parameter state.
//!
//! - State (`state`): `speaking` is true while text to speech is heard; `translating` follows the
//!   translation switch; `rvc` is true while the voice changer runs.
//! - The proxy's badge (`proxy`, #1566): true while the talk AI's proxy conversation answers for
//!   the user ([`Core::talk_proxy_active`]), so that an avatar made to show it tells the people
//!   around that an AI answers. On by default (PR #1649, ★2 (a)); a proxy session works the same
//!   without it.
//! - Controls (`controls`): a toggle of the avatar's menu (a bool, int or float parameter) sets the
//!   translation, text to speech or single-line captions switch to its value, on or off, or, when
//!   it turns on, picks the language of the user or of the other person (the name's prefix, `/`
//!   and a BCP-47 tag). The main window does it (`/run/avatar_parameter_control`), through the
//!   same code as its own switch or language choice, so its checks and notices apply. An avatar
//!   that loads with a toggle on sets that switch, as a toggle does. An avatar change is told on
//!   the same route ([`avatar_change_notice`]), and the main window drops the old avatar's
//!   values that wait for their switches.
//!
//! What is sent: a value only when it changes, and every value again after an avatar change, as
//! VRChat sets a new avatar's parameters to their defaults, and after the OSC destination changes,
//! as the new one has none of them (the old one keeps what it last got). A part turned off, a renamed
//! parameter and the whole link turned off reset what they had sent (false) once, so the avatar
//! does not keep showing an old state. Receiving needs VRChat on the same PC and OSCQuery on, as mic
//! mute sync does; sending goes to the OSC destination.
//!
//! Nothing here logs text, names or values.

use super::Core;
use super::adapters::AVATAR_CHANGE;
use crate::config::{AvatarParameters, ExperimentalFeatures, keys};
use astarot_adapters::osc::{AVATAR_PARAMETERS, OscArg};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const ALIVE: &str = "ASTAROT/Alive";
const TTS: &str = "ASTAROT/TTS";

/// How often the link looks at the app's state while it is on.
const TICK: Duration = Duration::from_millis(100);
/// How often it looks while it is off, for the switch.
const IDLE_TICK: Duration = Duration::from_millis(500);

/// `AVATAR_PARAMETERS` as the link reads it, with whether the experimental feature is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSettings {
    /// The experimental feature `avatar_parameters` is on.
    pub enabled: bool,
    /// The parts and each part's parameter name.
    pub parameters: AvatarParameters,
}

/// The experimental feature's id (`EXPERIMENTAL_FEATURE_IDS`).
pub const FEATURE_ID: &str = "avatar_parameters";

impl LinkSettings {
    /// The link's settings: `parameters` (`AVATAR_PARAMETERS`), on while the user has turned the
    /// experimental feature on in `features` (`EXPERIMENTAL_FEATURES`).
    pub fn new(parameters: AvatarParameters, features: &ExperimentalFeatures) -> Self {
        Self { enabled: features.is_on(FEATURE_ID), parameters }
    }

    fn available(&self, name: &str) -> bool {
        !crate::config::schema::AVATAR_PARAMETER_NAMES.iter().any(|(part, _)| self.name(part) == Some(name))
    }

    fn name(&self, part: &str) -> Option<&str> {
        self.parameters.name(part)
    }
}

/// What the link sees of the app at a look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Observed {
    /// Text to speech is heard now.
    pub speaking: bool,
    pub translating: bool,
    pub rvc: bool,
    /// A proxy session of the talk AI answers for the user (#1566).
    pub proxy: bool,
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
    if settings.parameters.state {
        put("speaking", OscArg::Bool(observed.speaking));
        put("translating", OscArg::Bool(observed.translating));
        put("rvc", OscArg::Bool(observed.rvc));
    }
    if settings.parameters.proxy {
        put("proxy", OscArg::Bool(observed.proxy));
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

/// What a toggle of the avatar works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Translation,
    Tts,
    Captions,
    /// The user's own language, by BCP-47 tag.
    YourLanguage(String),
    /// The other person's language, by BCP-47 tag.
    TargetLanguage(String),
}

impl Control {
    /// What the main window is asked for when the toggle says `on`: a switch is set to it; a
    /// language is chosen when its toggle turns on, and nothing is asked when it turns off.
    pub fn request(&self, on: bool) -> Option<Value> {
        match self {
            Self::Translation => Some(json!({ "action": "toggle_translation", "on": on })),
            Self::Tts => Some(json!({ "action": "toggle_tts", "on": on })),
            Self::Captions => Some(json!({ "action": "toggle_captions", "on": on })),
            Self::YourLanguage(tag) => on.then(|| json!({ "action": "your_language", "language": tag })),
            Self::TargetLanguage(tag) => on.then(|| json!({ "action": "target_language", "language": tag })),
        }
    }
}

/// What the main window is told when the avatar changes, on the toggles' route: it drops every
/// toggle's value that waits for its switch, as the new avatar may have no such toggle. Nothing is
/// told while the controls do not work, as nothing waits there then.
pub fn avatar_change_notice(settings: &LinkSettings) -> Option<Value> {
    (settings.enabled && settings.parameters.controls).then(|| json!({ "action": "avatar_changed" }))
}

/// A BCP-47 tag as a language toggle carries it: letters, digits and `-`, at most 35 characters.
fn valid_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 35 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The control a parameter `name` (below `/avatar/parameters/`) is, for these settings.
pub fn control_for(settings: &LinkSettings, name: &str) -> Option<Control> {
    if !settings.enabled || !settings.parameters.controls {
        return None;
    }
    let is = |part: &str| settings.name(part) == Some(name);
    if is("toggle_translation") {
        return Some(Control::Translation);
    }
    if is("toggle_tts") {
        return Some(Control::Tts);
    }
    if is("toggle_captions") {
        return Some(Control::Captions);
    }
    let below = |part: &str| {
        settings.name(part).and_then(|prefix| name.strip_prefix(prefix)).and_then(|rest| rest.strip_prefix('/')).filter(|tag| valid_tag(tag))
    };
    if let Some(tag) = below("your_language") {
        return Some(Control::YourLanguage(tag.to_string()));
    }
    below("target_language").map(|tag| Control::TargetLanguage(tag.to_string()))
}

/// Whether a toggle is on: a bool as it is, a number when it is not 0 (an int) or at least one
/// half (a float). Anything else says nothing.
pub fn toggled(value: Option<&OscArg>) -> Option<bool> {
    match value? {
        OscArg::Bool(on) => Some(*on),
        OscArg::Int(value) => Some(*value != 0),
        OscArg::Float(value) => Some(*value >= 0.5),
        _ => None,
    }
}

/// A destination by its address and port. One address written two ways (`::1` and
/// `0:0:0:0:0:0:0:1`) is one destination, so setting it again keeps what was sent there.
fn destination_of(ip: String, port: Value) -> (String, Value) {
    let ip = ip.parse::<std::net::IpAddr>().map_or(ip, |address| address.to_string());
    (ip, port)
}

/// A boolean's transitions alternate. Count them instead of allocating a queue on
/// the audio thread, even if the OSC destination is temporarily unavailable.
#[derive(Default)]
struct Playback {
    playing: bool,
    pending: usize,
}

impl Playback {
    fn change(&mut self, playing: bool) {
        if self.playing != playing {
            self.playing = playing;
            self.pending += 1;
        }
    }

    fn next(&self) -> bool {
        if self.pending > 0 && self.pending % 2 == 0 { !self.playing } else { self.playing }
    }

    /// Advance only after the avatar has the requested value. A failed send
    /// leaves the oldest transition in place for the next tick.
    fn acknowledge(&mut self, sent: Option<&OscArg>) -> bool {
        if self.pending == 0 || sent != Some(&OscArg::Bool(self.next())) {
            return false;
        }
        self.pending -= 1;
        self.pending > 0
    }
}

/// What the link keeps between looks.
#[derive(Default)]
struct LinkState {
    /// No workflow restriction until a workflow with an explicit node is applied.
    blocked: bool,
    node: bool,
    heartbeat: Option<(Instant, i32)>,
    phrase: i32,
    tts: Playback,
    /// What the avatar was last sent, by parameter name.
    sent: HashMap<String, OscArg>,
    /// What the avatar's toggles last said, by parameter name, while the controls work.
    heard: HashMap<String, bool>,
    /// Text to speech became audible in the speech in progress.
    audible: bool,
    /// The OSC destination (`OSC_IP_ADDRESS`, `OSC_PORT`) the values in `sent` went to.
    destination: Option<(String, Value)>,
    /// How many avatar changes were heard: a send that was under way at one is not taken as sent
    /// to the new avatar.
    avatars: u64,
}

/// The link's thread and the right to stop it.
struct Watch {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: JoinHandle<()>,
}

pub(crate) struct AvatarLink {
    core: Weak<Core>,
    // Serialize a final reset with sends, without blocking the OSC receive thread.
    sending: Mutex<()>,
    state: Mutex<LinkState>,
    watch: Mutex<Option<Watch>>,
}

impl LinkState {
    fn beat(&mut self, now: Instant) -> i32 {
        let (last, value) = self.heartbeat.get_or_insert((now, 1));
        if now.duration_since(*last) >= Duration::from_secs(2) {
            *last = now;
            *value = *value % 255 + 1;
        }
        *value
    }

    fn select(&mut self, args: &[OscArg]) -> Option<i32> {
        let [OscArg::Int(slot @ 0..=32)] = args else { return None };
        if self.blocked || !self.node || self.phrase == *slot { return None; }
        self.phrase = *slot;
        (*slot != 0).then_some(*slot)
    }
}

impl AvatarLink {
    pub(super) fn new(core: &Arc<Core>) -> Self {
        Self {
            core: Arc::downgrade(core),
            sending: Mutex::new(()),
            state: Mutex::default(),
            watch: Mutex::default(),
        }
    }

    pub(crate) fn allow(&self, allowed: bool, node: bool) {
        let mut state = self.state();
        state.blocked = !allowed;
        state.node = node;
        state.tts.pending = 0;
        state.phrase = 0;
        if !allowed {
            state.heard.clear();
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, LinkState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Core {
    /// Whether the applied workflow and the experimental switch both allow avatar controls
    /// and state updates. The UI drops pending controls when this becomes false.
    pub fn avatar_link_enabled(&self) -> bool {
        self.adapters().is_some_and(|a| a.avatar.settings(self).enabled)
    }

    /// Text to speech became audible (the voice's first audio).
    pub(crate) fn avatar_speech_heard(&self, synthesized: bool) {
        if let Some(adapters) = self.adapters() {
            adapters.avatar.state().audible = true;
            adapters.avatar.playback(synthesized);
        }
    }

    pub(crate) fn avatar_speech_ended(&self) {
        if let Some(adapters) = self.adapters() {
            adapters.avatar.playback(false);
        }
    }

    pub(super) fn avatar_phrase(&self, slot: usize, epoch: u64) -> Option<String> {
        let link = &self.adapters()?.avatar;
        let settings = link.settings(self);
        if !settings.enabled || !settings.parameters.controls || !link.state().node { return None; }
        let project = self.active_project()?;
        let text = project.graph.avatar_phrases().get(slot.checked_sub(1)?)?.as_str()?;
        (epoch == self.delivery_epoch() && !text.trim().is_empty()).then(|| text.to_owned())
    }
}

impl AvatarLink {
    fn playback(&self, playing: bool) {
        self.state().tts.change(playing);
        if let Some(watch) = self.watch.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            watch.stop.1.notify_one();
        }
    }

    fn settings(&self, core: &Core) -> LinkSettings {
        let experimental = core.config().experimental();
        let mut settings = LinkSettings::new(experimental.avatar_parameters, &experimental.features);
        settings.enabled &= !self.state().blocked;
        settings
    }

    /// VRChat sent an avatar parameter, or changed the avatar (OSC's receive thread).
    pub(super) fn hear(&self, address: &str, args: &[OscArg]) {
        let Some(core) = self.core.upgrade() else { return };
        if address == AVATAR_CHANGE {
            {
                let mut state = self.state();
                // The new avatar starts at its defaults: everything is sent again, and each of its
                // toggles sets its switch as it loads.
                state.sent.clear();
                state.heard.clear();
                state.phrase = 0;
                state.tts.pending = 0;
                state.avatars += 1;
            }
            core.emit_core_plugin_event("vrchat.avatar_change", json!({}));
            // Told before the new avatar's toggles, which come after on this thread.
            if let Some(notice) = avatar_change_notice(&self.settings(&core)) {
                core.notify("avatar_parameter_control", notice);
            }
            return;
        }
        let Some(name) = address.strip_prefix(AVATAR_PARAMETERS) else { return };
        if name == "MuteSelf"
            && let Some(OscArg::Bool(muted)) = args.first()
        {
            core.emit_core_plugin_event("vrchat.mute_change", json!({ "muted": muted }));
        }
        let settings = self.settings(&core);
        if name == "ASTAROT/Phrase" && settings.enabled && settings.parameters.controls && settings.available(name) {
            let epoch = core.delivery_epoch();
            let selected = self.state().select(args);
            if let Some(slot) = selected {
                core.notify("avatar_parameter_control", json!({"action":"phrase", "slot":slot, "epoch":epoch}));
            }
        }
        let Some(control) = control_for(&settings, name) else { return };
        let Some(on) = toggled(args.first()) else { return };
        // A toggle that says again what it said (a float that moves within on or off) asks for
        // nothing more.
        {
            let mut state = self.state();
            if state.blocked || state.heard.insert(name.to_string(), on) == Some(on) {
                return;
            }
        }
        if let Some(request) = control.request(on) {
            core.notify("avatar_parameter_control", request);
        }
    }

    /// The OSC destination messages go to, as the settings name it.
    fn avatar_destination(core: &Core) -> (String, Value) {
        destination_of(core.config().read(keys::OSC_IP_ADDRESS), core.config().read_json(keys::OSC_PORT))
    }

    /// One look: what the avatar should have now, sent where it changed. What to send is decided
    /// under the state's lock and sent without it: a send waits while the OSC handler changes its
    /// destination, and that change waits for VRChat's receive thread, which may be waiting for
    /// this lock to hear a toggle (`hear`).
    /// Returns true when another playback transition is ready to send immediately.
    fn look(&self, core: &Core) -> bool {
        let _sending = self.sending.lock().unwrap_or_else(|e| e.into_inner());
        let settings = self.settings(core);
        let Some(adapters) = core.adapters() else { return false };
        let (active, rvc) = core.voice().map_or((false, false), |voice| (voice.speech_active(), voice.conversion_active()));
        let translating = core.config().read(keys::ENABLE_TRANSLATION);
        let proxy = core.talk_proxy_active();
        let destination = Self::avatar_destination(core);
        let (avatars, wanted, sends) = {
            let mut state = self.state();
            // A new destination has none of the values: every one goes again.
            if state.destination.as_ref() != Some(&destination) {
                state.sent.clear();
                if state.destination.is_some() { state.tts.pending = 0; }
                state.destination = Some(destination.clone());
            }
            if !active {
                state.audible = false;
            }
            // While the controls do not work, what the toggles said is forgotten: when they work
            // again, a toggle's next value sets its switch.
            if !settings.enabled || !settings.parameters.controls {
                state.heard.clear();
                state.phrase = 0;
            }
            let observed = Observed { speaking: active && state.audible, translating, rvc, proxy };
            let mut wanted = desired(&settings, observed);
            // Keep custom names from older workflows in control of their parameters.
            if state.node && settings.enabled && settings.available(ALIVE) {
                wanted.push((ALIVE.into(), OscArg::Int(state.beat(Instant::now()))));
            } else if state.heartbeat.take().is_some() {
                state.sent.remove(ALIVE);
            }
            if state.node && settings.enabled && settings.parameters.state && settings.available(TTS) {
                wanted.push((TTS.into(), OscArg::Bool(state.tts.next())));
            } else {
                state.tts.pending = 0;
            }
            let sends = plan(&state.sent, &wanted);
            (state.avatars, wanted, sends)
        };
        let delivered: Vec<(String, OscArg)> =
            sends.into_iter().filter(|(name, value)| adapters.send_avatar_parameter(name, value.clone())).collect();
        let mut state = self.state();
        // The avatar changed while sending: the next look sends everything to the new one. A new
        // destination is seen by the next look, which sends everything there. A send that failed
        // is not recorded, so the next look tries it again.
        if state.avatars != avatars {
            return false;
        }
        for (name, value) in delivered {
            if wanted.iter().any(|(wanted, _)| *wanted == name) {
                state.sent.insert(name, value);
            } else {
                state.sent.remove(&name);
            }
        }
        let LinkState { tts, sent, .. } = &mut *state;
        tts.acknowledge(sent.get(TTS))
    }

    /// Starts the link: it hears VRChat through the adapters and looks at the app's state. Once
    /// per run.
    pub(super) fn start(&self) {
        let core = self.core.clone();
        let mut watch = self.watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if watch.is_some() {
            return;
        }
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let stopping = Arc::clone(&stop);
        let thread = std::thread::Builder::new().name("avatar-parameters".into()).spawn(move || {
            loop {
                let Some(core) = core.upgrade() else { return };
                if *stopping.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) {
                    return;
                }
                let Some(adapters) = core.adapters() else { return };
                if adapters.avatar.look(&core) { continue; }
                let wait = if adapters.avatar.settings(&core).enabled { TICK } else { IDLE_TICK };
                drop(core);
                let stopped = stopping.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if *stopped { return; }
                let (stopped, _) = stopping.1.wait_timeout(stopped, wait).unwrap_or_else(|poisoned| poisoned.into_inner());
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
    pub(super) fn stop(&self, core: &Core) {
        let watch = self.watch.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(watch) = watch {
            *watch.stop.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
            watch.stop.1.notify_all();
            if watch.thread.thread().id() != std::thread::current().id() {
                let _ = watch.thread.join();
            }
        }
        self.pause(core, &|| true);
    }

    pub(super) fn pause(&self, core: &Core, current: &impl Fn() -> bool) {
        let _sending = self.sending.lock().unwrap_or_else(|e| e.into_inner());
        let Some(adapters) = core.adapters() else { return };
        let sent = {
            let mut state = self.state();
            if !current() { return; }
            state.blocked = true;
            state.node = false;
            state.tts.pending = 0;
            state.phrase = 0;
            if state.heartbeat.take().is_some() { state.sent.remove(ALIVE); }
            state.heard.clear();
            std::mem::take(&mut state.sent)
        };
        // Sent without the state's lock, as a look sends.
        for (name, value) in plan(&sent, &[]) {
            adapters.send_avatar_parameter(&name, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SettingValue;

    /// The link's settings from the two settings' values, as the core holds them.
    fn read(value: Value, features: Value) -> LinkSettings {
        LinkSettings::new(AvatarParameters::from_stored(&value), &ExperimentalFeatures::from_stored(&features))
    }

    fn on() -> LinkSettings {
        read(json!({}), json!({ "avatar_parameters": true }))
    }

    fn with(value: Value) -> LinkSettings {
        read(value, json!({ "avatar_parameters": true }))
    }

    #[test]
    fn one_address_written_two_ways_is_one_destination() {
        let port = json!(9000);
        assert_eq!(destination_of("::1".into(), port.clone()), destination_of("0:0:0:0:0:0:0:1".into(), port.clone()));
        assert_eq!(destination_of("127.0.0.1".into(), port.clone()).0, "127.0.0.1");
        assert_ne!(destination_of("127.0.0.1".into(), port.clone()), destination_of("127.0.0.2".into(), port.clone()));
        assert_ne!(destination_of("::1".into(), port.clone()), destination_of("::1".into(), json!(9001)));
        assert_eq!(destination_of("fe80::1%eth0".into(), port).0, "fe80::1%eth0", "a scope is kept as it was written");
    }

    #[test]
    fn playback_keeps_both_edges_of_short_speech_until_sent_in_order() {
        let mut playback = Playback::default();
        let mut sent = HashMap::from([(TTS.to_owned(), OscArg::Bool(false))]);
        // Both clips finish before the watcher runs. Repeated end callbacks are harmless.
        for value in [true, false, false, true, false] {
            playback.change(value);
        }
        assert!(!playback.acknowledge(sent.get(TTS)), "a failed start must be retried");
        for (index, expected) in [true, false, true, false].into_iter().enumerate() {
            let wanted = [(TTS.to_owned(), OscArg::Bool(playback.next()))];
            let sends = plan(&sent, &wanted);
            assert_eq!(sends, [(TTS.to_owned(), OscArg::Bool(expected))]);
            sent.extend(sends);
            assert_eq!(playback.acknowledge(sent.get(TTS)), index < 3);
        }
        assert!(!playback.next());
        assert_eq!(playback.pending, 0);
    }

    #[test]
    fn heartbeat_changes_every_two_seconds_and_stays_in_the_avatar_int_range() {
        let mut state = LinkState::default();
        let start = Instant::now();
        assert_eq!(state.beat(start), 1);
        assert_eq!(state.beat(start + Duration::from_millis(1999)), 1);
        for n in 1..=255 {
            assert_eq!(state.beat(start + Duration::from_secs(2 * n)), (n % 255 + 1) as i32);
        }
    }

    #[test]
    fn the_settings_read_their_defaults_and_names() {
        let settings = read(json!({}), json!({}));
        let parts = &settings.parameters;
        assert!(!settings.enabled && parts.state && parts.controls && parts.proxy, "the parts start on");
        assert_eq!(settings.name("speaking"), Some("ASTAROT/Speaking"));
        assert_eq!(settings.name("proxy"), Some("ASTAROT/Proxy"));
        assert_eq!(settings.name("glow"), None, "not a part");
        assert!(!read(json!({}), json!({ "avatar_parameters": "yes" })).enabled, "only a true turns it on");
        let renamed = with(json!({ "names": { "speaking": "Talking", "rvc": "" } }));
        assert_eq!(renamed.name("speaking"), Some("Talking"));
        assert_eq!(renamed.name("rvc"), None, "an empty name is that part off");
    }

    #[test]
    fn the_avatar_gets_what_the_switches_and_names_ask_for() {
        let seen = Observed { speaking: true, translating: true, rvc: false, proxy: true };
        assert_eq!(desired(&read(json!({}), json!({})), seen), Vec::new(), "off by default");
        assert_eq!(desired(&on(), seen), vec![
            ("ASTAROT/Speaking".to_string(), OscArg::Bool(true)),
            ("ASTAROT/Translating".to_string(), OscArg::Bool(true)),
            ("ASTAROT/RVC".to_string(), OscArg::Bool(false)),
            ("ASTAROT/Proxy".to_string(), OscArg::Bool(true)),
        ]);
        let renamed = with(json!({ "names": { "speaking": "", "rvc": "", "proxy": "Badge/AI" } }));
        assert_eq!(desired(&renamed, seen), vec![
            ("ASTAROT/Translating".to_string(), OscArg::Bool(true)),
            ("Badge/AI".to_string(), OscArg::Bool(true)),
        ]);
        let proxy = ("ASTAROT/Proxy".to_string(), OscArg::Bool(false));
        assert_eq!(desired(&with(json!({ "state": false })), Observed::default()), vec![proxy], "the state turned off");
        assert_eq!(desired(&with(json!({ "state": false, "proxy": false })), seen), Vec::new(), "the badge turned off too");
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
    fn a_toggle_is_a_switch_or_a_language_by_its_name() {
        let settings = on();
        assert_eq!(control_for(&settings, "ASTAROT/Toggle/Translation"), Some(Control::Translation));
        assert_eq!(control_for(&settings, "ASTAROT/Toggle/TTS"), Some(Control::Tts));
        assert_eq!(control_for(&settings, "ASTAROT/Toggle/Captions"), Some(Control::Captions));
        assert_eq!(control_for(&settings, "ASTAROT/Lang/Mine/ja-JP"), Some(Control::YourLanguage("ja-JP".into())));
        assert_eq!(control_for(&settings, "ASTAROT/Lang/Theirs/en-US"), Some(Control::TargetLanguage("en-US".into())));
        for other in ["ASTAROT/Lang/Mine", "ASTAROT/Lang/Mine/", "ASTAROT/Lang/MineX/ja", "ASTAROT/Lang/Mine/ja/JP", "MuteSelf", "ASTAROT/Speaking"] {
            assert_eq!(control_for(&settings, other), None, "{other}");
        }
        let off = with(json!({ "controls": false }));
        assert_eq!(control_for(&off, "ASTAROT/Toggle/TTS"), None);
        assert_eq!(control_for(&read(json!({}), json!({})), "ASTAROT/Toggle/TTS"), None);
    }

    #[test]
    fn a_switch_follows_its_toggle_and_a_language_is_chosen_when_its_toggle_turns_on() {
        assert_eq!(Control::Translation.request(true), Some(json!({ "action": "toggle_translation", "on": true })));
        assert_eq!(Control::Tts.request(false), Some(json!({ "action": "toggle_tts", "on": false })));
        assert_eq!(Control::Captions.request(false), Some(json!({ "action": "toggle_captions", "on": false })));
        assert_eq!(Control::YourLanguage("ja-JP".into()).request(true), Some(json!({ "action": "your_language", "language": "ja-JP" })));
        assert_eq!(Control::TargetLanguage("en-US".into()).request(true), Some(json!({ "action": "target_language", "language": "en-US" })));
        assert_eq!(Control::TargetLanguage("en-US".into()).request(false), None, "a language is not unchosen");
    }

    #[test]
    fn an_avatar_change_is_told_only_while_the_controls_work() {
        assert_eq!(avatar_change_notice(&on()), Some(json!({ "action": "avatar_changed" })));
        assert_eq!(avatar_change_notice(&with(json!({ "controls": false }))), None, "the controls off");
        assert_eq!(avatar_change_notice(&read(json!({}), json!({}))), None, "the link off");
    }

    #[test]
    fn a_toggle_is_on_by_a_true_bool_a_number_or_half_a_float() {
        assert_eq!(toggled(Some(&OscArg::Bool(true))), Some(true));
        assert_eq!(toggled(Some(&OscArg::Bool(false))), Some(false));
        assert_eq!(toggled(Some(&OscArg::Int(2))), Some(true));
        assert_eq!(toggled(Some(&OscArg::Int(0))), Some(false));
        assert_eq!(toggled(Some(&OscArg::Float(0.5))), Some(true));
        assert_eq!(toggled(Some(&OscArg::Float(0.25))), Some(false));
        assert_eq!(toggled(Some(&OscArg::String("1".into()))), None);
        assert_eq!(toggled(None), None);
    }
}
