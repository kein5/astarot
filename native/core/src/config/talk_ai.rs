//! The talk AI's settings: the checks of its names, texts and addresses, for a conversation with
//! the user (`TALK_AI_*`) and for a proxy conversation (`TALK_AI_PROXY_*`), and the proxy's
//! options as a Rust type ([`ProxyOptions`], #1477). `controller/talk_ai.rs` runs the
//! conversations these settings describe.

use super::typed::SettingValue;
use astarot_talk_ai::proxy::address::{MAX_NAMES, valid_name};
use astarot_talk_ai::proxy::prompt;
use serde_json::{Map, Value, json};

/// A model name as Gemini Live takes it (`models/` and a name of letters, digits and `.-_`), or
/// empty for none yet (#1504). It is the user's: the app ships no default (PR #1504, Decisions
/// needed 1).
pub(crate) fn valid_model(model: &str) -> bool {
    let name = model.strip_prefix("models/").unwrap_or(model);
    model.is_empty()
        || (name.len() <= 128
            && !name.is_empty()
            && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_')))
}

/// A voice by the service's name for it, or empty for the service's own (#1504).
pub(crate) fn valid_voice(voice: &str) -> bool {
    voice.len() <= 64 && voice.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// Short instructions for the AI, on a few lines (#1504).
pub(crate) const INSTRUCTIONS_MAX_CHARS: usize = 1000;
pub(crate) fn valid_instructions(text: &str) -> bool {
    text.chars().count() <= INSTRUCTIONS_MAX_CHARS && !text.chars().any(|c| c.is_control() && c != '\n')
}

/// The working folder path for Codex Talk AI (Issue #3038, ADR-043): empty when unset, or a
/// single-line local directory path up to 1024 chars without control characters or URI schemes.
pub(crate) const CODEX_WORKDIR_MAX_CHARS: usize = 1024;
pub(crate) fn valid_codex_working_dir(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    !path.contains("://")
        && path.chars().count() <= CODEX_WORKDIR_MAX_CHARS
        && !path.chars().any(char::is_control)
        && path.trim() == path
}

/// The longest path of the avatar's VRM file, in characters.
pub(crate) const AVATAR_MODEL_MAX_CHARS: usize = 1024;
/// The avatar's VRM file (#977): empty for none, or a path on the user's PC that ends in `.vrm`, on
/// one line. The file is read only by the avatar's window, when it opens; whether it exists then is
/// not checked here.
pub fn valid_avatar_model(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    let network = matches!(path.as_bytes(), [b'/' | b'\\', b'/' | b'\\', ..]);
    !network
        && !path.contains("://")
        && path.chars().count() <= AVATAR_MODEL_MAX_CHARS
        && !path.chars().any(char::is_control)
        && path.trim() == path
        && path.len() > 4
        && path.get(path.len() - 4..).is_some_and(|end| end.eq_ignore_ascii_case(".vrm"))
}

/// Validate a local endpoint without resolving names. The web transport repeats the LAN check
/// at connection time for plaintext connections.
pub(crate) fn valid_local_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let requires_ip = scheme == "wss";
    let scheme = match scheme {
        "ws" => "http",
        "wss" => "https",
        _ => return false,
    };
    let http = format!("{scheme}://{rest}");
    if rest.contains(['?', '#']) || crate::net_policy::validate_api_url(&http, false).is_err() {
        return false;
    }
    astarot_translation::http::Url::parse(&http).is_ok_and(|url| {
        crate::net_policy::is_local_host(&url.host)
            && (!requires_ip || url.host.parse::<std::net::IpAddr>().is_ok())
    })
}

// ------------------------------------------------------------------------------ the proxy conversation

/// `TALK_AI_PROXY_NAMES`: at most five call names, each [`valid_name`].
pub(crate) fn valid_proxy_names(value: &Value) -> bool {
    value.as_array().is_some_and(|names| {
        names.len() <= MAX_NAMES && names.iter().all(|name| name.as_str().is_some_and(valid_name))
    })
}

/// `TALK_AI_PROXY_MODEL`: a model as the service names it (`gpt-4.1-mini`, `qwen3:8b`,
/// `lmstudio-community/gemma-3`), or empty until the user names one. The app ships no default.
pub(crate) fn valid_proxy_model(model: &str) -> bool {
    model.len() <= 128
        && model.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b':' | b'/'))
}

/// `TALK_AI_PROXY_LOCAL_URL`: an OpenAI-compatible base on this PC or the LAN (`http` or
/// `https`), with no query, fragment or user part, checked without resolving names.
pub(crate) fn valid_proxy_local_url(url: &str) -> bool {
    if url.contains(['?', '#', '@']) || crate::net_policy::validate_api_url(url, false).is_err() {
        return false;
    }
    astarot_translation::http::Url::parse(url).is_ok_and(|parsed| crate::net_policy::is_local_host(&parsed.host))
}

