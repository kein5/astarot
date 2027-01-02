//! The WebSocket server and the OBS Browser Source of the advanced settings: whether each runs,
//! where it listens, the certificate for use from other PCs, the URLs to copy, and how the OBS
//! page shows the messages.
//!
//! The rules are the shipping app's (`AdvancedSettings.tsx`, `fieldChecks.ts`,
//! `obsBrowserSourceUrl.ts`):
//!
//! - The switch of the WebSocket server takes no press while the OBS Browser Source is on,
//!   which needs it, and says so.
//! - The host is an IPv4 address other than 0.0.0.0; a port is a whole number from 1 to 65535,
//!   sent as a number; the numbers of the OBS page have each their range. A text outside of
//!   that is not sent, and the reason is said under its field.
//! - The certificate and the private key are saved together, when the keyboard leaves the two
//!   fields and their buttons or on Enter: both, or neither. One of the two alone is not sent.
//! - A URL is shown with dots in place of the connection key, so that a screenshot or a stream
//!   does not show it; the button copies the URL with the key.
//! - A new connection key is made only after a question, with "Cancel" under the keyboard
//!   first: the URLs in use stop working at once.
//!
//! The page starts no server and changes nothing by being shown.

use std::net::Ipv4Addr;

use astarot_core::config::{Config, Setting, keys};
use astarot_core::dispatch::{CoreCommand, ObsColorField, ObsNumericField};
use astarot_core::protocol::input::{
    ObsNumericInput, PortNumber, Trimmed, WebSocketHostInput, WebSocketTlsFiles,
};
use astarot_i18n::keys::backend_errors;
use astarot_i18n::keys::config_page::advanced_settings as text;
use astarot_i18n::keys::cpui::settings::placeholders as placeholder_text;
use astarot_i18n::keys::path_picker;
use astarot_i18n::{Key, tr};
use astarot_platform::{DialogKey, DialogOutcome, DialogService, PickKind, PickRequest};
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, dialog, setting_row_with_focus};

use crate::core_link::CoreLink;
use crate::fetch_flow::review_buttons;
use crate::gpu_report::encode_component;
use crate::setting_rows::{SwitchRow, TextRow, TextSpec, Texts, Writes, example_placeholder, land, range_placeholder, said_under, switch_row, text_field, text_row};
use crate::settings_frame::{PageUi, sections};

/// The rows of the two groups, by their ids among the settings the search finds.
pub mod rows {
    pub const WEBSOCKET: &str = "advanced.enable_websocket";
    pub const HOST: &str = "advanced.websocket_host";
    pub const PORT: &str = "advanced.websocket_port";
    pub const TLS_CERT: &str = "advanced.websocket_tls_cert_file";
    pub const TLS_KEY: &str = "advanced.websocket_tls_key_file";
    pub const URL: &str = "advanced.websocket_url";
    pub const TOKEN: &str = "advanced.websocket_token";
    pub const SPEAKER_NAMES: &str = "advanced.websocket_speaker_names";
    pub const OBS: &str = "advanced.enable_obs_browser_source";
    pub const OBS_URL: &str = "advanced.obs_browser_source_url";
    pub const OBS_PORT: &str = "advanced.obs_browser_source_port";
    pub const OBS_MAX_MESSAGES: &str = "advanced.obs_browser_source_max_messages";
    pub const OBS_DISPLAY_DURATION: &str = "advanced.obs_browser_source_display_duration";
    pub const OBS_FADEOUT_DURATION: &str = "advanced.obs_browser_source_fadeout_duration";
    pub const OBS_FONT_SIZE: &str = "advanced.obs_browser_source_font_size";
    pub const OBS_FONT_COLOR: &str = "advanced.obs_browser_source_font_color";
    pub const OBS_OUTLINE_THICKNESS: &str = "advanced.obs_browser_source_font_outline_thickness";
    pub const OBS_OUTLINE_COLOR: &str = "advanced.obs_browser_source_font_outline_color";
}

/// The certificate and the key are one change: both fields wait for its one answer.
const TLS_PAIR: &str = "advanced.websocket_tls";
/// The question before a new connection key is made.
pub(crate) const TOKEN_DIALOG: &str = "advanced-websocket-token";
/// The pickers of the certificate and of the key, in the window the settings are drawn in.
const CERT_PICKER: &str = "advanced.tls-cert";
const KEY_PICKER: &str = "advanced.tls-key";
/// What stands in place of the connection key in a URL that is shown.
const TOKEN_SHOWN: &str = "••••••••";
/// i18n-exempt: the name of a protocol
const WEBSOCKET_TITLE: &str = "WebSocket";

/// Target command for a numeric field on this page.
#[derive(Clone, Copy)]
enum NumberTarget {
    WebSocketPort,
    ObsPort,
    ObsNumeric(ObsNumericField),
}

