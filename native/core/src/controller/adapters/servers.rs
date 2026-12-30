//! The WebSocket server and the OBS browser source (`setWebSocketHost`, `setWebSocketPort`,
//! `setWebSocketTls`, `setEnableObsBrowserSource`, ... in [`controller.py`], and
//! `startWebSocketServer` and `startObsBrowserSourceServer` in [`model.py`]).
//!
//! - Both servers listen on `WEBSOCKET_HOST`. A loopback IPv4 address needs nothing more; any
//!   other needs the user's certificate, without which nothing listens there.
//! - The OBS page gets its messages through the WebSocket server, so turning OBS on starts the
//!   WebSocket server too, and turning the WebSocket server off turns OBS off.
//! - A setting changes only once the servers listen on the new value. When they cannot, they
//!   are started again on the saved one; when even that fails they are shown as off.
//! - An error answer carries the saved value as `data`, for the UI to roll back to.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py
//! [`model.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py

use super::Adapters;
use crate::config::schema::is_valid_websocket_host_str;
use crate::controller::routes::{Builder, OPEN, WAIT};
use crate::protocol::input::Trimmed;
use crate::protocol::input::controls::{ObsNumericInput, PortNumber, WebSocketHostInput};
use crate::controller::{error, ok};
use crate::errors::{ErrorReply, UiErrorCode};
use crate::protocol::Reply;
use serde_json::{Value, json};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use astarot_adapters::obs::settings::{NumericSetting, parse_numeric_setting};
use astarot_adapters::obs::{ObsBrowserSourceServer, ObsPageSettings};
use astarot_adapters::tls;
use astarot_adapters::websocket::WebSocketServer;
use crate::config::{Setting, keys};

/// How long a WebSocket start may take before it is given up (`_WEBSOCKET_START_TIMEOUT`).
const WEBSOCKET_START_TIMEOUT: Duration = Duration::from_secs(6);

/// The OBS server with the address it was asked to listen on.
pub(crate) struct ObsSlot {
    host: String,
    port: u16,
    server: Arc<ObsBrowserSourceServer>,
}

/// What the start-up tells the UI after `initialization_complete`.
#[derive(Default)]
pub(crate) struct StartupNotices {
    obs_error: Option<UiErrorCode>,
    host_reset: bool,
}

/// The OBS numeric settings: endpoint, key, error code and the message of the error.
const NUMERIC: [(&str, Setting<i64>, NumericSetting, UiErrorCode, &str); 5] = [
    (
        "max_messages",
        keys::OBS_BROWSER_SOURCE_MAX_MESSAGES,
        NumericSetting::MaxMessages,
        UiErrorCode::ObsBrowserSourceMaxMessagesInvalid,
        "Enter a whole number from 1 to 50",
    ),
    (
        "display_duration",
        keys::OBS_BROWSER_SOURCE_DISPLAY_DURATION,
        NumericSetting::DisplayDuration,
        UiErrorCode::ObsBrowserSourceDisplayDurationInvalid,
        "Enter a whole number from 1 to 120",
    ),
    (
        "fadeout_duration",
        keys::OBS_BROWSER_SOURCE_FADEOUT_DURATION,
        NumericSetting::FadeoutDuration,
        UiErrorCode::ObsBrowserSourceFadeoutDurationInvalid,
        "Enter a whole number from 0 to 120",
    ),
    (
        "font_size",
        keys::OBS_BROWSER_SOURCE_FONT_SIZE,
        NumericSetting::FontSize,
        UiErrorCode::ObsBrowserSourceFontSizeInvalid,
        "Enter a whole number from 10 to 200",
    ),
    (
        "font_outline_thickness",
        keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS,
        NumericSetting::FontOutlineThickness,
        UiErrorCode::ObsBrowserSourceFontOutlineThicknessInvalid,
        "Enter a whole number from 0 to 20",
    ),
];

