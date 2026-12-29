//! The usage events: the switch, the notice and what is sent ([`controller.py`]:
//! `setEnableTelemetry`, `setDisableTelemetry`, `getTelemetryNotice`, `setTelemetryNotice`,
//! `getTelemetryPreview`; `astarot_ops::telemetry`).
//!
//! Nothing is sent before the user has answered the notice: turning the setting on is not
//! consent (SEC-07), and only the answer can start sending for the first time.
//! `ASTAROT_TELEMETRY=off` (or `VRCT_TELEMETRY=off`) turns it off for good and the notice is not
//! asked either.
//!
//! Every path that starts or stops sending (the switch, the notice's answer, the start-up and the
//! end of the run) writes the setting, reads whether sending is allowed and starts or stops it
//! under `Core::telemetry_lock`. Sending then runs exactly while the saved settings allow it: an
//! answer of "send" and the switch turned off at once cannot leave it running with the setting
//! off (RV-10 in `docs/spec/atomicity.md`). The end of the run waits under it for a start in
//! progress and then lets it go before it waits for sending to stop, so that an answer or the
//! switch that turns sending off then is written at once; nothing starts once the run is ending.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

use super::lock_order::OrderedGuard;
use super::routes::{Builder, OPEN};
use super::{Core, ok};
use crate::errors::UiErrorCode;
use crate::protocol::input::TelemetryAnswer;
use crate::protocol::Reply;
use serde_json::{Value, json};
use std::path::PathBuf;
use crate::config::keys;

/// The notice a user answers once before any usage event is sent. Raise it when what is sent
/// changes, so that everyone is told again (`TELEMETRY_NOTICE_VERSION`).
pub const NOTICE_VERSION: i64 = 1;

/// `ASTAROT_TELEMETRY=off` (any case, spaces around it ignored): the default of
/// [`super::OpsPorts::telemetry_forced_off`].
pub(crate) fn forced_off_by(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("off"))
}

/// Off when either name says so. The variable only ever turns sending off, so an old
/// `VRCT_TELEMETRY=off` still holds when `ASTAROT_TELEMETRY` is set to something else.
pub(crate) fn forced_off_with(lookup: impl Fn(&str) -> Option<String>) -> bool {
    astarot_app_identity::env::TELEMETRY.names().into_iter().any(|name| forced_off_by(lookup(name).as_deref()))
}

pub(crate) fn forced_off_from_environment() -> bool {
    forced_off_with(|name| std::env::var(name).ok())
}

impl Core {
    /// The lock under which sending starts and stops (see the module's notes). A panic under it
    /// leaves nothing half-done that the next holder must not see, so a poisoned lock is taken
    /// as it is.
    fn telemetry_guard(&self) -> OrderedGuard<'_, ()> {
        self.telemetry_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn telemetry_forced_off(&self) -> bool {
        (self.services().ops.telemetry_forced_off)()
    }

    fn telemetry_notice_answered(&self) -> bool {
        self.config().read_json(keys::TELEMETRY_NOTICE).as_i64().unwrap_or(0) >= NOTICE_VERSION
    }

    /// `_telemetryAllowed`: the setting is on, the notice answered, and not forced off.
    fn telemetry_allowed(&self) -> bool {
        !self.telemetry_forced_off() && self.config().read(keys::ENABLE_TELEMETRY) && self.telemetry_notice_answered()
    }

    /// `PATH_DATA/telemetry_state.json`: the daily record and what was sent.
    fn telemetry_state_path(&self) -> PathBuf {
        self.config().environment().data_dir.join("telemetry_state.json")
    }

    /// `model.telemetryInit(enabled=True, ...)`. Nothing starts once the run is ending: the end
    /// of the run stops sending after it let go of the lock ([`Core::stop_telemetry`]).
    fn telemetry_init(&self) {
        if self.shutdown_requested() {
            return;
        }
        let config = self.config();
        let path = self.telemetry_state_path();
        self.ops().telemetry.init(true, &config.read(keys::VERSION), Some(&path), &config.read(keys::UI_LANGUAGE));
    }

    /// The end of start-up: sending starts only when it is allowed ("Telemetry Init"). The
    /// error hook is registered either way, as Python registered it at import.
    pub(crate) fn start_telemetry(&self) {
        self.step("Telemetry Init");
        let _ = self.ops();
        let _sending = self.telemetry_guard();
        if self.telemetry_allowed() {
            self.telemetry_init();
        }
    }