/// `TALK_AI_PROXY_INSTRUCTIONS`: the user's note, the rule of the talk AI's instructions.
pub(crate) fn valid_proxy_note(note: &str) -> bool {
    prompt::valid_note(note)
}

/// The fields of `TALK_AI_PROXY_OPTIONS`, their defaults and their ranges.
const INT_OPTIONS: [(&str, i64, i64, i64); 4] =
    [("resume_seconds", 20, 5, 300), ("per_minute", 6, 1, 20), ("per_ten_minutes", 30, 1, 100), ("auto_stop_minutes", 60, 0, 480)];
const BOOL_OPTIONS: [(&str, bool); 2] = [("quiet_greeting", false), ("chatbox", false)];

/// The default of `TALK_AI_PROXY_OPTIONS`.
pub(crate) fn proxy_options_default() -> Value {
    let mut options = Map::new();
    for (name, default, ..) in INT_OPTIONS {
        options.insert(name.into(), json!(default));
    }
    for (name, default) in BOOL_OPTIONS {
        options.insert(name.into(), json!(default));
    }
    Value::Object(options)
}

/// `TALK_AI_PROXY_OPTIONS` with the fields `value` names changed in `current`: the return after a
/// step-in, the budget, the unattended limit (0 is off), the quiet greeting and the chatbox. A
/// field the core does not know, or a value out of its range, refuses the whole request; a saved
/// file keeps what it can read (`loading`).
pub(crate) fn proxy_options(value: &Value, current: &Value, loading: bool) -> Option<Value> {
    let value = value.as_object()?;
    let Value::Object(mut options) = proxy_options_default() else { unreachable!("an object") };
    for (name, kept) in current.as_object().into_iter().flatten() {
        if options.contains_key(name) {
            options.insert(name.clone(), kept.clone());
        }
    }
    for (name, given) in value {
        let fits = if let Some((_, _, low, high)) = INT_OPTIONS.iter().find(|(known, ..)| known == name) {
            given.as_i64().is_some_and(|v| (*low..=*high).contains(&v))
        } else if BOOL_OPTIONS.iter().any(|(known, _)| known == name) {
            given.is_boolean()
        } else {
            if loading {
                continue;
            }
            return None;
        };
        if fits {
            options.insert(name.clone(), given.clone());
        } else if !loading {
            return None;
        }
    }
    Some(Value::Object(options))
}

/// `TALK_AI_PROXY_OPTIONS` as its check ([`proxy_options`]) keeps it (#1477): the fields of
/// [`INT_OPTIONS`], then those of [`BOOL_OPTIONS`]. A missing or out-of-range number reads as its default,
/// and a switch is on only for a `true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProxyOptions {
    /// How long after the user's last step-in the proxy listens again, in seconds.
    pub resume_seconds: i64,
    /// The budget: the answers in a minute, and in ten minutes.
    pub per_minute: i64,
    pub per_ten_minutes: i64,
    /// How long a session stays open with no step-in, in minutes; 0 keeps it open.
    pub auto_stop_minutes: i64,
    /// The proxy answers a greeting from a lone speaker in a quiet room, without the user's name.
    pub quiet_greeting: bool,
    /// The answers also go to VRChat's chatbox, after `[AI Proxy]`.
    pub chatbox: bool,
}

impl ProxyOptions {
    /// How long after the user's last step-in the proxy listens again, in milliseconds.
    pub fn resume_after_ms(&self) -> u64 {
        self.resume_seconds as u64 * 1000
    }

    /// How long a session stays open with no step-in, in milliseconds; `None` keeps it open.
    pub fn unattended_ms(&self) -> Option<u64> {
        (self.auto_stop_minutes > 0).then(|| self.auto_stop_minutes as u64 * 60_000)
    }
}