pub(super) fn add(b: &mut Builder<'_>) {
    use super::osc::with;
    // What starts or stops a server waits for start-up to end: start-up starts the servers with
    // the settings it read without the servers' lock key, so a change meanwhile was lost (RV-14
    // in `docs/spec/atomicity.md`, #2056).
    b.command("/set/data/websocket_host", WAIT, |core, host| with(core, |a| a.set_websocket_host(host)));
    b.command("/set/data/websocket_port", WAIT, |core, port| with(core, |a| a.set_websocket_port(port)));
    b.with("/run/regenerate_websocket_auth_token", WAIT, |core, _| with(core, |a| a.regenerate_token()));
    b.command("/set/data/websocket_tls", WAIT, |core, files| with(core, |a| a.set_websocket_tls(files)));
    b.with("/set/enable/websocket_server", WAIT, |core, _| with(core, |a| a.enable_websocket_server()));
    b.with("/set/disable/websocket_server", WAIT, |core, _| with(core, |a| a.disable_websocket_server()));
    b.with("/set/enable/obs_browser_source", WAIT, |core, _| with(core, |a| a.enable_obs()));
    b.with("/set/disable/obs_browser_source", WAIT, |core, _| with(core, |a| a.disable_obs()));
    b.command("/set/data/obs_browser_source_port", WAIT, |core, port| with(core, |a| a.set_obs_port(port)));
    for (name, key, setting, code, message) in NUMERIC {
        b.command(&format!("/set/data/obs_browser_source_{name}"), OPEN, move |core, number| {
            with(core, |a| a.set_obs_number(key, setting, code, message, number))
        });
    }
    b.command("/set/data/obs_browser_source_font_color", OPEN, |core, color: Trimmed| {
        with(core, |a| a.set_obs_color(keys::OBS_BROWSER_SOURCE_FONT_COLOR, UiErrorCode::ObsBrowserSourceFontColorInvalid, &color))
    });
    b.command("/set/data/obs_browser_source_font_outline_color", OPEN, |core, color: Trimmed| {
        with(core, |a| {
            a.set_obs_color(keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR, UiErrorCode::ObsBrowserSourceFontOutlineColorInvalid, &color)
        })
    });
}

/// `isAvailableWebSocketServer`: a valid address and port that can be bound right now.
fn available(host: &str, port: u16) -> bool {
    if !is_valid_websocket_host_str(host) || port == 0 {
        return false;
    }
    TcpListener::bind((host, port)).is_ok()
}

/// `^#[0-9a-fA-F]{6}$` after `str(data).strip()`.
fn hex_color(Trimmed(color): &Trimmed) -> Option<String> {
    let valid = color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| color.to_ascii_uppercase())
}

impl Adapters {
    fn host(&self) -> String {
        self.config.read(keys::WEBSOCKET_HOST)
    }

    fn tls_files(&self) -> (String, String) {
        (self.config.read(keys::WEBSOCKET_TLS_CERT_FILE), self.config.read(keys::WEBSOCKET_TLS_KEY_FILE))
    }

    fn tls_files_value(&self) -> Value {
        let (cert_file, key_file) = self.tls_files();
        json!({ "cert_file": cert_file, "key_file": key_file })
    }

    /// `_tlsReadyFor`: loopback, or a certificate that loads.
    fn tls_ready_for(&self, host: &str) -> bool {
        let (cert, key) = self.tls_files();
        tls::listener_config(host, &cert, &key).is_ok()
    }

    // ---------------------------------------------------------------- the servers