    /// At shutdown, after the settings are saved (`model.telemetryShutdown`). Both callers, the
    /// end of the run and a start-up stopped partway, have asked the run to end first, so no
    /// start comes after the lock: it is taken only to wait for a start in progress. Stopping
    /// waits for what is being sent, up to five seconds, without it. An answer of "do not send"
    /// or the switch turned off meanwhile writes its setting at once rather than after that
    /// wait, which a host that ends the process may not give.
    pub(crate) fn stop_telemetry(&self) {
        if let Some(ops) = self.ops.get() {
            drop(self.telemetry_guard());
            ops.stop_reporting();
            ops.telemetry.shutdown();
        }
    }

    pub(crate) fn telemetry_notice(&self) -> Value {
        json!({
            "pending": !self.telemetry_forced_off() && !self.telemetry_notice_answered(),
            "enabled": self.config().read_json(keys::ENABLE_TELEMETRY),
        })
    }
}

impl Core {
    pub(crate) fn set_telemetry_enabled(&self, enabled: bool) -> Reply {
        if enabled {
            let _sending = self.telemetry_guard();
            let _ = self.config().write(keys::ENABLE_TELEMETRY, true);
            if self.telemetry_allowed() {
                self.telemetry_init();
            }
            ok(self.config().read_json(keys::ENABLE_TELEMETRY))
        } else {
            let _sending = self.telemetry_guard();
            let _ = self.config().write_json(keys::TELEMETRY_NOTICE, json!(NOTICE_VERSION));
            if self.config().read(keys::ENABLE_TELEMETRY) {
                let _ = self.config().write(keys::ENABLE_TELEMETRY, false);
            }
            self.ops().telemetry.shutdown();
            ok(self.config().read_json(keys::ENABLE_TELEMETRY))
        }
    }

    pub(crate) fn set_telemetry_notice(&self, answer: Option<TelemetryAnswer>) -> Reply {
        let Some(TelemetryAnswer { send }) = answer else {
            return Reply::status(400, json!({ "error_code": UiErrorCode::TelemetryNoticeInvalid.as_str() }));
        };
        let _sending = self.telemetry_guard();
        let config = self.config();
        let _ = config.write_json(keys::ENABLE_TELEMETRY, json!(send));
        let _ = config.write_json(keys::TELEMETRY_NOTICE, json!(NOTICE_VERSION));
        if self.telemetry_allowed() {
            self.telemetry_init();
        } else {
            self.ops().telemetry.shutdown();
        }
        ok(self.telemetry_notice())
    }