impl SettingValue for ProxyOptions {
    fn from_stored(value: &Value) -> Self {
        let int = |name: &str| {
            let &(_, default, low, high) = INT_OPTIONS.iter().find(|(n, ..)| *n == name).expect("known proxy option");
            value[name].as_i64().filter(|v| (low..=high).contains(v)).unwrap_or(default)
        };
        Self {
            resume_seconds: int("resume_seconds"),
            per_minute: int("per_minute"),
            per_ten_minutes: int("per_ten_minutes"),
            auto_stop_minutes: int("auto_stop_minutes"),
            quiet_greeting: value["quiet_greeting"] == true,
            chatbox: value["chatbox"] == true,
        }
    }
    fn to_stored(&self) -> Value {
        json!({
            "resume_seconds": self.resume_seconds,
            "per_minute": self.per_minute,
            "per_ten_minutes": self.per_ten_minutes,
            "auto_stop_minutes": self.auto_stop_minutes,
            "quiet_greeting": self.quiet_greeting,
            "chatbox": self.chatbox,
        })
    }
    fn holds(value: &Value) -> bool {
        Self::from_stored(value).to_stored() == *value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_take_only_what_the_proxy_can_use() {
        assert!(valid_proxy_names(&json!([])));
        assert!(valid_proxy_names(&json!(["Mio", "みお", "Mio-chan", "みおちゃん", "K"])));
        assert!(!valid_proxy_names(&json!(["a", "b", "c", "d", "e", "f"])), "six names");
        assert!(!valid_proxy_names(&json!([""])));
        assert!(!valid_proxy_names(&json!(["ok", 3])));
        assert!(!valid_proxy_names(&json!("Mio")));
        for model in ["", "gpt-4.1-mini", "qwen3:8b", "lmstudio-community/gemma-3-12b"] {
            assert!(valid_proxy_model(model), "{model}");
        }
        for model in ["has space", "bad\"quote", &"a".repeat(129)] {
            assert!(!valid_proxy_model(model), "{model}");
        }
        for url in ["http://127.0.0.1:11434/v1", "http://localhost:1234/v1", "http://192.168.1.20:8080/v1", "https://10.0.0.2/v1"] {
            assert!(valid_proxy_local_url(url), "{url}");
        }
        for url in ["http://8.8.8.8/v1", "https://api.openai.com/v1", "http://127.0.0.1:11434/v1?key=x", "ws://127.0.0.1/v1", "http://user@127.0.0.1/v1", ""] {
            assert!(!valid_proxy_local_url(url), "{url}");
        }
    }

    #[test]
    fn the_options_change_one_field_at_a_time_within_their_ranges() {
        let current = proxy_options_default();
        assert_eq!(current["resume_seconds"], 20);
        assert_eq!(current["auto_stop_minutes"], 60);
        assert_eq!(current["chatbox"], false);
        let changed = proxy_options(&json!({ "auto_stop_minutes": 0, "quiet_greeting": true }), &current, false).unwrap();
        assert_eq!((changed["auto_stop_minutes"].clone(), changed["quiet_greeting"].clone(), changed["per_minute"].clone()), (json!(0), json!(true), json!(6)));
        for bad in [json!({ "per_minute": 0 }), json!({ "resume_seconds": 301 }), json!({ "chatbox": "yes" }), json!({ "unknown": 1 }), json!([])] {
            assert_eq!(proxy_options(&bad, &current, false), None, "{bad}");
        }
        // A saved file keeps what it can read.
        let loaded = proxy_options(&json!({ "per_minute": 99, "unknown": 1, "chatbox": true }), &current, true).unwrap();
        assert_eq!((loaded["per_minute"].clone(), loaded["chatbox"].clone()), (json!(6), json!(true)));
        assert!(loaded.get("unknown").is_none());
    }

    #[test]
    fn the_options_read_as_their_type_and_write_the_form_their_check_keeps() {
        let default = proxy_options_default();
        let options = ProxyOptions::from_stored(&default);
        assert_eq!(options, ProxyOptions { resume_seconds: 20, per_minute: 6, per_ten_minutes: 30, auto_stop_minutes: 60, quiet_greeting: false, chatbox: false });
        // The fields in the order of the check's form.
        assert_eq!(options.to_stored().to_string(), default.to_string());
        assert!(ProxyOptions::holds(&default));
        let changed = proxy_options(&json!({ "auto_stop_minutes": 0, "chatbox": true }), &default, false).unwrap();
        let read = ProxyOptions::from_stored(&changed);
        assert_eq!((read.auto_stop_minutes, read.chatbox, read.quiet_greeting), (0, true, false));
        assert_eq!(proxy_options(&read.to_stored(), &default, false), Some(read.to_stored()), "the check keeps the type's form");
        // A missing or out-of-range number reads as its default, and a switch is on only for a true.
        let part = ProxyOptions::from_stored(&json!({ "per_minute": 3, "chatbox": "true" }));
        assert_eq!((part.per_minute, part.per_ten_minutes, part.chatbox), (3, 30, false));
        assert!(!ProxyOptions::holds(&json!({ "per_minute": 3 })), "a part of the options");
        assert!(!ProxyOptions::holds(&json!([])));
    }

    #[test]
    fn stored_proxy_numbers_must_be_in_range() {
        for (name, default, low, high) in INT_OPTIONS {
            let mut stored = proxy_options_default();
            for number in [i64::MIN, -1, low - 1, low, high, high + 1, i64::MAX] {
                stored[name] = json!(number);
                let valid = (low..=high).contains(&number);
                assert_eq!(ProxyOptions::holds(&stored), valid, "{name} = {number}");
                let read = ProxyOptions::from_stored(&stored);
                assert_eq!(read.to_stored()[name], if valid { number } else { default });
            }
        }
    }

    #[test]
    fn the_session_gets_the_options_times_in_milliseconds() {
        let options = ProxyOptions::from_stored(&proxy_options_default());
        assert_eq!((options.resume_after_ms(), options.unattended_ms()), (20_000, Some(3_600_000)));
        let changed = ProxyOptions { resume_seconds: 45, auto_stop_minutes: 1, ..options };
        assert_eq!((changed.resume_after_ms(), changed.unattended_ms()), (45_000, Some(60_000)));
        assert_eq!(ProxyOptions { auto_stop_minutes: 0, ..options }.unattended_ms(), None, "0 keeps the session open");
    }

    #[test]
    fn talk_ai_direct_validators_check_lengths_characters_and_local_urls() {
        let s128 = "a".repeat(128);
        assert!(valid_model(""));
        assert!(valid_model("models/gemini-2.5_flash.1"));
        assert!(valid_model(&format!("models/{s128}")));
        assert!(!valid_model("models/"));
        assert!(!valid_model(&format!("models/{s128}a")));
        assert!(!valid_model("bad space"));

        let s64 = "z".repeat(64);
        assert!(valid_voice(""));
        assert!(valid_voice("Kore_1-2.3"));
        assert!(valid_voice(&s64));
        assert!(!valid_voice(&format!("{s64}z")));
        assert!(!valid_voice("bad voice"));

        let ok1000 = "あ".repeat(1000);
        assert!(valid_instructions("line1\nline2"));
        assert!(valid_instructions(&ok1000));
        assert!(!valid_instructions(&format!("{ok1000}あ")));
        assert!(!valid_instructions("a\rb"));
        assert!(!valid_instructions("a\u{007f}b"));

        let vrm1024 = format!("{}.vrm", "x".repeat(1020));
        assert!(valid_avatar_model(""));
        assert!(valid_avatar_model("a.vrm"));
        assert!(valid_avatar_model("C:\\models\\Mio.VRM"));
        assert!(valid_avatar_model(&vrm1024));
        assert!(!valid_avatar_model(&format!("x{vrm1024}")));
        assert!(!valid_avatar_model(".vrm"));
        assert!(!valid_avatar_model("a.glb"));
        assert!(!valid_avatar_model("//server/share/a.vrm"));
        assert!(!valid_avatar_model("\\\\server\\share\\a.vrm"));
        assert!(!valid_avatar_model("file:///a.vrm"));
        assert!(!valid_avatar_model(" a.vrm"));
        assert!(!valid_avatar_model("a\nb.vrm"));

        assert!(valid_local_url("ws://127.0.0.1:8080/v1"));
        assert!(valid_local_url("ws://localhost:8080/v1"));
        assert!(valid_local_url("ws://studio.local:8080/v1"));
        assert!(valid_local_url("wss://127.0.0.1:8443/v1"));
        assert!(valid_local_url("wss://[::1]:8443/v1"));
        assert!(!valid_local_url("wss://localhost:8443/v1"));
        assert!(!valid_local_url("wss://8.8.8.8:8443/v1"));
        assert!(!valid_local_url("ws://8.8.8.8:8080/v1"));
        assert!(!valid_local_url("http://127.0.0.1:8080/v1"));
        assert!(!valid_local_url("ws://127.0.0.1:8080/v1?foo=1"));
        assert!(!valid_local_url("ws://127.0.0.1:8080/v1#frag"));
        assert!(!valid_local_url("no-scheme"));
    }

    #[test]
    fn proxy_options_preserve_current_drop_stale_keys_and_reject_unknown_booleans() {
        assert!(valid_proxy_model(&"a".repeat(128)));
        assert!(!valid_proxy_local_url("http://127.0.0.1:11434/v1?foo=1"));

        let def = proxy_options_default();
        let non_default = proxy_options(&json!({"resume_seconds": 5}), &def, false).unwrap();
        let patched = proxy_options(&json!({"chatbox": true}), &non_default, false).unwrap();
        assert_eq!(patched["resume_seconds"], 5);
        assert_eq!(patched["chatbox"], true);

        let dirty_current = json!({"resume_seconds": 5, "stale": 1});
        let cleaned = proxy_options(&json!({}), &dirty_current, false).unwrap();
        assert!(cleaned.get("stale").is_none());
        assert_eq!(cleaned["resume_seconds"], 5);

        assert_eq!(proxy_options(&json!({"unknown": true}), &def, false), None);
    }
}