    /// `startWebSocketServer`: true only once this attempt listens; a failed attempt is reaped.
    fn start_websocket(&self, host: &str, port: u16, files: Option<&(String, String)>) -> bool {
        let (cert, key) = files.cloned().unwrap_or_else(|| self.tls_files());
        let Ok(config) = tls::listener_config(host, &cert, &key) else {
            self.step("Network listener refused: no usable TLS certificate for a non-loopback address");
            return false;
        };
        if port == 0 {
            return false;
        }
        let (server, run) = {
            let mut slot = self.websocket.lock().unwrap();
            if self.servers_closed.load(Ordering::SeqCst) {
                self.step("WebSocket server not started: the core has stopped");
                return false;
            }
            let server = match slot.as_ref() {
                Some(server) if !server.is_stopped() => Arc::clone(server),
                _ => {
                    let token = self.config.read(keys::WEBSOCKET_AUTH_TOKEN);
                    // No message handler: the app only pushes, and what clients send is dropped
                    // within the incoming limits.
                    let server = Arc::new(WebSocketServer::new(host, port, Some(token), config));
                    server.set_obs_port(self.config.read(keys::OBS_BROWSER_SOURCE_PORT) as u16);
                    *slot = Some(Arc::clone(&server));
                    server
                }
            };
            match server.begin_start(WEBSOCKET_START_TIMEOUT) {
                Ok(run) => (server, run),
                Err(_) => return false,
            }
        };
        if server.wait_started(&run).is_err() {
            self.step("WebSocket server could not start");
            let mut slot = self.websocket.lock().unwrap();
            if slot.as_ref().is_some_and(|current| Arc::ptr_eq(current, &server) && current.is_stopped()) {
                *slot = None;
            }
            return false;
        }
        let slot = self.websocket.lock().unwrap();
        slot.as_ref().is_some_and(|current| Arc::ptr_eq(current, &server)) && server.is_running()
    }

    /// `stopWebSocketServer`: also cancels a start still binding.
    pub(super) fn stop_websocket(&self) {
        self.stop_websocket_if(&|| true);
    }

    pub(super) fn stop_websocket_if(&self, current: &impl Fn() -> bool) {
        let mut slot = self.websocket.lock().unwrap();
        if !current() { return; }
        let Some(server) = slot.as_ref() else { return };
        server.stop();
        if server.is_stopped() {
            *slot = None;
        } else {
            // Keep it so that nothing else binds while it lets go; a later start retries.
            self.step("WebSocket server thread did not terminate properly");
        }
    }

    pub(crate) fn websocket_alive(&self) -> bool {
        self.websocket.lock().unwrap().as_ref().is_some_and(|server| server.is_running())
    }

    /// Sends a message to every WebSocket client (`websocketSendMessage`): `None` when the
    /// server is not running, `Err` when the message was refused (too large, queue full).
    pub(crate) fn websocket_send(&self, message: &str) -> Option<Result<(), astarot_adapters::websocket::SendError>> {
        let server = self.websocket.lock().unwrap().clone().filter(|server| server.is_running())?;
        Some(server.send(message))
    }

    pub(crate) fn obs_send(&self, message: &str) -> Result<(), astarot_adapters::websocket::SendError> {
        if let Some(server) = self.websocket.lock().unwrap().as_ref() {
            server.send_obs(message)?;
        }
        Ok(())
    }

    /// `startObsBrowserSourceServer`: true only when OBS listens on the requested address.
    fn start_obs(&self, host: &str, port: u16, files: Option<&(String, String)>) -> bool {
        let (cert, key) = files.cloned().unwrap_or_else(|| self.tls_files());
        let Ok(config) = tls::listener_config(host, &cert, &key) else {
            self.step("Network listener refused: no usable TLS certificate for a non-loopback address");
            return false;
        };
        if port == 0 {
            return false;
        }
        if let Some(server) = self.websocket.lock().unwrap().as_ref() {
            server.set_obs_port(port);
        }
        let mut slot = self.obs.lock().unwrap();
        if self.servers_closed.load(Ordering::SeqCst) {
            self.step("OBS browser source server not started: the core has stopped");
            return false;
        }
        if slot.as_ref().is_some_and(|obs| obs.server.is_running() && obs.host == host && obs.port == port) {
            return true;
        }
        self.stop_obs_locked(&mut slot);
        if slot.is_some() {
            // The previous server still owns its workers.
            return false;
        }
        let token = self.config.read(keys::WEBSOCKET_AUTH_TOKEN);
        let settings = Arc::clone(&self.config);
        let server = Arc::new(ObsBrowserSourceServer::new(host, port, &token, config, move || page_settings(&settings)));
        *slot = Some(ObsSlot { host: host.to_string(), port, server: Arc::clone(&server) });
        match server.start() {
            Ok(()) => server.is_running(),
            Err(_) => {
                self.step("OBS browser source server could not listen");
                self.stop_obs_locked(&mut slot);
                false
            }
        }
    }