    pub(crate) fn telemetry_preview_reply(&self) -> Reply {
        let telemetry = &self.ops().telemetry;
        if telemetry.state().storage_path().is_none() {
            telemetry.state().set_storage_path(&self.telemetry_state_path());
        }
        let config = self.config();
        let preview = telemetry.preview(&config.read(keys::VERSION), &config.read(keys::UI_LANGUAGE));
        ok(serde_json::to_value(preview).expect("plain JSON converts"))
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    b.with("/set/enable/telemetry", OPEN, |core, _| {
        let _sending = core.telemetry_guard();
        let _ = core.config().write(keys::ENABLE_TELEMETRY, true);
        if core.telemetry_allowed() {
            core.telemetry_init();
        }
        ok(core.config().read_json(keys::ENABLE_TELEMETRY))
    });
    b.with("/set/disable/telemetry", OPEN, |core, _| {
        // Turning it off answers the notice too: an answer that sends nothing is safe from any
        // caller.
        let _sending = core.telemetry_guard();
        let _ = core.config().write_json(keys::TELEMETRY_NOTICE, json!(NOTICE_VERSION));
        if core.config().read(keys::ENABLE_TELEMETRY) {
            let _ = core.config().write(keys::ENABLE_TELEMETRY, false);
        }
        core.ops().telemetry.shutdown();
        ok(core.config().read_json(keys::ENABLE_TELEMETRY))
    });
    b.with("/get/data/telemetry_notice", OPEN, |core, _| ok(core.telemetry_notice()));
    b.command("/set/data/telemetry_notice", OPEN, |core, answer| {
        let Some(TelemetryAnswer { send }) = answer else { return Reply::status(400, json!({ "error_code": UiErrorCode::TelemetryNoticeInvalid.as_str() })) };
        let _sending = core.telemetry_guard();
        let config = core.config();
        let _ = config.write_json(keys::ENABLE_TELEMETRY, json!(send));
        let _ = config.write_json(keys::TELEMETRY_NOTICE, json!(NOTICE_VERSION));
        if core.telemetry_allowed() {
            core.telemetry_init();
        } else {
            core.ops().telemetry.shutdown();
        }
        ok(core.telemetry_notice())
    });
    b.with("/get/data/telemetry_preview", OPEN, |core, _| {
        // Answers while the notice is pending and while sending is off; asking sends nothing.
        let telemetry = &core.ops().telemetry;
        if telemetry.state().storage_path().is_none() {
            // Before the first send the record of what was sent has not been opened yet.
            telemetry.state().set_storage_path(&core.telemetry_state_path());
        }
        let config = core.config();
        let preview = telemetry.preview(&config.read(keys::VERSION), &config.read(keys::UI_LANGUAGE));
        ok(serde_json::to_value(preview).expect("plain JSON converts"))
    });
}

#[cfg(test)]
mod tests {
    use super::{NOTICE_VERSION, forced_off_by, forced_off_with};
    use crate::config::{Config, Environment, Platform, keys};
    use crate::controller::{Core, Services, routes};
    use crate::dispatch::{Output, Routes};
    use crate::log::Log;
    use crate::protocol::Reply;
    use astarot_ops::telemetry::Telemetry;
    use astarot_ops::telemetry::client::{INGEST_KEY, IngestClient};
    use serde_json::{Value, json};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    struct Silent;

    impl Output for Silent {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    /// A core that is made and never started, with its settings in `dir`. Its usage events go
    /// to a port where nothing listens, so a send that starts fails at once and nothing leaves
    /// the PC.
    fn core(dir: &std::path::Path) -> Arc<Core> {
        let env = Environment {
            version: "0.0.0".into(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.join("app"),
            data_dir: dir.join("data"),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        let services = Services::default().with(|s| {
            s.ops.telemetry = Arc::new(|| Telemetry::new(IngestClient::with("http://127.0.0.1:9/v1/events", INGEST_KEY, Duration::from_secs(1))));
            s.ops.telemetry_forced_off = Arc::new(|| false);
            s.ops.speech_binary = Arc::new(|_| Err("no speech.cpp in the tests".into()));
        });
        Core::new(config, Arc::new(Log::disabled()), Arc::new(Silent), services)
    }

    fn call(routes: &Routes, endpoint: &str, data: Value) -> Reply {
        (routes.get(endpoint).expect("routed").handler)(&data)
    }

    fn sending(core: &Core) -> bool {
        core.ops().telemetry.is_enabled()
    }

    /// Waits until `count` threads ask for the telemetry lock that the test holds. From then
    /// on, nothing they do under the lock can have happened yet, however slowly they started.
    /// `ended` says whether one of them has ended, which it must not before it asks.
    fn wait_until_asked(core: &Core, count: usize, ended: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.telemetry_lock.waiting() < count {
            assert!(!ended(), "a thread ended without asking for the telemetry lock");
            assert!(Instant::now() < deadline, "{count} threads did not ask for the telemetry lock within 10 s");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    // RV-10 (`docs/spec/atomicity.md`): an answer of "send" read that sending was allowed, the
    // switch was turned off before it started sending, and then it started: sending ran with
    // the setting off. Both now write, read and start or stop under the telemetry lock, so
    // whichever comes first, sending runs exactly when the saved settings allow it.
    #[test]
    fn an_answer_and_the_switch_turned_off_at_once_leave_sending_as_the_settings_say() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let routes = Arc::new(routes(&core));
        assert!(!core.telemetry_notice_answered());

        let guard = core.telemetry_lock.lock().unwrap();
        let answer = std::thread::spawn({
            let routes = Arc::clone(&routes);
            move || call(&routes, "/set/data/telemetry_notice", json!({ "send": true }))
        });
        wait_until_asked(&core, 1, || answer.is_finished());
        let off = std::thread::spawn({
            let routes = Arc::clone(&routes);
            move || call(&routes, "/set/disable/telemetry", Value::Null)
        });
        wait_until_asked(&core, 2, || answer.is_finished() || off.is_finished());
        // Neither has written anything yet: the writes are under the lock too.
        assert!(!core.telemetry_notice_answered());
        assert!(!sending(&core));
        drop(guard);
        assert_eq!(answer.join().unwrap().status, 200);
        assert_eq!(off.join().unwrap().status, 200);

        assert!(core.telemetry_notice_answered());
        assert_eq!(sending(&core), core.telemetry_allowed(), "sending runs exactly when the settings allow it");
        core.stop_telemetry();
    }

    // The start-up's start and the switch turned off at once: the same as above.
    #[test]
    fn the_start_up_and_the_switch_turned_off_at_once_leave_sending_as_the_settings_say() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let routes = Arc::new(routes(&core));
        core.config().store_json(keys::TELEMETRY_NOTICE, json!(NOTICE_VERSION));
        core.config().store_json(keys::ENABLE_TELEMETRY, json!(true));
        assert!(core.telemetry_allowed());

        let guard = core.telemetry_lock.lock().unwrap();
        let start = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.start_telemetry()
        });
        wait_until_asked(&core, 1, || start.is_finished());
        let off = std::thread::spawn({
            let routes = Arc::clone(&routes);
            move || call(&routes, "/set/disable/telemetry", Value::Null)
        });
        wait_until_asked(&core, 2, || start.is_finished() || off.is_finished());
        assert!(core.config().read(keys::ENABLE_TELEMETRY), "the switch has not been turned off yet");
        drop(guard);
        start.join().unwrap();
        assert_eq!(off.join().unwrap().status, 200);

        assert!(!core.config().read(keys::ENABLE_TELEMETRY));
        assert!(!sending(&core), "turned off, whether before or after the start-up's start");
        core.stop_telemetry();
    }