/// A whole number of the settings with its range: a port, or a number of the OBS page.
struct Number {
    id: &'static str,
    target: NumberTarget,
    key: Setting<i64>,
    label: Key,
    description: Option<Key>,
    min: i64,
    max: i64,
    /// What is said of a text outside the range.
    problem: Key,
}

static PORT: Number = Number {
    id: rows::PORT,
    target: NumberTarget::WebSocketPort,
    key: keys::WEBSOCKET_PORT,
    label: text::websocket_port::LABEL,
    description: None,
    min: 1,
    max: 65535,
    problem: backend_errors::WEBSOCKET_PORT_INVALID,
};

static OBS_PORT: Number = Number {
    id: rows::OBS_PORT,
    target: NumberTarget::ObsPort,
    key: keys::OBS_BROWSER_SOURCE_PORT,
    label: text::obs_browser_source_port::LABEL,
    description: None,
    min: 1,
    max: 65535,
    problem: backend_errors::OBS_BROWSER_SOURCE_PORT_INVALID,
};

/// How the OBS page shows the messages, before the colors.
static OBS_NUMBERS: [Number; 4] = [
    Number {
        id: rows::OBS_MAX_MESSAGES,
        target: NumberTarget::ObsNumeric(ObsNumericField::MaxMessages),
        key: keys::OBS_BROWSER_SOURCE_MAX_MESSAGES,
        label: text::obs_browser_source_max_messages::LABEL,
        description: Some(text::obs_browser_source_max_messages::DESC),
        min: 1,
        max: 50,
        problem: backend_errors::OBS_BROWSER_SOURCE_MAX_MESSAGES_INVALID,
    },
    Number {
        id: rows::OBS_DISPLAY_DURATION,
        target: NumberTarget::ObsNumeric(ObsNumericField::DisplayDuration),
        key: keys::OBS_BROWSER_SOURCE_DISPLAY_DURATION,
        label: text::obs_browser_source_display_duration::LABEL,
        description: Some(text::obs_browser_source_display_duration::DESC),
        min: 1,
        max: 120,
        problem: backend_errors::OBS_BROWSER_SOURCE_DISPLAY_DURATION_INVALID,
    },
    Number {
        id: rows::OBS_FADEOUT_DURATION,
        target: NumberTarget::ObsNumeric(ObsNumericField::FadeoutDuration),
        key: keys::OBS_BROWSER_SOURCE_FADEOUT_DURATION,
        label: text::obs_browser_source_fadeout_duration::LABEL,
        description: Some(text::obs_browser_source_fadeout_duration::DESC),
        min: 0,
        max: 120,
        problem: backend_errors::OBS_BROWSER_SOURCE_FADEOUT_DURATION_INVALID,
    },
    Number {
        id: rows::OBS_FONT_SIZE,
        target: NumberTarget::ObsNumeric(ObsNumericField::FontSize),
        key: keys::OBS_BROWSER_SOURCE_FONT_SIZE,
        label: text::obs_browser_source_font_size::LABEL,
        description: Some(text::obs_browser_source_font_size::DESC),
        min: 10,
        max: 200,
        problem: backend_errors::OBS_BROWSER_SOURCE_FONT_SIZE_INVALID,
    },
];

static OBS_OUTLINE_THICKNESS: Number = Number {
    id: rows::OBS_OUTLINE_THICKNESS,
    target: NumberTarget::ObsNumeric(ObsNumericField::FontOutlineThickness),
    key: keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS,
    label: text::obs_browser_source_font_outline_thickness::LABEL,
    description: Some(text::obs_browser_source_font_outline_thickness::DESC),
    min: 0,
    max: 20,
    problem: backend_errors::OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS_INVALID,
};

/// A color of the OBS page: `#` and six hexadecimal digits.
struct Color {
    id: &'static str,
    field: ObsColorField,
    key: Setting<String>,
    label: Key,
    problem: Key,
}

static OBS_FONT_COLOR: Color = Color {
    id: rows::OBS_FONT_COLOR,
    field: ObsColorField::FontColor,
    key: keys::OBS_BROWSER_SOURCE_FONT_COLOR,
    label: text::obs_browser_source_font_color::LABEL,
    problem: backend_errors::OBS_BROWSER_SOURCE_FONT_COLOR_INVALID,
};

static OBS_OUTLINE_COLOR: Color = Color {
    id: rows::OBS_OUTLINE_COLOR,
    field: ObsColorField::FontOutlineColor,
    key: keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR,
    label: text::obs_browser_source_font_outline_color::LABEL,
    problem: backend_errors::OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR_INVALID,
};

fn numbers() -> impl Iterator<Item = &'static Number> {
    [&PORT, &OBS_PORT].into_iter().chain(OBS_NUMBERS.iter()).chain(std::iter::once(&OBS_OUTLINE_THICKNESS))
}