    pub(super) fn stop_obs(&self) {
        self.stop_obs_if(&|| true);
    }

    pub(super) fn stop_obs_if(&self, current: &impl Fn() -> bool) {
        let mut slot = self.obs.lock().unwrap();
        if !current() { return; }
        self.stop_obs_locked(&mut slot);
    }

    fn stop_obs_locked(&self, slot: &mut Option<ObsSlot>) {
        let Some(obs) = slot.as_ref() else { return };
        obs.server.stop();
        if obs.server.is_stopped() {
            *slot = None;
        }
    }

    fn obs_alive(&self) -> bool {
        self.obs.lock().unwrap().as_ref().is_some_and(|obs| obs.server.is_running())
    }

    /// Saves a server's switch as off after its start failed, unless the core has stopped: a start
    /// the stop refused says nothing of the address, and the switch stays as saved for the next
    /// start (#2056).
    fn save_off_after_a_failed_start(&self, key: Setting<bool>) {
        if !self.servers_closed.load(Ordering::SeqCst) {
            let _ = self.config.write(key, false);
        }
    }

    /// `_restoreWebSocketServer`: back on the saved address, or shown as off (with OBS) when
    /// another program took it in the meantime.
    fn restore_websocket(&self, restore_obs: bool) {
        if self.start_websocket(&self.host(), self.configured_port(keys::WEBSOCKET_PORT), None) {
            if restore_obs {
                self.restore_obs();
            }
            return;
        }
        self.step("WebSocket server could not be restored on its previous address");
        if self.config.read(keys::OBS_BROWSER_SOURCE) {
            self.save_off_after_a_failed_start(keys::OBS_BROWSER_SOURCE);
            self.stop_obs();
        }
        self.save_off_after_a_failed_start(keys::WEBSOCKET_SERVER);
    }

    /// `_restoreObsBrowserSourceServer`.
    fn restore_obs(&self) {
        if !self.start_obs(&self.host(), self.configured_port(keys::OBS_BROWSER_SOURCE_PORT), None) {
            self.stop_obs();
            self.save_off_after_a_failed_start(keys::OBS_BROWSER_SOURCE);
        }
    }

    // ---------------------------------------------------------------- start-up

    /// The WebSocket and OBS part of `Controller.init`.
    pub(super) fn start_servers(&self) {
        let mut notices = StartupNotices::default();
        // `_resetWebSocketHostWithoutTls`: a host beyond this PC without a usable certificate
        // goes back to this PC; the UI is told after the start.
        if !self.tls_ready_for(&self.host()) {
            let _ = self.config.write_json(keys::WEBSOCKET_HOST, json!("127.0.0.1"));
            self.step("WebSocket host moved back to 127.0.0.1: listening beyond this PC needs a TLS certificate");
            notices.host_reset = true;
        }
        // The OBS page receives its messages through the WebSocket server.
        if self.config.read(keys::OBS_BROWSER_SOURCE) && !self.config.read(keys::WEBSOCKET_SERVER) {
            let _ = self.config.write(keys::WEBSOCKET_SERVER, true);
        }
        let host = self.host();
        if self.config.read(keys::WEBSOCKET_SERVER) {
            let port = self.configured_port(keys::WEBSOCKET_PORT);
            if !(available(&host, port) && self.start_websocket(&host, port, None)) {
                self.save_off_after_a_failed_start(keys::WEBSOCKET_SERVER);
                self.stop_websocket();
                self.step("WebSocket server host or port is not available");
            }
        }
        self.step("Init OBS Browser Source Server");
        if self.config.read(keys::OBS_BROWSER_SOURCE) {
            if !self.config.read(keys::WEBSOCKET_SERVER) {
                let _ = self.config.write(keys::OBS_BROWSER_SOURCE, false);
                self.stop_obs();
                self.step("OBS Browser Source requires WebSocket Server");
            } else {
                let port = self.configured_port(keys::OBS_BROWSER_SOURCE_PORT);
                if !available(&host, port) {
                    notices.obs_error = Some(UiErrorCode::ObsBrowserSourcePortUnavailable);
                } else if !self.start_obs(&host, port, None) {
                    notices.obs_error = Some(UiErrorCode::ObsBrowserSourceServerUnavailable);
                }
                if notices.obs_error.is_some() {
                    self.save_off_after_a_failed_start(keys::OBS_BROWSER_SOURCE);
                    self.stop_obs();
                    self.step("OBS Browser Source server could not start");
                }
            }
        }
        *self.startup.lock().unwrap() = notices;
    }