    // Once the run is ending, nothing starts sending: the end of the run stops it without the
    // lock, so a start after that would run on.
    #[test]
    fn nothing_starts_sending_once_the_run_is_ending() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let routes = routes(&core);
        core.request_shutdown();
        assert_eq!(call(&routes, "/set/data/telemetry_notice", json!({ "send": true })).status, 200);
        assert!(core.config().read(keys::ENABLE_TELEMETRY), "the answer is kept");
        assert!(!sending(&core), "the answer");
        assert_eq!(call(&routes, "/set/enable/telemetry", Value::Null).status, 200);
        assert!(!sending(&core), "the switch");
        core.start_telemetry();
        assert!(!sending(&core), "the start-up");
    }

    // The end of the run waits for a start in progress and stops what it started.
    #[test]
    fn the_end_of_the_run_stops_sending_after_a_start_in_progress() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let routes = routes(&core);
        assert_eq!(call(&routes, "/set/data/telemetry_notice", json!({ "send": true })).status, 200);
        assert!(sending(&core));

        let guard = core.telemetry_lock.lock().unwrap();
        let stop = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.stop_telemetry()
        });
        wait_until_asked(&core, 1, || stop.is_finished());
        assert!(sending(&core), "the end of the run waits for the lock before it stops sending");
        drop(guard);
        stop.join().unwrap();
        assert!(!sending(&core));
    }

    #[test]
    fn only_off_forces_it_off() {
        for (value, forced) in [(Some("off"), true), (Some(" OFF "), true), (Some(""), false), (Some("on"), false), (Some("0"), false), (None, false)] {
            assert_eq!(forced_off_by(value), forced, "{value:?}");
        }
    }

    #[test]
    fn either_name_turns_it_off() {
        let set = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
        };
        assert!(!forced_off_with(set(&[])));
        assert!(forced_off_with(set(&[("ASTAROT_TELEMETRY", "off")])));
        assert!(forced_off_with(set(&[("VRCT_TELEMETRY", "off")])));
        assert!(forced_off_with(set(&[("ASTAROT_TELEMETRY", ""), ("VRCT_TELEMETRY", "OFF")])));
        assert!(forced_off_with(set(&[("ASTAROT_TELEMETRY", "on"), ("VRCT_TELEMETRY", "off")])));
        assert!(!forced_off_with(set(&[("ASTAROT_TELEMETRY", "on"), ("VRCT_TELEMETRY", "0")])));
    }
}