/// The whole number a typed text names, when it is one from `min` to `max`.
pub fn whole_number(typed: &str, min: i64, max: i64) -> Option<i64> {
    let typed = typed.trim();
    let digits = typed.strip_prefix(['+', '-']).unwrap_or(typed);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    typed.parse::<i64>().ok().filter(|number| (min..=max).contains(number))
}

/// Whether a text is a color as `#` and six hexadecimal digits, with or without spaces around it.
pub fn is_hex_color(typed: &str) -> bool {
    typed.trim().strip_prefix('#').is_some_and(|digits| digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Whether a text is a host the WebSocket server can listen on: an IPv4 address other than
/// 0.0.0.0, taken as it is.
pub fn is_websocket_host(typed: &str) -> bool {
    typed.parse::<Ipv4Addr>().is_ok_and(|address| !address.is_unspecified())
}

/// Whether the certificate and the key can be saved together: both, or neither.
pub fn is_tls_pair(cert: &str, key: &str) -> bool {
    cert.trim().is_empty() == key.trim().is_empty()
}

/// Whether a host is this PC alone, as a URL names it.
fn is_loopback_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == "localhost" || host == "::1" || host == "[::1]" || host.parse::<Ipv4Addr>().is_ok_and(|address| address.octets()[0] == 127)
}

/// A host as a URL names it: this PC where none is given, an IPv6 address in brackets.
fn url_host(host: &str) -> String {
    let address = if host.is_empty() || host == "0.0.0.0" { "127.0.0.1" } else { host };
    if address.contains(':') && !address.starts_with('[') { format!("[{address}]") } else { address.to_owned() }
}

/// A URL to copy, and the same as the screen may show it: with dots in place of the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedUrl {
    pub url: String,
    pub shown: String,
}

fn with_token(base: String, token: &str, separator: &str) -> CopiedUrl {
    if token.is_empty() {
        return CopiedUrl { url: base.clone(), shown: base };
    }
    CopiedUrl { url: format!("{base}{separator}token={}", encode_component(token)), shown: format!("{base}{separator}token={TOKEN_SHOWN}") }
}

/// The URL other apps connect to: plain on this PC, over TLS beyond it.
pub fn websocket_url(host: &str, port: i64, token: &str) -> CopiedUrl {
    let host = url_host(host);
    let scheme = if is_loopback_host(&host) { "ws" } else { "wss" };
    with_token(format!("{scheme}://{host}:{port}"), token, "/?")
}

/// The URL of the page OBS shows as a Browser Source.
pub fn obs_url(host: &str, port: i64, token: &str) -> CopiedUrl {
    let host = url_host(host);
    let scheme = if is_loopback_host(&host) { "http" } else { "https" };
    with_token(format!("{scheme}://{host}:{port}/obs"), token, "?")
}

/// The two groups over a [`CoreLink`].
#[derive(Default)]
pub struct StreamServers {
    writes: Writes,
    texts: Texts,
    /// The URL that was copied last, by its row, with its key: "Copied" is said only while the
    /// row shows the same URL.
    copied: Option<(&'static str, String)>,
    /// Whether a new connection key was made since the page was shown.
    token_made: bool,
    /// Why a picker of the certificate or the key could not be shown, in words.
    picker_problem: Option<String>,
    /// Whether a picker's choice waits in its field for the other one: the pair is not sent
    /// for the keyboard being elsewhere, until the keyboard has been in the two rows again.
    tls_held: bool,
    was_ready: bool,
}

impl StreamServers {
    pub fn new() -> Self {
        Self::default()
    }

    /// The changes of the rows on their way, for a test.
    #[doc(hidden)]
    pub fn writes_mut(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// Takes the answers that came, and answers whether a change still waits for its own: for
    /// the end of the app, which waits for them.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// Once a frame while the page is shown: takes the answers, and what a picker chose.
    pub fn poll(&mut self, link: &CoreLink, dialogs: &dyn DialogService) {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, writes: self.writes.disconnected(), ..Self::default() };
        }
        if !ready {
            return;
        }
        self.writes.poll(link);
        if self.writes.take_ended(rows::TOKEN) && self.writes.refusal(rows::TOKEN).is_none() {
            // The URLs that were copied no longer work: they are copied again.
            (self.token_made, self.copied) = (true, None);
        }
        for (picker, field) in [(CERT_PICKER, rows::TLS_CERT), (KEY_PICKER, rows::TLS_KEY)] {
            match dialogs.take_outcome(&DialogKey::new(picker)) {
                Some(DialogOutcome::Picked(paths)) => {
                    if let Some(path) = paths.first().map(|path| path.to_string_lossy().into_owned()) {
                        self.texts.put(field, &path);
                        // Sent once both were chosen anew: a new certificate with the key
                        // saved before is not a pair the core can load, and its refusal would
                        // put the saved one back over the choice. Until then the choice waits
                        // in its field, and Enter or leaving the two rows sends the pair as it
                        // stands (a new certificate for the same key).
                        let (cert, key) = self.tls_typed();
                        let both_new = self.texts.is_changed(rows::TLS_CERT) && self.texts.is_changed(rows::TLS_KEY);
                        if both_new && !cert.trim().is_empty() && !key.trim().is_empty() {
                            self.tls_held = false;
                            self.save_tls(Some(link));
                        } else {
                            self.tls_held = true;
                        }
                    }
                }
                Some(DialogOutcome::Unavailable) => self.picker_problem = Some(path_picker::FILE_PICKER_UNAVAILABLE.to_string()),
                Some(DialogOutcome::Cancelled) | None => {}
            }
        }
    }