    pub(super) fn notify_startup(&self) {
        let notices = std::mem::take(&mut *self.startup.lock().unwrap());
        if let Some(code) = notices.obs_error {
            self.run(400, "/set/enable/obs_browser_source", ErrorReply::new(code, json!(false)).into_body());
        }
        if notices.host_reset {
            let body = ErrorReply::new(UiErrorCode::WebsocketHostResetWithoutTls, self.config.read_json(keys::WEBSOCKET_HOST)).into_body();
            self.run(400, "/set/data/websocket_host", body);
        }
    }

    // ---------------------------------------------------------------- WebSocket endpoints

    pub(crate) fn set_websocket_host(&self, host: Option<WebSocketHostInput>) -> Reply {
        let current = || self.config.read_json(keys::WEBSOCKET_HOST);
        // 0.0.0.0 would listen on every interface, a LAN the user may not know of included.
        let Some(WebSocketHostInput(host)) = host else {
            return error(UiErrorCode::ValidationInvalidIp, current());
        };
        if !self.tls_ready_for(&host) {
            // Beyond this PC only over TLS: the certificate comes first.
            return error(UiErrorCode::WebsocketHostNeedsTls, current());
        }
        if !self.websocket_alive() {
            // Also cancels a start still binding the previous address.
            self.stop_websocket();
            let _ = self.config.write_json(keys::WEBSOCKET_HOST, json!(host));
            return ok(current());
        }
        if host == self.host() {
            return ok(current());
        }
        let port = self.configured_port(keys::WEBSOCKET_PORT);
        if !available(&host, port) {
            return error(UiErrorCode::WebsocketHostInvalid, current());
        }
        self.stop_websocket();
        if !self.start_websocket(&host, port, None) {
            self.restore_websocket(false);
            return error(UiErrorCode::WebsocketHostInvalid, current());
        }
        // The OBS page must be served from the host the WebSocket server now listens on.
        if self.config.read(keys::OBS_BROWSER_SOURCE) {
            self.stop_obs();
            if !self.start_obs(&host, self.configured_port(keys::OBS_BROWSER_SOURCE_PORT), None) {
                self.stop_obs();
                self.stop_websocket();
                self.restore_websocket(true);
                return error(UiErrorCode::ObsBrowserSourceHostUnavailable, current());
            }
        }
        // Saved only once both listen; the rollback above used the saved address.
        let _ = self.config.write_json(keys::WEBSOCKET_HOST, json!(host));
        ok(current())
    }

    pub(crate) fn set_websocket_port(&self, port: Option<PortNumber>) -> Reply {
        let current = || self.config.read_json(keys::WEBSOCKET_PORT);
        let Some(PortNumber(port)) = port else {
            return error(UiErrorCode::WebsocketPortInvalid, current());
        };
        if !self.websocket_alive() {
            self.stop_websocket();
            let _ = self.config.write(keys::WEBSOCKET_PORT, i64::from(port));
            return ok(current());
        }
        if i64::from(port) == self.config.read(keys::WEBSOCKET_PORT) {
            return ok(current());
        }
        let host = self.host();
        if !available(&host, port) {
            return error(UiErrorCode::WebsocketPortUnavailable, current());
        }
        self.stop_websocket();
        if !self.start_websocket(&host, port, None) {
            self.restore_websocket(false);
            return error(UiErrorCode::WebsocketPortUnavailable, current());
        }
        let _ = self.config.write(keys::WEBSOCKET_PORT, i64::from(port));
        ok(current())
    }

    /// A new token: a leaked URL stops working at once. Connections made with the old token are
    /// closed and the OBS page refuses it. The answer is masked in the log.
    pub(crate) fn regenerate_token(&self) -> Reply {
        let token = crate::config::new_token();
        let _ = self.config.write_json(keys::WEBSOCKET_AUTH_TOKEN, json!(token));
        if let Some(server) = self.websocket.lock().unwrap().as_ref() {
            let _ = server.set_token(&token);
        }
        if let Some(obs) = self.obs.lock().unwrap().as_ref() {
            let _ = obs.server.set_token(&token);
        }
        self.step("WebSocket token replaced; connections with the old token were closed");
        ok(self.config.read_json(keys::WEBSOCKET_AUTH_TOKEN))
    }

    /// `setWebSocketTls`: `{"cert_file", "key_file"}`, saved only when the pair loads. Both empty
    /// clears them, except while the host is beyond this PC. Servers already listening there
    /// restart with the new pair first and go back to the old one on failure.
    pub(crate) fn set_websocket_tls(&self, files: Option<crate::protocol::input::connections::WebSocketTlsFiles>) -> Reply {
        let current = self.tls_files_value();
        let Some(files) = files else {
            return error(UiErrorCode::WebsocketTlsInvalid, current);
        };
        let files = (files.cert_file, files.key_file);
        let host = self.host();
        if files.0.is_empty() && files.1.is_empty() {
            if tls::requires_tls(&host) {
                return error(UiErrorCode::WebsocketHostNeedsTls, current);
            }
        } else if tls::server_config(&files.0, &files.1).is_err() {
            self.step("WebSocket TLS certificate refused");
            return error(UiErrorCode::WebsocketTlsInvalid, current);
        }
        if json!({ "cert_file": files.0, "key_file": files.1 }) == current {
            return ok(current);
        }
        if tls::requires_tls(&host) && self.websocket_alive() {
            let restart_obs = self.config.read(keys::OBS_BROWSER_SOURCE);
            if restart_obs {
                self.stop_obs();
            }
            self.stop_websocket();
            let mut started = self.start_websocket(&host, self.configured_port(keys::WEBSOCKET_PORT), Some(&files));
            if started && restart_obs {
                started = self.start_obs(&host, self.configured_port(keys::OBS_BROWSER_SOURCE_PORT), Some(&files));
            }
            if !started {
                self.stop_obs();
                self.stop_websocket();
                self.restore_websocket(restart_obs);
                return error(UiErrorCode::WebsocketServerUnavailable, current);
            }
        }
        let _ = self.config.write_json(keys::WEBSOCKET_TLS_CERT_FILE, json!(files.0));
        let _ = self.config.write_json(keys::WEBSOCKET_TLS_KEY_FILE, json!(files.1));
        ok(self.tls_files_value())
    }

    pub(crate) fn enable_websocket_server(&self) -> Reply {
        if self.config.read(keys::WEBSOCKET_SERVER) {
            return ok(self.config.read_json(keys::WEBSOCKET_SERVER));
        }
        let (host, port) = (self.host(), self.configured_port(keys::WEBSOCKET_PORT));
        if available(&host, port) && self.start_websocket(&host, port, None) {
            let _ = self.config.write(keys::WEBSOCKET_SERVER, true);
            return ok(self.config.read_json(keys::WEBSOCKET_SERVER));
        }
        error(UiErrorCode::WebsocketServerUnavailable, self.config.read_json(keys::WEBSOCKET_SERVER))
    }

    pub(crate) fn disable_websocket_server(&self) -> Reply {
        if self.config.read(keys::WEBSOCKET_SERVER) {
            // The OBS page would stay "on" while nothing reaches it.
            if self.config.read(keys::OBS_BROWSER_SOURCE) {
                let _ = self.config.write(keys::OBS_BROWSER_SOURCE, false);
                self.stop_obs();
            }
            let _ = self.config.write(keys::WEBSOCKET_SERVER, false);
        }
        // Also reaches a start still under way.
        self.stop_websocket();
        ok(self.config.read_json(keys::WEBSOCKET_SERVER))
    }

    // ---------------------------------------------------------------- OBS endpoints