    /// The page is no longer shown: a text that was typed and not saved yet is saved now, as
    /// when the keyboard leaves its field.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        let left = self.texts.take_left();
        let mut tls = false;
        for (id, typed) in left {
            if id == rows::TLS_CERT || id == rows::TLS_KEY {
                tls = true;
            } else {
                self.commit(id, typed, link);
            }
        }
        // A picker's choice that waits for the other one is not sent by leaving the page: it
        // stays in its field for when the page is shown again.
        if tls && !self.tls_held {
            let saved = (config.read(keys::WEBSOCKET_TLS_CERT_FILE), config.read(keys::WEBSOCKET_TLS_KEY_FILE));
            if self.tls_typed() != saved {
                self.save_tls(link);
            }
        }
        (self.copied, self.token_made) = (None, false);
    }

    /// What the two fields of the certificate and the key hold.
    fn tls_typed(&self) -> (String, String) {
        let of = |id: &str| self.texts.text(id).unwrap_or_default().to_owned();
        (of(rows::TLS_CERT), of(rows::TLS_KEY))
    }

    /// Asks the core to take the certificate and the key as the fields hold them, or says why
    /// they are not sent.
    fn save_tls(&mut self, link: Option<&CoreLink>) {
        let (cert, key) = self.tls_typed();
        if !is_tls_pair(&cert, &key) {
            self.texts.set_problem(rows::TLS_KEY, Some(text::websocket_tls_errors::ONE_SIDE.to_string()));
            return;
        }
        self.texts.set_problem(rows::TLS_KEY, None);
        let pair = WebSocketTlsFiles { cert_file: cert.trim().to_owned(), key_file: key.trim().to_owned() };
        if let Some(link) = link
            && self.writes.send_command(link, TLS_PAIR, CoreCommand::SetWebSocketTls(Some(pair)))
        {
            self.texts.sent(rows::TLS_CERT);
            self.texts.sent(rows::TLS_KEY);
        }
    }

    /// Checks a text that was typed into the field `id`, and sends it or says why it is not sent.
    fn commit(&mut self, id: &'static str, typed: String, link: Option<&CoreLink>) {
        let (command, problem): (Option<CoreCommand>, Key) = if id == rows::HOST {
            (is_websocket_host(&typed).then(|| CoreCommand::SetWebSocketHost(Some(WebSocketHostInput(typed)))), text::websocket_host::errors::INVALID)
        } else if let Some(number) = numbers().find(|number| number.id == id) {
            let cmd = whole_number(&typed, number.min, number.max).and_then(|value| match number.target {
                NumberTarget::WebSocketPort => u16::try_from(value).ok().map(|p| CoreCommand::SetWebSocketPort(Some(PortNumber(p)))),
                NumberTarget::ObsPort => u16::try_from(value).ok().map(|p| CoreCommand::SetObsBrowserSourcePort(Some(PortNumber(p)))),
                NumberTarget::ObsNumeric(field) => Some(CoreCommand::SetObsNumeric { field, value: ObsNumericInput::Int(value) }),
            });
            (cmd, number.problem)
        } else if let Some(color) = [&OBS_FONT_COLOR, &OBS_OUTLINE_COLOR].into_iter().find(|color| color.id == id) {
            let cmd = is_hex_color(&typed).then(|| CoreCommand::SetObsColor { field: color.field, color: Trimmed(typed.trim().to_owned()) });
            (cmd, color.problem)
        } else {
            return;
        };
        match command {
            None => self.texts.set_problem(id, Some(problem.to_string())),
            Some(command) => {
                if let Some(link) = link
                    && self.writes.send_command(link, id, command)
                {
                    self.texts.sent(id);
                }
            }
        }
    }

    /// Draws the two groups.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, dialogs: &dyn DialogService) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let small = theme.typography.description;
        let obs_on = config.read(keys::OBS_BROWSER_SOURCE);
        let host: String = config.read(keys::WEBSOCKET_HOST);
        let token: String = config.read(keys::WEBSOCKET_AUTH_TOKEN);
        let mut typed: Vec<(&'static str, String)> = Vec::new();
        let (mut ask_token, mut save_tls) = (false, false);
        let mut pick: Option<(&'static str, Key)> = None;
        let mut copy: Option<(&'static str, String)> = None;
        let copied = self.copied.clone();
        // A change of the host, a port or the key is on its way: the URLs shown are the old
        // ones until the core has answered, and are not copied meanwhile.
        let url_waits = [rows::HOST, rows::PORT, rows::OBS_PORT, rows::TOKEN].into_iter().any(|row| self.writes.is_pending(row));


        // A row with a URL to read and a button that copies it with its key.
        let url_row = |ui: &mut Ui<'_>, page: &mut PageUi<'_>, id: &'static str, label: Key, action: Key, url: &CopiedUrl, note: Option<Key>, copy: &mut Option<(&'static str, String)>| {
            let label = label.to_string();
            setting_row_with_focus(ui, theme, &label, None, |ui| {
                let mut focused = false;
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-xs">
                        {
                            // i18n-exempt: a URL, with dots in place of its key
                            ui.text(&url.shown).mono().text_size(small).selectable();
                            if let Some(note) = note {
                                ui.text(note.to_string()).text_size(small).text_color(theme.palette.description_text);
                            }
                            let response = ui.row().w_fill().justify_end().children(|ui| {
                                ui.button(action.to_string()).small().outline().disabled(url_waits).response()
                            });
                            if !url_waits {
                                page.reveal_target(ui, id, &response);
                            }
                            focused = response.focused();
                            if response.clicked() && !url_waits {
                                *copy = Some((id, url.url.clone()));
                            }
                            if copied.as_ref().is_some_and(|(row, copied)| *row == id && *copied == url.url) {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Info} message={&text::gpu_check::COPIED.to_string()} />
                                });
                            }
                        }
                    </col>
                });
                focused
            });
        };

        page.section(ui, sections::ADVANCED_WEBSOCKET, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={WEBSOCKET_TITLE}>
                    {
                        // While the OBS Browser Source is on, or is being turned on or off, the server it
                        // needs takes no change: a stop sent meanwhile would stop the OBS source too.
                        let obs_changes = self.writes.is_pending(rows::OBS);
                        let locked = if obs_on || obs_changes { Some(text::enable_websocket::LOCKED_BY_OBS_BROWSER_SOURCE.to_string()) } else { None };
                        switch_row(
                            ui,
                            theme,
                            page,
                            &mut self.writes,
                            link,
                            SwitchRow {
                                id: rows::WEBSOCKET,
                                label: text::enable_websocket::LABEL,
                                description: None,
                                on: config.read(keys::WEBSOCKET_SERVER),
                                name: "websocket_server",
                                blocked: locked.as_deref(),
                            },
                        );
                        let row = TextRow {
                            blocked: None,
                            range: None,
                            id: rows::HOST,
                            label: text::websocket_host::LABEL,
                            description: Some(text::websocket_host::DESC),
                            saved: &host,
                            placeholder: Some(example_placeholder("127.0.0.1")),
                            width: 200.0,
                            disabled: !ready,
                            pending: self.writes.is_pending(rows::HOST),
                            refusal: self.writes.refusal(rows::HOST),
                        };
                        typed.extend(text_row(ui, theme, page, &mut self.texts, row).map(|text| (rows::HOST, text)));
                        number_row(ui, theme, page, &mut self.texts, &self.writes, config, ready, &PORT, &mut typed);

                        // The certificate and the key: two fields, each with a button that chooses a
                        // file, saved together.
                        let pending = self.writes.is_pending(TLS_PAIR);
                        let saved = (config.read(keys::WEBSOCKET_TLS_CERT_FILE), config.read(keys::WEBSOCKET_TLS_KEY_FILE));
                        let (mut group_focused, mut submitted) = (false, false);
                        let fields = [
                            (rows::TLS_CERT, text::websocket_tls_cert_file::LABEL, text::websocket_tls_cert_file::DESC, &saved.0),
                            (rows::TLS_KEY, text::websocket_tls_key_file::LABEL, text::websocket_tls_key_file::DESC, &saved.1),
                        ];
                        // Both empty is the state that keeps the server on your PC. One of the two
                        // alone is not sent, so the empty half of a half-filled pair does not promise
                        // that state.
                        let pair_empty = fields.iter().all(|(id, _, _, saved)| {
                            // What is typed, where the field was changed; the saved path otherwise, so
                            // that a change from another screen is not read a frame late.
                            let current = if self.texts.is_changed(id) { self.texts.text(id).unwrap_or(saved) } else { saved };
                            current.trim().is_empty()
                        });
                        let tls_placeholder = pair_empty.then(|| placeholder_text::TLS_EMPTY.to_string());
                        for (id, label_key, description, saved) in fields {
                            let label = label_key.to_string();
                            let description = description.to_string();
                            setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
                                let mut focused = false;
                                segal_cpui::view!(ui, theme, {
                                    <col class="w-full gap-xs">
                                        {
                                            let spec = TextSpec { blocked: None, range: None, id, name: &label, description: Some(&description), saved, placeholder: tls_placeholder.as_deref(), width: None, disabled: !ready, pending };
                                            let (field_focused, entered) = text_field(ui, page, &mut self.texts, spec);
                                            submitted |= entered;
                                            let disabled = !ready || pending || !dialogs.is_available();
                                            let words = tr!(path_picker::CHOOSE_FILE_FOR, field = &label).to_string();
                                            let button = ui.button(tr!(path_picker::CHOOSE_FILE)).small().outline().disabled(disabled).aria_label(&words).aria_description(&description).response();
                                            if !disabled {
                                                page.tab_stop(&button);
                                            }
                                            if button.clicked() && !disabled {
                                                pick = Some((id, label_key));
                                            }
                                            focused = field_focused || button.focused();
                                            if id == rows::TLS_KEY {
                                                // What is said of the pair is said under its second field.
                                                let problem = self.texts.problem(rows::TLS_KEY).or(self.picker_problem.as_deref()).or(self.writes.refusal(TLS_PAIR));
                                                said_under(ui, theme, None, problem);
                                            }
                                        }
                                    </col>
                                });
                                group_focused |= focused;
                                focused
                            });
                        }
                        // Enter in either field, or the keyboard left the two fields and their buttons.
                        // Not while a picker is open, nor right after it gave one of the two: the
                        // keyboard was taken by the picker's window, not moved on by the user.
                        let picking = [CERT_PICKER, KEY_PICKER].into_iter().any(|picker| dialogs.is_pending(&DialogKey::new(picker)));
                        if group_focused {
                            self.tls_held = false;
                        }
                        let stays = group_focused || picking || self.tls_held;
                        let cert_changed = self.texts.settle(rows::TLS_CERT, &saved.0, stays, submitted).is_some();
                        let key_changed = self.texts.settle(rows::TLS_KEY, &saved.1, stays, submitted).is_some();
                        save_tls = cert_changed || key_changed;

                        let url = websocket_url(&host, config.read(keys::WEBSOCKET_PORT), &token);
                        url_row(ui, page, rows::URL, text::websocket_url::LABEL, text::websocket_url::COPY, &url, None, &mut copy);

                        let label = text::websocket_token::LABEL.to_string();
                        let description = text::websocket_token::DESC.to_string();
                        setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
                            let mut focused = false;
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full gap-xs">
                                    {
                                        let disabled = !ready || self.writes.is_pending(rows::TOKEN);
                                        let response = ui.row().w_fill().justify_end().children(|ui| {
                                            ui.button(tr!(text::websocket_token::CONFIRM_OK)).small().outline().disabled(disabled).aria_label(&label).aria_description(&description).response()
                                        });
                                        land(ui, page, rows::TOKEN, &response, disabled);
                                        ask_token = response.clicked() && !disabled;
                                        focused = response.focused();
                                        said_under(ui, theme, None, self.writes.refusal(rows::TOKEN));
                                        if self.token_made {
                                            segal_cpui::view!(ui, theme, {
                                                <status_readout tone={ReadoutTone::Active} message={&text::websocket_token::DONE.to_string()} />
                                            });
                                        }
                                    }
                                </col>
                            });
                            focused
                        });
                        switch_row(
                            ui,
                            theme,
                            page,
                            &mut self.writes,
                            link,
                            SwitchRow {
                                id: rows::SPEAKER_NAMES,
                                label: text::websocket_speaker_names::LABEL,
                                description: Some(text::websocket_speaker_names::DESC),
                                on: config.read(keys::WEBSOCKET_SPEAKER_NAMES),
                                name: "websocket_speaker_names",
                                blocked: None,
                            },
                        );
                    }
                </setting_group>
            });
        });

        page.section(ui, sections::ADVANCED_OBS, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::obs_browser_source::SECTION_LABEL).to_string()}>
                    {
                        switch_row(
                            ui,
                            theme,
                            page,
                            &mut self.writes,
                            link,
                            SwitchRow {
                                id: rows::OBS,
                                label: text::enable_obs_browser_source::LABEL,
                                description: Some(text::enable_obs_browser_source::DESC),
                                on: obs_on,
                                name: "obs_browser_source",
                                blocked: None,
                            },
                        );
                        switch_row(ui, theme, page, &mut self.writes, link, SwitchRow {
                            id: "advanced.obs_chat",
                            label: text::obs_chat::LABEL,
                            description: Some(text::obs_chat::DESC),
                            on: config.read(keys::OBS_CHAT),
                            name: "obs_chat",
                            blocked: None,
                        });
                        switch_row(ui, theme, page, &mut self.writes, link, SwitchRow {
                            id: "advanced.obs_speaker",
                            label: text::obs_speaker::LABEL,
                            description: Some(text::obs_speaker::DESC),
                            on: config.read(keys::OBS_SPEAKER),
                            name: "obs_speaker",
                            blocked: None,
                        });
                        switch_row(ui, theme, page, &mut self.writes, link, SwitchRow {
                            id: "advanced.obs_ocr",
                            label: text::obs_ocr::LABEL,
                            description: Some(text::obs_ocr::DESC),
                            on: config.read(keys::OBS_OCR),
                            name: "obs_ocr",
                            blocked: None,
                        });
                        switch_row(ui, theme, page, &mut self.writes, link, SwitchRow {
                            id: "advanced.obs_names",
                            label: text::obs_names::LABEL,
                            description: Some(text::obs_names::DESC),
                            on: config.read(keys::OBS_NAMES),
                            name: "obs_names",
                            blocked: None,
                        });
                        switch_row(ui, theme, page, &mut self.writes, link, SwitchRow {
                            id: "advanced.obs_text_file",
                            label: text::obs_text_file::LABEL,
                            description: Some(text::obs_text_file::DESC),
                            on: config.read(keys::OBS_TEXT_FILE),
                            name: "obs_text_file",
                            blocked: None,
                        });
                        if config.read(keys::OBS_TEXT_FILE) {
                            let path = astarot_core::controller::obs_text::path(&config.environment().state_dir).to_string_lossy().into_owned();
                            let file = CopiedUrl { shown: "caption.txt".to_owned(), url: path };
                            url_row(ui, page, "advanced.obs_caption_path", text::obs_text_file::PATH, text::obs_text_file::COPY, &file, None, &mut copy);
                        }
                        let url = obs_url(&host, config.read(keys::OBS_BROWSER_SOURCE_PORT), &token);
                        // That the URL carries a key is said while the page is served.
                        let note = obs_on.then_some(text::obs_browser_source_url::DESC);
                        url_row(ui, page, rows::OBS_URL, text::obs_browser_source_url::LABEL, text::obs_browser_source_url::COPY, &url, note, &mut copy);
                        number_row(ui, theme, page, &mut self.texts, &self.writes, config, ready, &OBS_PORT, &mut typed);
                        for number in &OBS_NUMBERS {
                            number_row(ui, theme, page, &mut self.texts, &self.writes, config, ready, number, &mut typed);
                        }
                        color_row(ui, theme, page, &mut self.texts, &self.writes, config, ready, &OBS_FONT_COLOR, &mut typed);
                        number_row(ui, theme, page, &mut self.texts, &self.writes, config, ready, &OBS_OUTLINE_THICKNESS, &mut typed);
                        color_row(ui, theme, page, &mut self.texts, &self.writes, config, ready, &OBS_OUTLINE_COLOR, &mut typed);
                    }
                </setting_group>
            });
        });

        // The question before a new key is made, over the page.
        let (mut cancel, mut make) = (false, false);
        if ui.is_dialog_open(TOKEN_DIALOG) {
            let title = text::websocket_token::CONFIRM_TITLE.to_string();
            dialog(ui, theme, TOKEN_DIALOG, &title, |ui| {
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-sm">
                        {
                            segal_cpui::view!(ui, theme, {
                                <text>{tr!(text::websocket_token::CONFIRM_BODY)}</text>
                            });
                            let (no, yes) = (text::websocket_token::CONFIRM_CANCEL.to_string(), text::websocket_token::CONFIRM_OK.to_string());
                            (cancel, make) = review_buttons(ui, theme.spacing.small, &no, &yes, true, !ready);
                        }
                    </col>
                });
            });
        }

        if ask_token {
            self.token_made = false;
            ui.open_dialog(TOKEN_DIALOG);
        }
        if cancel || make {
            ui.close_dialog(TOKEN_DIALOG);
        }
        if make && let Some(link) = link {
            self.writes.send_command(link, rows::TOKEN, CoreCommand::RegenerateWebSocketAuthToken);
            ui.request_repaint();
        }
        if let Some((id, url)) = copy {
            ui.copy_text(&url);
            self.copied = Some((id, url));
            ui.request_repaint();
        }
        if let Some((field, label)) = pick {
            let picker = if field == rows::TLS_CERT { CERT_PICKER } else { KEY_PICKER };
            let title = tr!(path_picker::CHOOSE_FILE_FOR, field = label.to_string()).to_string();
            self.picker_problem = None;
            if dialogs.request(DialogKey::new(picker), PickRequest::new(PickKind::File).title(title)).is_err() && !dialogs.is_pending(&DialogKey::new(picker)) {
                self.picker_problem = Some(path_picker::FILE_PICKER_UNAVAILABLE.to_string());
            }
        } else if save_tls {
            self.save_tls(link);
            ui.request_repaint();
        }
        for (id, text) in typed {
            self.commit(id, text, link);
            ui.request_repaint();
        }
    }
}