    /// Turning OBS on starts the WebSocket server when it is off. On failure only what this
    /// request started is stopped; a WebSocket server that already ran keeps running.
    pub(crate) fn enable_obs(&self) -> Reply {
        if self.config.read(keys::OBS_BROWSER_SOURCE) {
            return ok(self.config.read_json(keys::OBS_BROWSER_SOURCE));
        }
        let mut started_websocket = false;
        let mut obs_attempted = false;
        let reply = (|| {
            let host = self.host();
            if !self.websocket_alive() {
                let port = self.configured_port(keys::WEBSOCKET_PORT);
                if !available(&host, port) || !self.start_websocket(&host, port, None) {
                    return error(UiErrorCode::WebsocketServerUnavailable, self.config.read_json(keys::OBS_BROWSER_SOURCE));
                }
                started_websocket = true;
            }
            let port = self.configured_port(keys::OBS_BROWSER_SOURCE_PORT);
            if !available(&host, port) {
                return error(UiErrorCode::ObsBrowserSourcePortUnavailable, self.config.read_json(keys::OBS_BROWSER_SOURCE));
            }
            obs_attempted = true;
            if !self.start_obs(&host, port, None) {
                return error(UiErrorCode::ObsBrowserSourceServerUnavailable, self.config.read_json(keys::OBS_BROWSER_SOURCE));
            }
            let _ = self.config.write(keys::WEBSOCKET_SERVER, true);
            let _ = self.config.write(keys::OBS_BROWSER_SOURCE, true);
            ok(self.config.read_json(keys::OBS_BROWSER_SOURCE))
        })();
        if !self.config.read(keys::OBS_BROWSER_SOURCE) {
            if obs_attempted {
                self.stop_obs();
            }
            if started_websocket {
                self.stop_websocket();
                self.save_off_after_a_failed_start(keys::WEBSOCKET_SERVER);
            }
        }
        reply
    }

    pub(crate) fn disable_obs(&self) -> Reply {
        if self.config.read(keys::OBS_BROWSER_SOURCE) {
            let _ = self.config.write(keys::OBS_BROWSER_SOURCE, false);
            self.stop_obs();
        }
        ok(self.config.read_json(keys::OBS_BROWSER_SOURCE))
    }

    pub(crate) fn set_obs_port(&self, port: Option<PortNumber>) -> Reply {
        let current = || self.config.read_json(keys::OBS_BROWSER_SOURCE_PORT);
        let Some(PortNumber(port)) = port else {
            return error(UiErrorCode::ObsBrowserSourcePortInvalid, current());
        };
        if !self.obs_alive() {
            let _ = self.config.write(keys::OBS_BROWSER_SOURCE_PORT, i64::from(port));
            return ok(current());
        }
        if i64::from(port) == self.config.read(keys::OBS_BROWSER_SOURCE_PORT) {
            return ok(current());
        }
        let host = self.host();
        if !available(&host, port) {
            return error(UiErrorCode::ObsBrowserSourcePortUnavailable, current());
        }
        self.stop_obs();
        if !self.start_obs(&host, port, None) {
            self.stop_obs();
            self.restore_obs();
            return error(UiErrorCode::ObsBrowserSourceServerUnavailable, current());
        }
        let _ = self.config.write(keys::OBS_BROWSER_SOURCE_PORT, i64::from(port));
        ok(current())
    }

    /// A whole number in its range, or a decimal string of one (the text controls send those).
    pub(crate) fn set_obs_numeric_field(
        &self,
        field: crate::dispatch::ObsNumericField,
        number: ObsNumericInput,
    ) -> Reply {
        let idx = match field {
            crate::dispatch::ObsNumericField::MaxMessages => 0,
            crate::dispatch::ObsNumericField::DisplayDuration => 1,
            crate::dispatch::ObsNumericField::FadeoutDuration => 2,
            crate::dispatch::ObsNumericField::FontSize => 3,
            crate::dispatch::ObsNumericField::FontOutlineThickness => 4,
        };
        let (_, key, setting, code, message) = NUMERIC[idx];
        self.set_obs_number(key, setting, code, message, Some(number))
    }