/// A row with a color: `#` and six hexadecimal digits.
#[allow(clippy::too_many_arguments)]
fn color_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, texts: &mut Texts, writes: &Writes, config: &Config, ready: bool, color: &Color, typed: &mut Vec<(&'static str, String)>) {
    let saved: String = config.read(color.key);
    let row = TextRow {
        blocked: None,
        range: None,
        id: color.id,
        label: color.label,
        description: None,
        saved: &saved,
        // The label already gives the shape, and the default color shown faintly would look
        // like the color in use.
        placeholder: None,
        width: 140.0,
        disabled: !ready,
        pending: writes.is_pending(color.id),
        refusal: writes.refusal(color.id),
    };
    typed.extend(text_row(ui, theme, page, texts, row).map(|text| (color.id, text)));
}

/// A row with a whole number. What is typed is checked whole before it is sent, and why a text
/// is not a number of the range is said under it: "1.5" is refused, not saved as another number.
#[allow(clippy::too_many_arguments)]
fn number_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, texts: &mut Texts, writes: &Writes, config: &Config, ready: bool, number: &Number, typed: &mut Vec<(&'static str, String)>) {
    let saved = config.read(number.key).to_string();
    // A port's range is nowhere on the screen: its row has no hint. The numbers of the OBS
    // page each carry their range in the hint that opens while the field has the keyboard,
    // which is the only time a saved number can be empty.
    let placeholder = matches!(number.id, rows::PORT | rows::OBS_PORT).then(|| range_placeholder(number.min, number.max));
    let row = TextRow {
        blocked: None,
        range: Some((number.min, number.max)),
        id: number.id,
        label: number.label,
        description: number.description,
        saved: &saved,
        placeholder,
        width: 140.0,
        disabled: !ready,
        pending: writes.is_pending(number.id),
        refusal: writes.refusal(number.id),
    };
    typed.extend(text_row(ui, theme, page, texts, row).map(|text| (number.id, text)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_whole_and_in_its_range() {
        assert_eq!(whole_number("14", 1, 50), Some(14));
        assert_eq!(whole_number(" 50 ", 1, 50), Some(50), "the spaces around it are let through, as the core does");
        assert_eq!(whole_number("+3", 0, 20), Some(3));
        assert_eq!(whole_number("0", 0, 120), Some(0));
        for text in ["0", "51", "", "1.5", "one", "1 2", "-1", "+"] {
            assert_eq!(whole_number(text, 1, 50), None, "{text}");
        }
    }

    #[test]
    fn a_color_a_host_and_a_pair_are_checked_as_the_shipping_app_does() {
        for color in ["#FFFFFF", "#12ab34", " #000000 "] {
            assert!(is_hex_color(color), "{color}");
        }
        for color in ["FFFFFF", "#FFF", "#GGGGGG", "#1234567", ""] {
            assert!(!is_hex_color(color), "{color}");
        }
        for host in ["127.0.0.1", "192.168.1.20"] {
            assert!(is_websocket_host(host), "{host}");
        }
        for host in ["0.0.0.0", "::1", "localhost", " 127.0.0.1", "127.0.0", ""] {
            assert!(!is_websocket_host(host), "{host}");
        }
        assert!(is_tls_pair("", " "));
        assert!(is_tls_pair("cert.pem", "key.pem"));
        assert!(!is_tls_pair("cert.pem", ""));
        assert!(!is_tls_pair(" ", "key.pem"));
    }

    #[test]
    fn a_url_is_shown_with_dots_and_copied_with_its_key() {
        let url = websocket_url("127.0.0.1", 2231, "a b/c");
        assert_eq!(url.url, "ws://127.0.0.1:2231/?token=a%20b%2Fc");
        assert_eq!(url.shown, "ws://127.0.0.1:2231/?token=••••••••");
        assert!(!url.shown.contains("a%20b"));
        // Beyond this PC only over TLS.
        assert_eq!(websocket_url("192.168.1.20", 2231, "t").url, "wss://192.168.1.20:2231/?token=t");
        assert_eq!(obs_url("192.168.1.20", 2232, "t").url, "https://192.168.1.20:2232/obs?token=t");
        let obs = obs_url("127.0.0.1", 2232, "t");
        assert_eq!((obs.url.as_str(), obs.shown.as_str()), ("http://127.0.0.1:2232/obs?token=t", "http://127.0.0.1:2232/obs?token=••••••••"));
        // No host, or every interface, is this PC; an IPv6 address stands in brackets.
        assert_eq!(websocket_url("", 2231, "").url, "ws://127.0.0.1:2231");
        assert_eq!(websocket_url("0.0.0.0", 2231, "").shown, "ws://127.0.0.1:2231");
        assert_eq!(websocket_url("::1", 2231, "").url, "ws://[::1]:2231");
        assert_eq!(websocket_url("fe80::1", 2231, "").url, "wss://[fe80::1]:2231");
    }

    #[test]
    fn every_number_and_color_has_a_row_of_its_own() {
        let mut ids: Vec<&str> = numbers().map(|number| number.id).chain([OBS_FONT_COLOR.id, OBS_OUTLINE_COLOR.id]).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
        assert_eq!(count, 9);
    }
}