    pub(crate) fn set_obs_color_field(
        &self,
        field: crate::dispatch::ObsColorField,
        color: &Trimmed,
    ) -> Reply {
        match field {
            crate::dispatch::ObsColorField::FontColor => self.set_obs_color(
                keys::OBS_BROWSER_SOURCE_FONT_COLOR,
                UiErrorCode::ObsBrowserSourceFontColorInvalid,
                color,
            ),
            crate::dispatch::ObsColorField::FontOutlineColor => self.set_obs_color(
                keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR,
                UiErrorCode::ObsBrowserSourceFontOutlineColorInvalid,
                color,
            ),
        }
    }

    fn set_obs_number(
        &self,
        key: Setting<i64>,
        setting: NumericSetting,
        code: UiErrorCode,
        message: &str,
        number: Option<ObsNumericInput>,
    ) -> Reply {
        let parsed = number.and_then(|input| parse_numeric_setting(setting, input.as_raw()).ok());
        let stored = parsed.and_then(|value| self.config.write_json(key, json!(value)).ok());
        if stored.is_none() {
            return Reply::error(ErrorReply::new(code, self.config.read_json(key)).message(message));
        }
        self.push_obs_settings();
        ok(self.config.read_json(key))
    }

    fn set_obs_color(&self, key: Setting<String>, code: UiErrorCode, color: &Trimmed) -> Reply {
        let stored = hex_color(color).and_then(|color| self.config.write_json(key, json!(color)).ok());
        if stored.is_none() {
            return error(code, self.config.read_json(key));
        }
        self.push_obs_settings();
        ok(self.config.read_json(key))
    }

    /// `_pushObsBrowserSourceSettings`: open OBS pages apply new display settings at once (OBS
    /// keeps the page and would not load it again).
    fn push_obs_settings(&self) {
        if !self.config.read(keys::OBS_BROWSER_SOURCE) || !self.websocket_alive() {
            return;
        }
        let c = &self.config;
        let message = json!({
            "type": "SETTINGS_UPDATED",
            "settings": {
                "maxMessages": c.read_json(keys::OBS_BROWSER_SOURCE_MAX_MESSAGES),
                "displayDuration": c.read_json(keys::OBS_BROWSER_SOURCE_DISPLAY_DURATION),
                "fadeoutDuration": c.read_json(keys::OBS_BROWSER_SOURCE_FADEOUT_DURATION),
                "fontSize": c.read_json(keys::OBS_BROWSER_SOURCE_FONT_SIZE),
                "fontColor": c.read_json(keys::OBS_BROWSER_SOURCE_FONT_COLOR),
                "outlineThickness": c.read_json(keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS),
                "outlineColor": c.read_json(keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR),
            },
        });
        let sent = self.websocket.lock().unwrap().as_ref().map(|server| server.send_settings(&message.to_string()));
        if matches!(sent, Some(Err(_))) {
            self.step("OBS settings could not be pushed to the open pages");
        }
    }
}

/// The page's values, read from the settings for each request.
fn page_settings(config: &crate::config::Config) -> ObsPageSettings {
    let fallback = ObsPageSettings::default();
    let number = |key: Setting<i64>, fallback: i64| config.read_json(key).as_i64().unwrap_or(fallback);
    ObsPageSettings {
        websocket_port: number(keys::WEBSOCKET_PORT, fallback.websocket_port),
        max_messages: number(keys::OBS_BROWSER_SOURCE_MAX_MESSAGES, fallback.max_messages),
        display_duration: number(keys::OBS_BROWSER_SOURCE_DISPLAY_DURATION, fallback.display_duration),
        fadeout_duration: number(keys::OBS_BROWSER_SOURCE_FADEOUT_DURATION, fallback.fadeout_duration),
        font_size: number(keys::OBS_BROWSER_SOURCE_FONT_SIZE, fallback.font_size),
        font_color: config.read_json(keys::OBS_BROWSER_SOURCE_FONT_COLOR).as_str().map_or(fallback.font_color, str::to_string),
        font_outline_thickness: number(keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS, fallback.font_outline_thickness),
        font_outline_color: config
            .read_json(keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR)
            .as_str()
            .map_or(fallback.font_outline_color, str::to_string),
    }
}
