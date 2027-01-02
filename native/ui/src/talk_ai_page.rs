//! Talk AI settings. Only explicit confirmation can start a conversation.
//! The output choice and sharing acknowledgement expire with this visit or start.
use astarot_core::config::{Config, keys};
use astarot_core::dispatch::{CoreCommand, TalkAiKeySlot};
use astarot_core::protocol::input::{
    FromRequest, ProxyNamesInput, StrictBool, TalkAiInstructionsInput, TalkAiKeyInput,
    TalkAiCodexWorkdirInput, TalkCodexStartConsent,
    TalkAiLocalUrlInput, TalkAiModelInput, TalkAiProviderInput, TalkAiProxyInstructionsInput,
    TalkAiProxyLocalUrlInput, TalkAiProxyModelInput, TalkAiScreenDetailInput,
    TalkAiScreenIntervalMsInput, TalkAiScreenLongEdgeInput, TalkAiScreenStartRequest,
    TalkAiTurnRequest, TalkAiVoiceInput, VoiceOutputDevicesQuery,
};
use astarot_i18n::{
    Key,
    keys::{config_page::common::connection_check, cpui::settings::placeholders as placeholder_text, cpui::settings::talk_ai as labels, talk_ai as text},
    tr,
};
use cpui::{IconName, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, TrailingControl, dialog, focus_when_shown, setting_group_with_hint, setting_row_trailing, setting_row_with_focus};
use serde_json::{Value, json};

use crate::way_out::{open_page, told_with_link};
use crate::core_link::{CoreLink, RequestSlot, talk_ai::Phase};
use crate::setting_rows::{
    ChoiceRow, SwitchRow, TextSpec, Texts, Writes, choice_row, example_placeholder, key_placeholder, multiline_field, refusal_words, said_under, switch_row,
    text_field_with,
};
use crate::settings_frame::{PageId, PageUi, sections};

pub mod rows {
    pub const PROVIDER: &str = "talk_ai_settings.provider";
    pub const LOCAL_URL: &str = "talk_ai_settings.local_url";
    pub const LOCAL_VISION: &str = "talk_ai_settings.local_vision";
    pub const OPENAI_KEY: &str = "talk_ai_settings.openai_auth_key";
    pub const GEMINI_KEY: &str = "talk_ai_settings.gemini_auth_key";
    pub const GEMINI_MODEL: &str = "talk_ai_settings.gemini_model";
    pub const CHATGPT_PLAN_MODEL: &str = "talk_ai_settings.chatgpt_plan_model";
    pub const VOICE: &str = "talk_ai_settings.voice";
    pub const INSTRUCTIONS: &str = "talk_ai_settings.instructions";
    pub const OUTPUT: &str = "talk_ai_settings.output";
    pub const GAME_DEVICE: &str = "talk_ai_settings.game_device";
    pub const STREAM_DEVICE: &str = "talk_ai_settings.stream_device";
    pub const PROXY_NAMES: &str = "talk_ai_settings.proxy_names";
    pub const PROXY_INSTRUCTIONS: &str = "talk_ai_settings.proxy_instructions";
    pub const PROXY_BACKEND: &str = "talk_ai_settings.proxy_backend";
    pub const PROXY_LOCAL_URL: &str = "talk_ai_settings.proxy_local_url";
    pub const PROXY_MODEL: &str = "talk_ai_settings.proxy_model";
    pub const PROXY_RESUME_SECONDS: &str = "talk_ai_settings.proxy_resume_seconds";
    pub const PROXY_PER_MINUTE: &str = "talk_ai_settings.proxy_per_minute";
    pub const PROXY_PER_TEN_MINUTES: &str = "talk_ai_settings.proxy_per_ten_minutes";
    pub const PROXY_AUTO_STOP_MINUTES: &str = "talk_ai_settings.proxy_auto_stop_minutes";
    pub const PROXY_QUIET_GREETING: &str = "talk_ai_settings.proxy_quiet_greeting";
    pub const PROXY_CHATBOX: &str = "talk_ai_settings.proxy_chatbox";
    pub const PROXY_TRANSCRIPT: &str = "talk_ai_settings.proxy_transcript";
    pub const SCREEN_SOURCE: &str = "talk_ai_settings.screen_source";
    pub const SCREEN_INTERVAL_MS: &str = "talk_ai_settings.screen_interval_ms";
    pub const SCREEN_LONG_EDGE: &str = "talk_ai_settings.screen_long_edge";
    pub const SCREEN_DETAIL: &str = "talk_ai_settings.screen_detail";
    pub const AVATAR_OVERLAY: &str = "talk_ai_settings.avatar_overlay";
    pub const AVATAR_MODEL: &str = "talk_ai_settings.avatar_model";
    pub const AVATAR_CORNER: &str = "talk_ai_settings.avatar_corner";
    pub const AVATAR_SIZE: &str = "talk_ai_settings.avatar_size";

    pub const ALL: &[&str] = &[
        PROVIDER,
        LOCAL_URL,
        LOCAL_VISION,
        OPENAI_KEY,
        GEMINI_KEY,
        GEMINI_MODEL,
        CHATGPT_PLAN_MODEL,
        VOICE,
        INSTRUCTIONS,
        OUTPUT,
        GAME_DEVICE,
        STREAM_DEVICE,
        PROXY_NAMES,
        PROXY_INSTRUCTIONS,
        PROXY_BACKEND,
        PROXY_LOCAL_URL,
        PROXY_MODEL,
        PROXY_RESUME_SECONDS,
        PROXY_PER_MINUTE,
        PROXY_PER_TEN_MINUTES,
        PROXY_AUTO_STOP_MINUTES,
        PROXY_QUIET_GREETING,
        PROXY_CHATBOX,
        PROXY_TRANSCRIPT,
        SCREEN_SOURCE,
        SCREEN_INTERVAL_MS,
        SCREEN_LONG_EDGE,
        SCREEN_DETAIL,
        AVATAR_OVERLAY,
        AVATAR_MODEL,
        AVATAR_CORNER,
        AVATAR_SIZE,
    ];
}

mod proxy;
pub(crate) mod transcript;
use proxy::Proxy;

mod avatar;
mod replies;

pub(crate) const REVIEW_DIALOG: &str = "conversation-output-review";
const PROVIDER: &str = rows::PROVIDER;
const VOICE: &str = rows::VOICE;
const INSTRUCTIONS: &str = rows::INSTRUCTIONS;
const URL: &str = rows::LOCAL_URL;
const MODEL: &str = rows::GEMINI_MODEL;
const OPENAI_KEY: &str = rows::OPENAI_KEY;
const GEMINI_KEY: &str = rows::GEMINI_KEY;
const CODEX_CONSENT: &str = "talk_ai_codex_consent";
const CODEX_FOLDER: &str = "talk_ai_codex_working_dir";
const CHATGPT_PLAN_CONSENT: &str = "talk_ai_chatgpt_plan_consent";
const CHATGPT_PLAN_ACCOUNT: &str = "talk_ai_chatgpt_plan_account";
const CHATGPT_PLAN_MODEL: &str = rows::CHATGPT_PLAN_MODEL;
const CHATGPT_PLAN_TURN: &str = "talk_ai_turn";
const CHATGPT_PLAN_SCREEN_ONCE: &str = "talk_ai_capture_screen_once";

fn single_shot_hint(provider: &str) -> Key {
    if provider == "codex" { text::codex::SCREEN } else { text::chatgpt_plan::SCREEN_ONCE_DESC }
}

fn locked(phase: Phase) -> bool {
    !matches!(phase, Phase::Idle | Phase::Failed)
}

#[derive(Default)]
struct Read {
    slot: RequestSlot,
    value: Value,
    error: Option<String>,
}

impl Read {
    fn poll(&mut self, link: &CoreLink) {
        if let Some(reply) = self.slot.poll(link) {
            match reply.outcome {
                Ok(value) => self.value = value,
                Err(e) => self.error = Some(refusal_words(&e, &reply.endpoint)),
            }
        }
    }

    fn request(&mut self, link: &CoreLink, command: CoreCommand) {
        self.error = None;
        self.value = Value::Null;
        self.slot.send_command(link, command);
    }
}

#[derive(Default)]
pub struct TalkAiPage {
    open: bool,
    proxy: Proxy,
    picker_error: Option<Key>,
    transcript: transcript::Transcript,
    writes: Writes,
    fields: Texts,
    codex_enabled: bool,
    catalog: Read,
    sources: Read,
    openai: Read,
    gemini: Read,
    chatgpt_plan: Read,
    check: Read,
    devices: Read,
    link_failed: Option<String>,
    turn_text: String,
    refreshing: Option<Refresh>,
    route: Route,
    game: String,
    stream: String,
    review: Option<Review>,
    acknowledged: bool,
    source: Option<String>,
    screen_review: Option<ScreenReview>,
    silent: bool,
    replies: replies::Panel,
}

#[derive(PartialEq)]
struct ScreenReview {
    model: String,
    generation: astarot_platform::TalkTarget,
    destination: String,
    source: String,
    interval: i64,
    edge: i64,
    detail: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Route {
    #[default]
    Game,
    Stream,
    Both,
}

impl Route {
    fn choice(self) -> (&'static str, Key) {
        match self {
            Self::Game => ("game", text::output::GAME),
            Self::Stream => ("stream", text::output::STREAM),
            Self::Both => ("both", text::output::BOTH),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Refresh {
    Review,
    Connect,
}

#[derive(PartialEq)]
struct CodexReview {
    grant: TalkCodexStartConsent,
    automatic: bool,
    allowed: bool,
}

#[derive(PartialEq)]
struct Review {
    codex: Option<CodexReview>,
    provider: String,
    destination: String,
    route: Route,
    bindings: Vec<Value>,
    microphone: Option<(String, String)>,
    shared: Vec<String>,
    game: Option<String>,
    stream: Option<String>,
    epoch: u64,
    instructions: String,
    voice: String,
    model: String,
}

fn failure_reason(code: Option<&str>, provider: Option<&str>) -> Key {
    match code {
        Some("talk_unreachable") if provider == Some("vllm_omni") => text::errors_local::TALK_UNREACHABLE,
        Some("asr_capture_stream_create_failed" | "talk_microphone_failed") => text::errors::TALK_MICROPHONE_FAILED,
        Some("talk_session_refused") if provider == Some("gemini") => text::errors_gemini::TALK_SESSION_REFUSED,
        Some("talk_key_required") if provider == Some("gemini") => text::START_NEEDS_GEMINI_KEY,
        Some(code) => Key::find(&format!("talk_ai.errors.{code}"))
            .filter(|key| key.variables().is_empty())
            .unwrap_or(text::output::FAILED),
        None => text::output::FAILED,
    }
}

impl TalkAiPage {
    fn start_problem(&self, review: &Review) -> Option<String> {
        use astarot_i18n::keys::cpui::settings::translation as common;
        let local = review.provider == "vllm_omni";
        if self.writes.has_pending() {
            return Some(common::SAVING.to_string());
        }
        if local && self.fields.text(URL).unwrap_or_default().trim().is_empty() {
            return Some(text::NEEDS_ADDRESS.to_string());
        }
        let fields = [
            (PROVIDER, labels::PROVIDER), (VOICE, labels::VOICE), (INSTRUCTIONS, labels::INSTRUCTIONS),
            (MODEL, text::gemini_model::LABEL), (OPENAI_KEY, text::key::LABEL),
            (GEMINI_KEY, text::key_gemini::LABEL), (URL, text::local_url::LABEL),
        ];
        for (id, label) in fields {
            if id == URL && !local { continue; }
            if self.fields.problem(id).is_some() || self.writes.refusal(id).is_some() {
                return Some(tr!(text::FIX_FIELD, field = label.to_string()).to_string());
            }
            if id == URL && self.fields.text(URL) != Some(&review.destination) {
                return Some(labels::UNSAVED.to_string());
            }
            if self.fields.is_changed(id) {
                return Some(if matches!(id, OPENAI_KEY | GEMINI_KEY) {
                    common::KEY_ENTER.to_string()
                } else {
                    tr!(text::UNSAVED_FIELD, field = label.to_string()).to_string()
                });
            }
        }
        if let Some(codex) = &review.codex {
            if !codex.allowed {
                return Some(text::errors::TALK_CODEX_CONSENT_REQUIRED.to_string());
            }
            if codex.grant.working_dir.is_empty() || self.fields.is_changed(CODEX_FOLDER)
                || self.writes.refusal(CODEX_FOLDER).is_some()
            {
                return Some(text::errors::TALK_CODEX_WORKDIR_INVALID.to_string());
            }
        }
        let key = match review.provider.as_str() {
            "openai" => Some((&self.openai, text::START_NEEDS_KEY)),
            "gemini" => Some((&self.gemini, text::START_NEEDS_GEMINI_KEY)),
            _ => None,
        };
        if let Some((read, missing)) = key {
            if read.slot.is_pending() { return Some(astarot_i18n::keys::common::LOADING.to_string()); }
            if let Some(error) = &read.error { return Some(error.clone()); }
            if read.value["configured"] != true { return Some(missing.to_string()); }
        }
        if review.provider == "gemini" && review.model.is_empty() {
            return Some(text::START_NEEDS_MODEL.to_string());
        }
        if review.provider == "chatgpt_plan" {
            if self.chatgpt_plan.slot.is_pending() {
                return Some(astarot_i18n::keys::common::LOADING.to_string());
            }
            if let Some(error) = &self.chatgpt_plan.error {
                return Some(error.clone());
            }
            if self.chatgpt_plan.value["rate_limited"] == true {
                return Some(text::START_CHATGPT_PLAN_RATE_LIMITED.to_string());
            }
            if self.chatgpt_plan.value["signed_in"] != true {
                return Some(text::START_NEEDS_CHATGPT_PLAN.to_string());
            }
            if self.chatgpt_plan.value["has_direct_scope"] != true {
                return Some(text::START_NEEDS_CHATGPT_PLAN_SCOPE.to_string());
            }
        }
        if review.destination.trim().is_empty() { return Some(text::NEEDS_ADDRESS.to_string()); }
        self.proxy.review.is_some().then(|| text::PROXY_REVIEW.to_string())
    }

    fn read_outputs(&mut self, link: &CoreLink, action: Refresh) {
        self.refreshing = Some(action);
        self.devices.error = None;
        self.devices.slot.send_command(link, CoreCommand::GetVoiceOutputDevices(VoiceOutputDevicesQuery { talk_ai: true }));
    }

    fn reset_answers(&mut self) {
        self.refreshing = None;
        self.route = Route::Game;
        self.game.clear();
        self.stream.clear();
        self.review = None;
        self.acknowledged = false;
    }

    fn answers(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: &CoreLink) -> Option<PageId> {
        use crate::core_link::talk_ai::Consent;
        use text::{consent, output};
        let mut open = None;
        let provider = config.read(keys::TALK_AI_PROVIDER);
        if provider == "codex" && !config.read(keys::EXPERIMENTAL_FEATURES).talk_ai_codex_enabled() {
            self.reset_answers();
            return None;
        }
        let Some(entry) = self
            .catalog
            .value
            .as_array()
            .and_then(|entries| entries.iter().find(|e| e["id"] == provider))
            .cloned()
        else {
            return None;
        };
        let destination = if provider == "vllm_omni" {
            config.read(keys::TALK_AI_LOCAL_URL)
        } else {
            entry["destination"].as_str().unwrap_or_default().to_owned()
        };
        let options = [Route::Game, Route::Stream, Route::Both].map(|r| {
            let (id, label) = r.choice();
            (id.to_owned(), label.to_string())
        });
        if let Some(next) = choice_row(
            ui,
            theme,
            page,
            ChoiceRow {
                blocked: None,
                id: rows::OUTPUT,
                label: output::PURPOSE,
                description: Some(output::ROUTES),
                value: self.route.choice().0,
                options: &options,
                disabled: false,
                refusal: None,
            },
        ) {
            self.route = match next.as_str() {
                "both" => Route::Both,
                "stream" => Route::Stream,
                _ => Route::Game,
            };
            self.refreshing = None;
            self.review = None;
            self.acknowledged = false;
            if self.route == Route::Game { self.stream.clear(); }
            if self.route == Route::Stream { self.game.clear(); }
        }
        use astarot_core::controller::messages::plan::conversation::{selectable, shared_device};
        let local: Vec<_> = self.devices.value["local"].as_array().into_iter().flatten()
            .filter_map(Value::as_str).map(str::to_owned).collect();
        let default = self.devices.value["default"].as_str().unwrap_or_default();
        let mut devices = vec![(String::new(), output::LOCAL.to_string())];
        for item in self.devices.value["devices"].as_array().into_iter().flatten() {
            if let Some(id) = item["id"].as_str().filter(|id| !id.is_empty() && selectable(id)) {
                let name = item["label"].as_str().unwrap_or(id);
                let label = if shared_device(id, &local) { format!("{} · {name}", output::SHARED) } else { name.to_owned() };
                devices.push((id.to_owned(), label));
            }
        }
        for (active, id, label, selected) in [
            (self.route != Route::Stream, rows::GAME_DEVICE, output::GAME_DEVICE, &mut self.game),
            (self.route != Route::Game, rows::STREAM_DEVICE, output::STREAM_DEVICE, &mut self.stream),
        ] {
            if active && let Some(next) = choice_row(ui, theme, page, ChoiceRow {
                blocked: None,
                id, label, description: None, value: selected, options: &devices,
                disabled: devices.len() == 1, refusal: self.devices.error.as_deref(),
            }) {
                self.review = None;
                self.acknowledged = false;
                self.refreshing = None;
                *selected = next;
            }
        }
        // Bind the system choice to the device shown in this review. A later
        // change of default must not redirect an acknowledged answer.
        let game = (self.route != Route::Stream).then_some(if self.game.is_empty() { default } else { &self.game });
        let stream = (self.route != Route::Game).then_some(if self.stream.is_empty() { default } else { &self.stream });
        let shared: Vec<_> = game.into_iter().chain(stream).filter(|id| shared_device(id, &local)).collect();
        let pipewire = self.devices.value["pipewire"] == true;
        let pending = self.devices.slot.is_pending();
        let refreshed = if pending { None } else { self.refreshing.take() };
        let mut bindings = Vec::new();
        let mut blocked = false;
        if self.devices.error.is_some() || !self.devices.value["error"].is_null() {
            blocked = true;
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&output::LIST_FAILED.to_string()} />
            });
        } else if !self.devices.value.is_null() {
            let mut warned_default = false;
            for (id, system, label) in [
                (game, self.game.is_empty(), output::GAME_DEVICE),
                (stream, self.stream.is_empty(), output::STREAM_DEVICE),
            ] {
                let Some(id) = id else { continue };
                let identity = self.devices.value["devices"].as_array()
                    .and_then(|items| items.iter().find(|d| d["id"] == id))
                    .and_then(|device| device.get("identity"));
                if id.is_empty() || !selectable(id) || (pipewire && identity.is_none()) {
                    blocked = true;
                    if system && warned_default { continue; }
                    warned_default |= system;
                    let reason = if system {
                        output::UNAVAILABLE.to_string()
                    } else {
                        tr!(output::SELECTED_MISSING, output = label.to_string()).to_string()
                    };
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Warning} message={&reason} />
                    });
                } else if let Some(identity) = identity {
                    bindings.push(json!({ "system": system, "identity": identity }));
                }
            }
        } else {
            blocked = true;
        }
        let public = !shared.is_empty();
        if public && !blocked {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Warning} message={&output::WARNING.to_string()} />
            });
        }
        let codex = (provider == "codex").then(|| CodexReview {
            grant: TalkCodexStartConsent {
                working_dir: config.read(keys::TALK_AI_CODEX_WORKDIR),
                permission: config.read(keys::TALK_AI_CODEX_PERMISSION),
            },
            automatic: config.read(keys::TALK_AI_CODEX_INPUT_TRIGGER) == "open_mic",
            allowed: config.read(keys::TALK_AI_CODEX_CONSENT),
        });
        let model = config.read(if codex.is_some() { keys::TALK_AI_CODEX_MODEL } else { keys::TALK_AI_GEMINI_MODEL });
        let review = Review {
            codex,
            provider,
            destination,
            route: self.route,
            bindings,
            microphone: link.backend().core().audio_devices().review_microphone(),
            shared: shared.iter().map(|id| (*id).to_owned()).collect(),
            game: game.map(str::to_owned),
            stream: stream.map(str::to_owned),
            epoch: link.backend().core().delivery_epoch(),
            instructions: config.read(keys::TALK_AI_INSTRUCTIONS),
            voice: config.read(keys::TALK_AI_VOICE),
            model,
        };
        if review.microphone.is_none() {
            blocked = true;
            let device = told_with_link(ui, theme, ReadoutTone::Warning, &text::errors::TALK_MICROPHONE_MISSING.to_string(), &open_page(PageId::Device));
            page.tab_stop(&device);
            if device.clicked() {
                open = Some(PageId::Device);
            }
        }
        if let Some(reason) = self.start_problem(&review) {
            blocked = true;
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&reason} />
            });
        }
        if pending {
            segal_cpui::loading_readout(ui, theme, &output::CHECKING.to_string(), 0);
        }
        // Start shows a fresh review. Agree only proceeds if the same review
        // survived the read, including the identity and sharing of both sinks.
        let unchanged = self.review.as_ref() == Some(&review);
        if !unchanged {
            self.acknowledged = false;
        }
        let show_fresh = refreshed == Some(Refresh::Review) || (refreshed == Some(Refresh::Connect) && self.review.is_some());
        if blocked || (!unchanged && !show_fresh) {
            self.review = None;
            self.acknowledged = false;
            if ui.is_dialog_open(REVIEW_DIALOG) {
                ui.close_dialog(REVIEW_DIALOG);
            }
            if let Some(live) = link.talk_failure_for(&review.provider, &review.destination)
                && !(review.codex.is_some() && live.error.as_deref() == Some("talk_codex_auth_required"))
                && !(review.microphone.is_none()
                    && matches!(live.error.as_deref(), Some("talk_microphone_failed" | "talk_microphone_missing")))
            {
                let reason = failure_reason(live.error.as_deref(), Some(&review.provider));
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Failed} message={&reason.to_string()} />
                });
            }
            let start = ui.button(text::START.to_string()).disabled(blocked || pending).response();
            if pending && self.refreshing.is_some() {
                let cancel = ui.button(consent::CANCEL.to_string()).outline().response();
                page.tab_stop(&cancel);
                if cancel.clicked() { self.reset_answers(); }
            }
            if !blocked && !pending {
                page.tab_stop(&start);
                if start.clicked() {
                    self.read_outputs(link, Refresh::Review);
                }
            }
            return open;
        }
        if show_fresh {
            if self.review.is_none() { ui.open_dialog(REVIEW_DIALOG); }
            self.review = Some(review);
        }
        let review = self.review.as_ref().unwrap();
        let Some(microphone) = &review.microphone else { return open };
        let (mut cancelled, mut agreed) = (false, false);
        dialog(ui, theme, REVIEW_DIALOG, &consent::TITLE.to_string(), |ui| {
            if pending { segal_cpui::loading_readout(ui, theme, &output::CHECKING.to_string(), 0); }
            if let Some(codex) = &review.codex {
                use text::codex as cx;
                segal_cpui::view!(ui, theme, {
                    <text class="w-full">{cx::REVIEW.to_string()}</text>
                    <text class="w-full">{format!("{} · {}", cx::FOLDER, codex.grant.working_dir)}</text>
                });
                let access = if codex.grant.permission == "workspace_write" { cx::WRITE } else { cx::READ_ONLY };
                let trigger = if codex.automatic { cx::OPEN_MIC } else { cx::MANUAL };
                segal_cpui::view!(ui, theme, {
                    <text class="w-full">{format!("{access} · {trigger}")}</text>
                });
            } else {
                segal_cpui::view!(ui, theme, {
                    <text class="w-full">{output::SENDS.to_string()}</text>
                });
            }
            let name = entry["name"].as_str().unwrap_or_default();
            let mut route = vec![
                (output::MICROPHONE, microphone.1.clone()),
                (output::REVIEW_AI, format!("{name} · {}", review.destination)),
            ];
            let mut outputs = Vec::new();
            for (purpose, device) in [(output::GAME, game), (output::STREAM, stream)] {
                if let Some(id) = device {
                    let label = devices.iter().find(|(key, _)| key == id).map_or(id, |(_, name)| name.as_str());
                    outputs.push(format!("{purpose} · {label}"));
                }
            }
            if !outputs.is_empty() {
                let title = if outputs.len() == shared.len() { output::REVIEW_OUTPUTS } else { output::REVIEW_DEVICES };
                route.push((title, outputs.join("\n")));
            }
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        for (index, (title, value)) in route.into_iter().enumerate() {
                            if index > 0 {
                                segal_cpui::view!(ui, theme, {
                                    <text>{"↓"}</text>
                                });
                            }
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full p-sm gap-xs bg-surface rounded-control">
                                    <text class="text-secondary text-description">{title.to_string()}</text>
                                    <text class="w-full">{value}</text>
                                </col>
                            });
                        }
                    }
                </col>
            });
            if review.provider == "chatgpt_plan" {
                segal_cpui::view!(ui, theme, {
                    <text class="w-full">{text::chatgpt_plan::CONSENT_NOTE.to_string()}</text>
                });
            } else if entry["cloud"] == true {
                segal_cpui::view!(ui, theme, {
                    <text class="w-full">{consent::CLOUD.to_string()}</text>
                });
            }
            // Only a permission already present at frame start can enable Start.
            let can_start = !public || self.acknowledged;
            if public {
                ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.xsmall).bg(segal_cpui::tint_over(theme.palette.warning_tint, theme.palette.surface)).rounded(theme.radii.control).children(|ui| {
                    let step = if self.acknowledged { output::START_STEP } else { output::PERMISSION_STEP };
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{step.to_string()}</text>
                    });
                    let ack = ui.key("share-answers", |ui| {
                        ui.button(output::ACKNOWLEDGE.to_string()).outline().disabled(self.acknowledged).response()
                    });
                    if !self.acknowledged && ack.clicked() {
                        self.acknowledged = true;
                        ui.request_repaint();
                    }
                });
            }
            crate::confirm::answers(ui, theme, |ui| {
                let cancel = ui.button(consent::CANCEL.to_string()).outline().response();
                focus_when_shown(ui, &cancel);
                cancelled = cancel.clicked();
                if can_start {
                    let agree = ui.key("start-conversation", |ui| ui.button(consent::AGREE.to_string()).primary().disabled(pending).response());
                    agreed = !cancelled && !pending && agree.clicked();
                }
            });
        });
        if !ui.is_dialog_open(REVIEW_DIALOG) {
            // Dismissal also wins over a device refresh reply arriving in the same frame.
            self.review = None;
            self.acknowledged = false;
            self.refreshing = None;
        } else if cancelled {
            ui.close_dialog(REVIEW_DIALOG);
            self.reset_answers();
        } else if agreed && !show_fresh {
            self.read_outputs(link, Refresh::Connect);
        } else if (!public || self.acknowledged)
            && unchanged && refreshed == Some(Refresh::Connect)
        {
            ui.close_dialog(REVIEW_DIALOG);
            link.start_talk_ai(Consent::Planned {
                codex: review.codex.as_ref().map(|cx| &cx.grant),
                provider: &review.provider,
                destination: &review.destination,
                game, stream, confirmed: shared, local: &local, bindings: &review.bindings, microphone,
                epoch: review.epoch,
            });
            self.reset_answers();
        }
        open
    }

    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    pub fn left(&mut self, link: Option<&CoreLink>) {
        if !std::mem::take(&mut self.open) {
            return;
        }
        if let Some(link) = link {
            link.cancel_unsubmitted_talk();
        }
        for (id, value) in self.fields.take_left() {
            self.save(link, id, value);
        }
        self.fields.forget(OPENAI_KEY);
        self.fields.forget(GEMINI_KEY);
        self.check = Read::default();
        self.link_failed = None;
        self.turn_text.clear();
        self.reset_answers();
        self.source = None;
        self.proxy = Proxy::default();
        self.screen_review = None;
        self.transcript = Default::default();
        self.replies = Default::default();
    }

    fn poll(&mut self, link: &CoreLink) {
        self.writes.poll(link);
        if !self.open {
            self.devices = Read::default();
            self.devices.slot.send_command(link, CoreCommand::GetVoiceOutputDevices(VoiceOutputDevicesQuery { talk_ai: true }));
            self.sources.request(link, CoreCommand::GetTalkAiScreenSources);
        }
        let codex_enabled = link.backend().core().config().read(keys::EXPERIMENTAL_FEATURES).talk_ai_codex_enabled();
        if !self.open || self.codex_enabled != codex_enabled || self.writes.take_ended(rows::LOCAL_VISION) {
            self.codex_enabled = codex_enabled;
            self.catalog.request(link, CoreCommand::GetTalkAiCatalog);
        }
        self.devices.poll(link);
        self.catalog.poll(link);
        self.sources.poll(link);
        for (id, slot, read) in [
            (OPENAI_KEY, TalkAiKeySlot::OpenAi, &mut self.openai),
            (GEMINI_KEY, TalkAiKeySlot::Gemini, &mut self.gemini),
        ] {
            if self.writes.take_ended(id) || !self.open {
                if id == OPENAI_KEY {
                    self.proxy.invalidate();
                }
                read.request(link, CoreCommand::GetTalkAiAuthKey(slot));
            }
            read.poll(link);
        }
        if !self.open
            || self.writes.take_ended(CHATGPT_PLAN_ACCOUNT)
            || self.writes.take_ended(CHATGPT_PLAN_CONSENT)
            || self.writes.take_ended(CHATGPT_PLAN_MODEL)
        {
            self.chatgpt_plan.request(link, CoreCommand::GetTalkAiChatgptPlanStatus);
            self.catalog.request(link, CoreCommand::GetTalkAiCatalog);
        }
        self.chatgpt_plan.poll(link);
        if self.writes.take_ended(CHATGPT_PLAN_TURN) && self.writes.refusal(CHATGPT_PLAN_TURN).is_none() {
            self.turn_text.clear();
        }
        let _ = self.writes.take_ended(CHATGPT_PLAN_SCREEN_ONCE);
        // Keep rejected text editable. Only a successful write replaces it
        // with the core's saved value. Secrets are erased on submission.
        for id in [URL, MODEL, VOICE, INSTRUCTIONS, CODEX_FOLDER] {
            if self.writes.take_ended(id) && self.writes.refusal(id).is_none() {
                self.fields.sent(id);
            }
        }
        self.check.poll(link);
        self.open = true;
    }

    fn save(&mut self, link: Option<&CoreLink>, id: &'static str, value: String) {
        let Some(link) = link.filter(|link| !locked(link.talk_ai().phase)) else { return };
        if matches!(id, OPENAI_KEY | GEMINI_KEY) && value.trim().is_empty() {
            return;
        }
        if id == VOICE && self.writes.is_pending(PROVIDER) {
            return;
        }
        if id == proxy::NAMES {
            let names = proxy::names(&value);
            if names.len() > 5 {
                self.fields.set_problem(id, Some(tr!(text::proxy::names::errors::OVER_LIMIT, count = names.len()).to_string()));
                return;
            }
            self.writes.send_command(
                link,
                id,
                CoreCommand::SetTalkAiProxyNames(Option::<ProxyNamesInput>::from_request(&json!(names))),
            );
            return;
        }
        if matches!(id, INSTRUCTIONS | proxy::NOTE) {
            let count = value.chars().count();
            if count > 1000 {
                let error = if id == proxy::NOTE { text::proxy::instructions::errors::TOO_LONG } else { text::instructions::errors::TOO_LONG };
                self.fields.set_problem(id, Some(error.message().arg("count", count.to_string()).to_string()));
                return;
            }
        }
        let payload = json!(value);
        let command = match id {
            CODEX_FOLDER => CoreCommand::SetTalkAiCodexWorkingDir(Option::<TalkAiCodexWorkdirInput>::from_request(&payload)),
            URL => CoreCommand::SetTalkAiLocalUrl(Option::<TalkAiLocalUrlInput>::from_request(&payload)),
            MODEL => CoreCommand::SetTalkAiGeminiModel(Option::<TalkAiModelInput>::from_request(&payload)),
            VOICE => CoreCommand::SetTalkAiVoice(Option::<TalkAiVoiceInput>::from_request(&payload)),
            INSTRUCTIONS => CoreCommand::SetTalkAiInstructions(Option::<TalkAiInstructionsInput>::from_request(&payload)),
            OPENAI_KEY => CoreCommand::SetTalkAiAuthKey {
                slot: TalkAiKeySlot::OpenAi,
                input: Option::<TalkAiKeyInput>::from_request(&payload),
            },
            GEMINI_KEY => CoreCommand::SetTalkAiAuthKey {
                slot: TalkAiKeySlot::Gemini,
                input: Option::<TalkAiKeyInput>::from_request(&payload),
            },
            proxy::NOTE => CoreCommand::SetTalkAiProxyInstructions(Option::<TalkAiProxyInstructionsInput>::from_request(&payload)),
            proxy::MODEL => CoreCommand::SetTalkAiProxyModel(Option::<TalkAiProxyModelInput>::from_request(&payload)),
            proxy::URL => CoreCommand::SetTalkAiProxyLocalUrl(Option::<TalkAiProxyLocalUrlInput>::from_request(&payload)),
            _ => return,
        };
        if self.writes.send_command(link, id, command) && matches!(id, OPENAI_KEY | GEMINI_KEY) {
            self.fields.sent(id);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, dialogs: &dyn astarot_platform::DialogService, urls: &dyn astarot_platform::UrlOpener) -> Option<PageId> {
        let mut open = None;
        let ready = link.filter(|link| link.is_ready());
        if let Some(link) = ready {
            self.poll(link);
        } else {
            self.left(link);
        }
        let link = ready;
        let windows = config.environment().platform == astarot_core::config::Platform::Windows;
        let busy = link.is_some_and(|link| locked(link.talk_ai().phase));
        let edit = link.filter(|_| !busy);
        if busy {
            self.reset_answers();
            self.fields = Texts::default();
            self.check = Read::default();
        }
        let proxy_enabled = config.read(keys::EXPERIMENTAL_FEATURES).talk_ai_proxy_enabled();
        if !proxy_enabled {
            self.transcript = Default::default();
        }
        if busy || !proxy_enabled {
            self.proxy = Proxy::default();
        }
        page.section(ui, sections::TALK_AI, |ui, page| {
            let lead_hint = text::LEAD.to_string();
            setting_group_with_hint(ui, theme, &text::providers::TITLE.to_string(), Some(&lead_hint), |ui| {
                if busy {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Warning} message={&text::LOCKED.to_string()} />
                    });
                }
                if let Some(error) = &self.catalog.error {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Failed} message={error} />
                    });
                } else if let Some(items) = self.catalog.value.as_array() {
                    let options: Vec<_> = items
                        .iter()
                        .filter_map(|item| Some((item["id"].as_str()?.to_owned(), item["name"].as_str()?.to_owned())))
                        .collect();
                    let selected = config.read(keys::TALK_AI_PROVIDER);
                    if let Some(next) = choice_row(
                        ui,
                        theme,
                        page,
                        ChoiceRow {
                            blocked: None,
                            id: PROVIDER,
                            label: labels::PROVIDER,
                            description: Some(text::providers::INTRO),
                            value: &selected,
                            options: &options,
                            disabled: edit.is_none() || self.writes.is_pending(PROVIDER) || self.writes.is_pending(VOICE),
                            refusal: self.writes.refusal(PROVIDER),
                        },
                    ) && let Some(link) = edit
                        && self.writes.send_command(
                            link,
                            PROVIDER,
                            CoreCommand::SetTalkAiProvider(Option::<TalkAiProviderInput>::from_request(&json!(next))),
                        )
                    {
                        // The core clears the voice with the provider change. Never submit
                        // the previous voice on focus loss in this same frame.
                        self.fields.forget(VOICE);
                        self.writes.clear_refusal(VOICE);
                    }
                } else {
                    segal_cpui::loading_readout(ui, theme, &text::providers::LOADING.to_string(), 2);
                }
            });
            if config.read(keys::TALK_AI_PROVIDER) == "codex" {
                if config.read(keys::EXPERIMENTAL_FEATURES).talk_ai_codex_enabled() {
                    self.codex_section(ui, theme, page, config, edit, busy);
                } else {
                    let jump = told_with_link(ui, theme, ReadoutTone::Warning, &text::errors::TALK_CODEX_DISABLED.to_string(), &open_page(PageId::ExperimentalFeatures));
                    page.tab_stop(&jump);
                    if jump.clicked() { open = Some(PageId::ExperimentalFeatures); }
                }
            }
            let local_hint = self
                .catalog
                .value
                .as_array()
                .and_then(|items| items.iter().find(|item| item["id"] == "vllm_omni"))
                .and_then(|local| {
                    let model = local["recommended_model"].as_str()?;
                    let minimum = local["minimum_gpu_memory_gib"].as_u64()?;
                    let recommended = local["recommended_gpu_memory_gib"].as_u64()?;
                    let memory = tr!(text::fact::GPU_VALUE, minimum = minimum.to_string(), recommended = recommended.to_string()).to_string();
                    Some(tr!(labels::HARDWARE, model = model, memory = memory).to_string())
                });
            setting_group_with_hint(ui, theme, &text::providers::group::LOCAL.to_string(), local_hint.as_deref(), |ui| {
                let url = config.read(keys::TALK_AI_LOCAL_URL);
                self.field(ui, theme, page, edit, URL, text::local_url::LABEL, text::local_url::DESC, &url, Some(example_placeholder("ws://127.0.0.1:8000/v1/realtime")));
                self.connection(ui, theme, page, edit, &url);
                switch_row(
                    ui,
                    theme,
                    page,
                    &mut self.writes,
                    edit,
                    SwitchRow {
                        id: rows::LOCAL_VISION,
                        name: "talk_ai_local_vision",
                        label: labels::VISION,
                        description: Some(if windows { text::WINDOWS_SCREEN } else { text::local_vision::DESC }),
                        on: config.read(keys::TALK_AI_LOCAL_VISION),
                        blocked: windows.then(|| text::WINDOWS_SCREEN.to_string()).as_deref(),
                    },
                );
            });
            let api_hint = format!("{}\n{}", text::providers::group_help::API, text::fact::DIRECT_CLIENT);
            setting_group_with_hint(ui, theme, &text::providers::group::API.to_string(), Some(&api_hint), |ui| {
                self.field(ui, theme, page, edit, OPENAI_KEY, text::key::LABEL, text::key::DESC, "", None);
                self.field(ui, theme, page, edit, GEMINI_KEY, text::key_gemini::LABEL, text::key_gemini::DESC, "", None);
                self.field(
                    ui,
                    theme,
                    page,
                    edit,
                    MODEL,
                    text::gemini_model::LABEL,
                    text::gemini_model::DESC,
                    &config.read(keys::TALK_AI_GEMINI_MODEL),
                    Some(placeholder_text::TALK_AI_GEMINI_MODEL.to_string()),
                );
            });
            self.chatgpt_plan_section(ui, theme, page, config, edit, urls);
            segal_cpui::view!(ui, theme, {
                <setting_group title={&text::behavior::TITLE.to_string()}>
                    {
                        self.field(ui, theme, page, edit, VOICE, labels::VOICE, text::voice::DESC, &config.read(keys::TALK_AI_VOICE), Some(text::voice::DEFAULT.to_string()));
                        self.field(
                            ui,
                            theme,
                            page,
                            edit,
                            INSTRUCTIONS,
                            labels::INSTRUCTIONS,
                            text::instructions::DESC,
                            &config.read(keys::TALK_AI_INSTRUCTIONS),
                            Some(placeholder_text::TALK_AI_INSTRUCTIONS.to_string()),
                        );
                    }
                </setting_group>
            });
            if let Some(link) = edit {
                open = open.or(self.answers(ui, theme, page, config, link));
            } else if let Some(link) = link {
                use astarot_platform::TalkAction;
                let live = link.talk_ai();
                if live.mode == Some(crate::core_link::talk_ai::Mode::Direct) {
                    if matches!(live.phase, Phase::Starting | Phase::Connecting) {
                        let name = live.provider_name.as_deref().or_else(|| {
                            self.catalog.value.as_array()?.iter()
                                .find(|item| item["id"].as_str() == live.provider_id.as_deref())?["name"].as_str()
                        }).or(live.provider_id.as_deref()).unwrap_or_default();
                        let state = if live.phase == Phase::Starting {
                            tr!(text::status::STARTING, name = name).to_string()
                        } else {
                            tr!(text::status::CONNECTING, name = name).to_string()
                        };
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&state} />
                        });
                        let stop = ui.button(text::STOP.to_string()).outline().response();
                        page.tab_stop(&stop);
                        if stop.clicked() { link.control_talk_ai(TalkAction::Stop, live.generation); }
                    }
                    for (action, label) in [(TalkAction::Interrupt, text::INTERRUPT), (TalkAction::EndTurn, text::END_TURN)] {
                        if live.allows(action) {
                            let button = ui.button(label.to_string()).outline().response();
                            page.tab_stop(&button);
                            if button.clicked() {
                                link.control_talk_ai(action, live.generation);
                            }
                        }
                    }
                    if live.phase == Phase::Ready && matches!(live.provider_id.as_deref(), Some("chatgpt_plan" | "codex")) {
                        self.turn_controls(ui, theme, page, link, live.session_id, live.pending_screen_shot);
                    }
                }
            }
        });
        if proxy_enabled && let Some(link) = link {
            page.section(ui, sections::TALK_AI_PROXY, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&text::proxy::TITLE.to_string()}>
                        {
                            let view = link.talk_ai();
                            if view.mode == Some(crate::core_link::talk_ai::Mode::Proxy) {
                                proxy::status(ui, theme, &view);
                            } else if locked(view.phase) {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Info} message={&text::proxy::OTHER_OPEN.to_string()} />
                                });
                            }
                            if !locked(view.phase) {
                                open = open.or(self.proxy_settings(ui, theme, page, config, link));
                            }
                        }
                    </setting_group>
                });
                self.transcript.show(ui, theme, page, link);
            });
        }
        let provider = config.read(keys::TALK_AI_PROVIDER);
        let vision = self.catalog.value.as_array().is_some_and(|items| items.iter()
            .any(|e| e["id"] == provider && e["vision"] == true));
        if windows {
            self.screen_review = None;
        } else {
            page.section(ui, sections::TALK_AI_SCREEN, |ui, page| {
                if !vision || (provider == "vllm_omni" && !config.read(keys::TALK_AI_LOCAL_VISION)) {
                    self.screen_review = None;
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Info} message={&text::badge::VOICE_ONLY.to_string()} />
                    });
                } else {
                    self.screen(ui, theme, page, config, link);
                }
            });
        }
        page.section(ui, sections::TALK_AI_AVATAR, |ui, page| {
            self.avatar(ui, theme, page, config, edit, dialogs);
        });
        open
    }

    #[allow(clippy::too_many_arguments)]
    fn field(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        edit: Option<&CoreLink>,
        id: &'static str,
        label: Key,
        description: Key,
        saved: &str,
        placeholder: Option<String>,
    ) {
        let key = match id {
            OPENAI_KEY => Some(&self.openai),
            GEMINI_KEY => Some(&self.gemini),
            _ => None,
        };
        // A key field is always drawn empty, so its placeholder is the one thing that says
        // whether typing adds a key or replaces the saved one. Only this row knows which.
        let placeholder = match key { Some(read) => Some(key_placeholder(read.value["configured"] == true, None)), None => placeholder };
        let pending = self.writes.is_pending(id);
        let disabled =
            edit.is_none() || (id == VOICE && self.writes.is_pending(PROVIDER)) || key.is_some_and(|read| read.slot.is_pending());
        let name = label.to_string();
        let hint = description.to_string();
        let (mut focused, mut submitted, mut remove) = (false, false, false);
        page.row(ui, id, 0.0, |ui, page| {
            setting_row_with_focus(ui, theme, &name, Some(&hint), |ui| {
                segal_cpui::view!(ui, theme, {
                    <col class="w-full gap-xs">
                        {
                            let spec = TextSpec { blocked: None, range: None, id, name: &name, description: Some(&hint), saved, placeholder: placeholder.as_deref(), width: None, disabled, pending };
                            (focused, submitted) = if matches!(id, INSTRUCTIONS | proxy::NOTE) {
                                multiline_field(ui, page, &mut self.fields, spec)
                            } else {
                                text_field_with(ui, page, &mut self.fields, spec, key.is_some())
                            };
                            if let Some(read) = key {
                                let configured = read.value["configured"] == true;
                                if let Some(error) = &read.error {
                                    said_under(ui, theme, None, Some(error));
                                } else if !read.slot.is_pending() {
                                    let state = if !configured {
                                        text::key::NONE
                                    } else if read.value["stored"] == true {
                                        text::key::STORED
                                    } else {
                                        text::key::MEMORY
                                    };
                                    segal_cpui::view!(ui, theme, {
                                        <text class="w-full">{state.to_string()}</text>
                                    });
                                }
                                if configured {
                                    let words = text::key::REMOVE.to_string();
                                    remove = self.fields.delete_key(ui, page, id, &name, &words, disabled || pending).0;
                                }
                            }
                            if key.is_none() && !pending && self.fields.text(id) == Some(saved) {
                                self.writes.clear_refusal(id);
                            }
                            let problem = match (id, self.writes.refusal_code(id)) {
                                (proxy::NAMES, Some("talk_settings_invalid")) => Some(text::proxy::names::errors::TALK_SETTINGS_INVALID),
                                (proxy::MODEL, Some("talk_settings_invalid")) => Some(text::proxy::model::errors::TALK_SETTINGS_INVALID),
                                (proxy::NOTE, Some("talk_settings_invalid")) => Some(text::proxy::instructions::errors::TALK_SETTINGS_INVALID),
                                (proxy::URL, Some("talk_settings_invalid")) => Some(text::proxy::local_url::errors::TALK_SETTINGS_INVALID),
                                (MODEL, Some("talk_settings_invalid")) => Some(text::gemini_model::errors::TALK_SETTINGS_INVALID),
                                (VOICE, Some("talk_settings_invalid")) => Some(text::voice::errors::TALK_SETTINGS_INVALID),
                                (INSTRUCTIONS, Some("talk_settings_invalid")) => Some(text::instructions::errors::TALK_SETTINGS_INVALID),
                                _ => None,
                            }
                            .map(|key| key.to_string());
                            said_under(ui, theme, None, self.fields.problem(id).or(problem.as_deref()).or(self.writes.refusal(id)));
                        }
                    </col>
                });
                focused
            });
        });
        if remove && let Some(link) = edit {
            self.fields.focus(ui, id);
            self.fields.forget(id);
            let slot = if id == GEMINI_KEY { TalkAiKeySlot::Gemini } else { TalkAiKeySlot::OpenAi };
            self.writes.send_command(link, id, CoreCommand::SetTalkAiAuthKey { slot, input: Some(TalkAiKeyInput::Clear) });
        } else if let Some(value) = self.fields.settle(id, saved, focused, submitted)
            && !disabled
            && (key.is_none() || !pending)
        {
            self.save(edit, id, value);
            ui.request_repaint();
        }
    }

    fn connection(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, edit: Option<&CoreLink>, url: &str) {
        let dirty = self.fields.text(URL) != Some(url) || self.writes.is_pending(URL);
        if dirty {
            self.check = Read::default();
        }
        let pending = self.check.slot.is_pending();
        let disabled = edit.is_none() || dirty || pending;
        let check_label = connection_check::BUTTON_LABEL.to_string();
        let mut clicked = false;
        setting_row_trailing(ui, theme, &check_label, None, TrailingControl::Button, |ui| {
            let mut style = ui.theme();
            let side = style.control_height_sm;
            style.spacing = 0.0;
            let button = ui.with_theme(style, |ui| {
                ui.button("")
                    .w(side)
                    .icon(IconName::Refresh)
                    .icon_only()
                    .small()
                    .outline()
                    .disabled(disabled)
                    .aria_label(&check_label)
                    .tooltip(&check_label)
                    .response()
            });
            if !disabled {
                page.tab_stop(&button);
                clicked = button.clicked();
            }
            button.focused()
        }, |_| {});
        if clicked && let Some(link) = edit {
            self.check.request(link, CoreCommand::CheckTalkAiLocalServer);
        }
        if let Some(error) = &self.check.error {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={error} />
            });
        } else {
            let state = if dirty {
                labels::UNSAVED
            } else if self.check.slot.is_pending() {
                text::state::CHECKING
            } else if self.check.value["destination"] != url {
                text::state::ADDRESS_SET
            } else if self.check.value["answered"] == true {
                text::state::ANSWERED
            } else {
                text::state::NO_ANSWER
            };
            if state == text::state::NO_ANSWER {
                let reason = match self.check.value["error"].as_str() {
                    Some("talk_unreachable") => text::errors_local::TALK_UNREACHABLE,
                    Some("talk_endpoint_not_found") => text::errors::TALK_ENDPOINT_NOT_FOUND,
                    Some("talk_handshake_refused") => text::errors::TALK_HANDSHAKE_REFUSED,
                    _ => state,
                };
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Failed} message={&reason.to_string()} />
                });
            } else {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Info} message={&state.to_string()} />
                });
            }
        }
    }

    fn screen(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let live = link.map(|l| l.talk_ai()).unwrap_or_default();
        let edit = link.filter(|_| !locked(live.phase));
        use crate::settings::talk_ai::source_label;
        use text::screen::{self, detail, interval, long_edge, source};
        let screen_hint = screen::INTRO.to_string();
        setting_group_with_hint(ui, theme, &screen::TITLE.to_string(), Some(&screen_hint), |ui| {
            if let Some(error) = &self.sources.error {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Failed} message={error} />
                });
            }
            let options: Vec<_> = ["window", "vr", "monitor"]
                .into_iter()
                .filter(|id| self.sources.value.as_array().is_some_and(|sources| sources.iter().any(|v| v == id)))
                .filter_map(|id| Some((id.to_owned(), source_label(id)?.to_string())))
                .collect();
            if let Some(id) = &live.screen_source {
                self.source = Some(id.clone());
            }
            if !options.iter().any(|(id, _)| Some(id) == self.source.as_ref()) {
                self.source = options.first().map(|(id, _)| id.clone());
                self.screen_review = None;
            }
            if let Some(selected) = &self.source
                && let Some(next) = choice_row(
                    ui,
                    theme,
                    page,
                    ChoiceRow {
                        blocked: None,
                        id: rows::SCREEN_SOURCE,
                        label: source::LABEL,
                        description: Some(source::DESC),
                        value: selected,
                        options: &options,
                        disabled: edit.is_none() && !live.can_share(),
                        refusal: None,
                    },
                )
            {
                self.source = Some(next);
            }
            let ms = config.read(keys::TALK_AI_SCREEN_INTERVAL_MS);
            let px = config.read(keys::TALK_AI_SCREEN_LONG_EDGE);
            let provider = config.read(keys::TALK_AI_PROVIDER);
            let single_shot = matches!(provider.as_str(), "chatgpt_plan" | "codex");
            let intervals = numbers(ms, [500, 1000, 2000, 5000, 10000], |v| {
                let key = if v == 1000 { interval::DEFAULT } else { interval::VALUE };
                key.message().arg("seconds", (v as f64 / 1000.0).to_string()).to_string()
            });
            let edges = numbers(px, [512, 768, 1024, 1536, 2048], |v| {
                let key = if v == 1024 { long_edge::DEFAULT } else { long_edge::VALUE };
                key.message().arg("px", v.to_string()).to_string()
            });
            if single_shot {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Info} message={&single_shot_hint(&provider).to_string()} />
                });
            }
            for (id, label, desc, value, options) in [
                (rows::SCREEN_INTERVAL_MS, labels::INTERVAL, interval::DESC, ms.to_string(), intervals),
                (rows::SCREEN_LONG_EDGE, labels::SIZE, long_edge::DESC, px.to_string(), edges),
                (
                    rows::SCREEN_DETAIL,
                    labels::DETAIL,
                    detail::DESC,
                    config.read(keys::TALK_AI_SCREEN_DETAIL),
                    vec![
                        ("auto".into(), detail::AUTO.to_string()),
                        ("low".into(), detail::LOW.to_string()),
                        ("high".into(), detail::HIGH.to_string()),
                    ],
                ),
            ] {
                if single_shot && id == rows::SCREEN_INTERVAL_MS {
                    continue;
                }
                if let Some(next) = choice_row(
                    ui,
                    theme,
                    page,
                    ChoiceRow {
                        blocked: None,
                        id,
                        label,
                        description: Some(desc),
                        value: &value,
                        options: &options,
                        disabled: edit.is_none() || self.writes.is_pending(id),
                        refusal: self.writes.refusal(id),
                    },
                ) && let Some(link) = edit
                {
                    let data = next.parse::<i64>().map(Value::from).unwrap_or(Value::String(next));
                    let command = match id {
                        rows::SCREEN_INTERVAL_MS => CoreCommand::SetTalkAiScreenIntervalMs(Option::<TalkAiScreenIntervalMsInput>::from_request(&data)),
                        rows::SCREEN_LONG_EDGE => CoreCommand::SetTalkAiScreenLongEdge(Option::<TalkAiScreenLongEdgeInput>::from_request(&data)),
                        rows::SCREEN_DETAIL => CoreCommand::SetTalkAiScreenDetail(Option::<TalkAiScreenDetailInput>::from_request(&data)),
                        _ => continue,
                    };
                    self.writes.send_command(link, id, command);
                }
            }
            if let Some(link) = link {
                self.screen_controls(ui, theme, page, config, link);
            }
        });
    }

    fn screen_controls(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: &CoreLink) {
        use text::screen;
        let live = link.talk_ai();
        if live.phase != Phase::Ready || live.screen_source.is_none() { self.replies = Default::default(); }
        if !live.can_share() {
            self.screen_review = None;
            if live.phase == Phase::Ready && live.screen_source.is_some() {
                let stop = ui.button(screen::STOP.to_string()).outline().response();
                page.tab_stop(&stop);
                if stop.clicked() {
                    link.control_talk_ai(astarot_platform::TalkAction::Stop, live.generation);
                }
                if let Some(id) = live.session_id {
                    self.replies.show(ui, page, link, id);
                }
            } else if live.phase == Phase::Failed {
                use astarot_core::errors::UiErrorCode;
                use text::errors;
                let reason = match live.error.as_deref().and_then(UiErrorCode::from_wire) {
                    Some(UiErrorCode::TalkScreenCancelled) => errors::TALK_SCREEN_CANCELLED,
                    Some(UiErrorCode::TalkWindowUnavailable) => errors::TALK_WINDOW_UNAVAILABLE,
                    Some(UiErrorCode::TalkMonitorUnavailable) => errors::TALK_MONITOR_UNAVAILABLE,
                    Some(UiErrorCode::TalkVrUnavailable) => errors::TALK_VR_UNAVAILABLE,
                    Some(UiErrorCode::TalkScreenWorker) => errors::TALK_SCREEN_WORKER,
                    Some(UiErrorCode::TalkScreenEncodeFailed) => errors::TALK_SCREEN_ENCODE_FAILED,
                    _ => return,
                };
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Warning} message={&reason.to_string()} />
                });
            }
            return;
        }
        let provider = config.read(keys::TALK_AI_PROVIDER);
        let Some(entry) = self.catalog.value.as_array().and_then(|items| {
            items.iter().find(|e| e["id"] == provider && e["vision"] == true)
        }).filter(|_| live.provider_id.as_ref() == Some(&provider)) else {
            self.screen_review = None;
            return;
        };
        let destination = if provider == "vllm_omni" {
            config.read(keys::TALK_AI_LOCAL_URL)
        } else {
            entry["destination"].as_str().unwrap_or_default().to_owned()
        };
        let Some(source) = self.source.as_ref() else { return };
        let Some(label) = crate::settings::talk_ai::source_label(source) else { return };
        let ms = config.read(keys::TALK_AI_SCREEN_INTERVAL_MS);
        let px = config.read(keys::TALK_AI_SCREEN_LONG_EDGE);
        let review = ScreenReview {
            model: config.read(keys::TALK_AI_GEMINI_MODEL),
            generation: live.generation, destination, source: source.clone(), interval: ms, edge: px,
            detail: config.read(keys::TALK_AI_SCREEN_DETAIL),
        };
        if review.destination.is_empty() {
            self.screen_review = None;
            return;
        }
        let single_shot = entry["vision_mode"] == "single_shot";
        let opening = self.screen_review.as_ref() != Some(&review);
        if opening {
            self.screen_review = None;
            let button_label = if single_shot { text::chatgpt_plan::SCREEN_ONCE } else { screen::START };
            let start = ui.button(button_label.to_string()).outline().response();
            page.tab_stop(&start);
            if !start.clicked() { return; }
            self.silent = false;
            self.screen_review = Some(review);
        }
        let Some(review) = &self.screen_review else { return };
        use text::screen_consent as consent;
        segal_cpui::view!(ui, theme, {
            <text class="w-full">{consent::TITLE.to_string()}</text>
        });
        ui.text(tr!(consent::WHAT, name = entry["name"].as_str().unwrap_or_default()).to_string()).w_fill();
        segal_cpui::view!(ui, theme, {
            <text class="w-full">{review.destination.clone()}</text>
            <text class="w-full">{format!("{} · {label}", consent::SOURCE)}</text>
        });
        let selected = provider == "gemini" && source == "window";
        let model = &review.model;
        if single_shot {
            ui.text(single_shot_hint(&provider).to_string()).w_fill();
        } else if selected {
            use text::reply;
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{model.clone()}</text>
            });
            ui.text(tr!(reply::FRAMES, seconds = (ms.max(1000) as f64 / 1000.).to_string())).w_fill();
            let toggle = ui.button(if self.silent {reply::REVOKE} else {reply::SILENT}.to_string()).outline().response();
            page.tab_stop(&toggle);
            if toggle.clicked() { self.silent = !self.silent; }
        } else {
            ui.text(tr!(consent::PICTURES, seconds = (ms as f64 / 1000.).to_string(), px = px.to_string()).to_string()).w_fill();
        }
        if source == "monitor" {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{consent::MONITOR.to_string()}</text>
            });
        }
        if crate::settings::talk_ai::uses_picker() && source != "vr" {
            let pick = if source == "monitor" { consent::PICK_MONITOR } else { consent::PICK_WINDOW };
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{pick.to_string()}</text>
                <text class="w-full">{consent::CANCEL_PICKER.to_string()}</text>
            });
        }
        if review.destination.starts_with("ws://") && !astarot_core::net_policy::is_loopback_url(&review.destination) {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{consent::UNENCRYPTED.to_string()}</text>
            });
        }
        if !single_shot {
            segal_cpui::view!(ui, theme, {
                <text class="w-full">{consent::STOP_VALUE.to_string()}</text>
            });
        }
        let cancel = ui.key("cancel_screen", |ui| ui.button(text::consent::CANCEL.to_string()).outline().response());
        page.tab_stop(&cancel);
        if opening { ui.focus(&cancel); }
        if cancel.clicked() {
            self.screen_review = None;
            return;
        }
        let agree_label = if single_shot { text::chatgpt_plan::SCREEN_ONCE_AGREE } else { consent::AGREE };
        let agree = ui.key("share_screen", |ui| ui.button(agree_label.to_string()).primary().response());
        page.tab_stop(&agree);
        if !opening && agree.clicked() {
            if single_shot {
                if let Some(session_id) = live.session_id {
                    let payload = json!({
                        "session_id": session_id,
                        "destination": review.destination,
                        "source": source,
                        "consent": { "screen": true },
                        "indicator_visible": true,
                    });
                    self.writes.send_command(
                        link,
                        CHATGPT_PLAN_SCREEN_ONCE,
                        CoreCommand::CaptureTalkAiScreenOnce(TalkAiScreenStartRequest::from_request(&payload)),
                    );
                }
            } else {
                let grant = selected.then(|| json!({"model":model,"node":"talk.screen","protocol":"gemini-live-v1beta",
                    "version":config.environment().version,"silent":self.silent}));
                link.confirm_screen(review.generation, &review.destination, source, grant);
            }
            self.screen_review = None;
        }
        said_under(ui, theme, None, self.writes.refusal(CHATGPT_PLAN_SCREEN_ONCE));
    }

    fn codex_section(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, edit: Option<&CoreLink>, busy: bool) {
        use text::codex as cx;
        setting_group_with_hint(ui, theme, &cx::TITLE.to_string(), Some(&cx::DESC.to_string()), |ui| {
            // The local CLI checks the account only at start. An idle session has no sign-in result.
            if !busy {
                segal_cpui::view!(ui, theme, {
                    <row class="w-full items-center gap-sm">
                        {
                            let signed_out = edit.is_some_and(|link| {
                                let live = link.talk_ai();
                                live.phase == Phase::Failed && live.provider_id.as_deref() == Some("codex")
                                    && live.error.as_deref() == Some("talk_codex_auth_required")
                            });
                            let hint = if signed_out { cx::SIGNED_OUT } else { cx::LOGIN };
                            segal_cpui::view!(ui, theme, {
                                <text class="w-full">{hint.to_string()}</text>
                            });
                            let label = cx::COPY.to_string();
                            let copy = ui.button("").small().outline().icon(IconName::Copy).icon_only()
                                .aria_label(&label).tooltip(&label).response();
                            page.tab_stop(&copy);
                            if copy.clicked() {
                                // i18n-exempt: literal command for the user's terminal.
                                ui.copy_text("codex login");
                            }
                        }
                    </row>
                });
            }
            let saved = config.read(keys::TALK_AI_CODEX_CONSENT);
            let mut allowed = saved;
            let disabled = edit.is_none() || self.writes.is_pending(CODEX_CONSENT);
            let check = ui.checkbox(&mut allowed, cx::CONSENT.to_string()).disabled(disabled).response();
            if !disabled { page.tab_stop(&check); }
            if allowed != saved && !disabled && let Some(link) = edit {
                self.writes.send_command(link, CODEX_CONSENT, CoreCommand::SetTalkAiCodexConsent(Some(StrictBool(allowed))));
                ui.request_repaint();
            }
            said_under(ui, theme, None, self.writes.refusal(CODEX_CONSENT));
            self.field(ui, theme, page, edit, CODEX_FOLDER, cx::FOLDER, cx::FOLDER_HINT,
                &config.read(keys::TALK_AI_CODEX_WORKDIR), None);
        });
    }

    fn chatgpt_plan_section(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        edit: Option<&CoreLink>,
        urls: &dyn astarot_platform::UrlOpener,
    ) {
        use text::chatgpt_plan as cp;
        segal_cpui::view!(ui, theme, {
            <setting_group title={&cp::TITLE.to_string()}>
                {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Info} message={&cp::DESC.to_string()} />
                        <status_readout tone={ReadoutTone::Info} message={&cp::NO_PAID_FALLBACK_NOTE.to_string()} />
                    });

                    let saved_consent = config.read(keys::TALK_AI_CHATGPT_PLAN_CONSENT);
                    let mut consent = saved_consent;
                    let consent_disabled = edit.is_none() || self.writes.is_pending(CHATGPT_PLAN_CONSENT);
                    ui.checkbox(&mut consent, cp::CONSENT_LABEL.to_string()).disabled(consent_disabled);
                    if consent != saved_consent && !consent_disabled && let Some(link) = edit {
                        self.writes.send_command(
                            link,
                            CHATGPT_PLAN_CONSENT,
                            CoreCommand::SetTalkAiChatgptPlanConsent(Some(StrictBool(consent))),
                        );
                        ui.request_repaint();
                    }

                    let signed_in = self.chatgpt_plan.value["signed_in"] == true;
                    let has_direct_scope = self.chatgpt_plan.value["has_direct_scope"] == true;
                    let rate_limited = self.chatgpt_plan.value["rate_limited"] == true;
                    let account_busy = self.writes.is_pending(CHATGPT_PLAN_ACCOUNT);

                    let (tone, state_label) = if rate_limited {
                        (ReadoutTone::Warning, cp::STATUS_RATE_LIMITED)
                    } else if signed_in && has_direct_scope {
                        (ReadoutTone::Active, cp::STATUS_SIGNED_IN)
                    } else if signed_in {
                        (ReadoutTone::Warning, cp::STATUS_SCOPE_MISSING)
                    } else {
                        (ReadoutTone::Info, cp::STATUS_SIGNED_OUT)
                    };
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={tone} message={&state_label.to_string()} />
                    });
                    if let Some(error) = &self.chatgpt_plan.error {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={error} />
                        });
                    }

                    let (mut do_sign_in, mut do_sign_out, mut do_reset_limit) = (false, false, false);
                    segal_cpui::view!(ui, theme, {
                        <row class="gap-sm">
                            {
                                let sign_in_off = edit.is_none() || account_busy || !saved_consent;
                                let sign_in_btn = ui.button(cp::SIGN_IN.to_string()).small().outline().disabled(sign_in_off).response();
                                if !sign_in_off {
                                    page.tab_stop(&sign_in_btn);
                                }
                                do_sign_in = sign_in_btn.clicked() && !sign_in_off;

                                let sign_out_off = edit.is_none() || account_busy || !signed_in;
                                let sign_out_btn = ui.button(cp::SIGN_OUT.to_string()).small().outline().disabled(sign_out_off).response();
                                if !sign_out_off {
                                    page.tab_stop(&sign_out_btn);
                                }
                                do_sign_out = sign_out_btn.clicked() && !sign_out_off;

                                if rate_limited {
                                    let reset_off = edit.is_none() || account_busy;
                                    let reset_btn = ui.button(cp::RESET_LIMIT.to_string()).small().outline().disabled(reset_off).response();
                                    if !reset_off {
                                        page.tab_stop(&reset_btn);
                                    }
                                    do_reset_limit = reset_btn.clicked() && !reset_off;
                                }
                            }
                        </row>
                    });
                    let usage_btn = ui.button(cp::USAGE_LINK.to_string()).icon_end(cpui::IconName::ExternalLink).small().outline().response();
                    page.tab_stop(&usage_btn);
                    let do_open_usage = usage_btn.clicked();
                    said_under(ui, theme, None, self.writes.refusal(CHATGPT_PLAN_ACCOUNT));

                    if do_sign_in && let Some(link) = edit {
                        self.writes.send_command(link, CHATGPT_PLAN_ACCOUNT, CoreCommand::TalkAiChatgptPlanSignIn);
                        ui.request_repaint();
                    }
                    if do_sign_out && let Some(link) = edit {
                        self.writes.send_command(link, CHATGPT_PLAN_ACCOUNT, CoreCommand::TalkAiChatgptPlanSignOut);
                        ui.request_repaint();
                    }
                    if do_reset_limit && let Some(link) = edit {
                        self.writes.send_command(link, CHATGPT_PLAN_ACCOUNT, CoreCommand::TalkAiChatgptPlanResetLimit);
                        ui.request_repaint();
                    }
                    if do_open_usage {
                        // i18n-exempt: external ChatGPT usage settings URL
                        let url = "https://chatgpt.com/settings/usage";
                        self.link_failed = urls.open(url).is_err().then(|| url.to_owned());
                        ui.request_repaint();
                    }
                    if let Some(url) = &self.link_failed {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={&astarot_i18n::keys::model_downloads::LINK_ERROR.to_string()} />
                        });
                        // i18n-exempt: a URL to copy
                        segal_cpui::view!(ui, theme, {
                            <text class="font-mono w-full text-description select-text">{url}</text>
                        });
                    }

                    let saved_model = config.read(keys::TALK_AI_CHATGPT_PLAN_MODEL);
                    let mut options = vec![(String::new(), cp::MODEL_DEFAULT.to_string())];
                    for item in self.chatgpt_plan.value["models"].as_array().into_iter().flatten() {
                        if let Some(slug) = item["slug"].as_str().filter(|s| !s.is_empty()) {
                            let display = item["display_name"].as_str().filter(|s| !s.is_empty()).unwrap_or(slug);
                            options.push((slug.to_owned(), display.to_owned()));
                        }
                    }
                    if !saved_model.is_empty() && !options.iter().any(|(slug, _)| slug == &saved_model) {
                        options.push((saved_model.clone(), saved_model.clone()));
                    }
                    let model_disabled = edit.is_none() || account_busy || !signed_in || !has_direct_scope || self.writes.is_pending(CHATGPT_PLAN_MODEL);
                    if let Some(chosen) = choice_row(
                        ui,
                        theme,
                        page,
                        ChoiceRow {
                            blocked: None,
                            id: CHATGPT_PLAN_MODEL,
                            label: cp::MODEL_LABEL,
                            description: Some(cp::MODEL_DESC),
                            value: &saved_model,
                            options: &options,
                            disabled: model_disabled,
                            refusal: self.writes.refusal(CHATGPT_PLAN_MODEL),
                        },
                    ) && let Some(link) = edit
                    {
                        self.writes.send_command(
                            link,
                            CHATGPT_PLAN_MODEL,
                            CoreCommand::SetTalkAiChatgptPlanModel(Option::<TalkAiModelInput>::from_request(&json!(chosen))),
                        );
                        ui.request_repaint();
                    }
                }
            </setting_group>
        });
    }

    fn turn_controls(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        link: &CoreLink,
        session_id: Option<u64>,
        pending_screen_shot: bool,
    ) {
        use text::chatgpt_plan as cp;
        let Some(session_id) = session_id else { return };
        if pending_screen_shot {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Info} message={&cp::SCREEN_ONCE_STAGED.to_string()} />
            });
        }
        let sending = self.writes.is_pending(CHATGPT_PLAN_TURN);
        let label = cp::TURN_LABEL.to_string();
        let placeholder = cp::TURN_PLACEHOLDER.to_string();
        let mut submit = false;
        setting_row_with_focus(ui, theme, &label, None, |ui| {
            let mut focused = false;
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let input = ui
                            .text_input(&mut self.turn_text)
                            .placeholder(&placeholder)
                            .disabled(sending)
                            .aria_label(&label)
                            .w_fill()
                            .response();
                        page.tab_stop(&input);
                        focused |= input.focused();
                        if input.submitted() {
                            submit = true;
                        }
                        let can_send = !sending && !self.turn_text.trim().is_empty();
                        let btn = ui.button(cp::TURN_SEND.to_string()).small().primary().disabled(!can_send).response();
                        if can_send {
                            page.tab_stop(&btn);
                        }
                        if btn.clicked() && can_send {
                            submit = true;
                        }
                        focused |= btn.focused();
                        said_under(ui, theme, None, self.writes.refusal(CHATGPT_PLAN_TURN));
                    }
                </col>
            });
            focused
        });
        if submit && !sending && !self.turn_text.trim().is_empty() {
            let text = self.turn_text.trim().to_owned();
            let payload = json!({ "session_id": session_id, "text": text });
            self.writes.send_command(
                link,
                CHATGPT_PLAN_TURN,
                CoreCommand::SendTalkAiTurn(Option::<TalkAiTurnRequest>::from_request(&payload)),
            );
            ui.request_repaint();
        }
    }
}

fn numbers<const N: usize>(saved: i64, choices: [i64; N], label: impl Fn(i64) -> String) -> Vec<(String, String)> {
    let mut values = choices.to_vec();
    if !values.contains(&saved) {
        values.push(saved);
        values.sort_unstable();
    }
    values.into_iter().map(|v| (v.to_string(), label(v))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_gemini_setup_refusals_suggest_a_live_model() {
        let refused = Some("talk_session_refused");
        assert_eq!(failure_reason(refused, Some("gemini")), text::errors_gemini::TALK_SESSION_REFUSED);
        for provider in [Some("openai"), Some("vllm_omni"), None] {
            assert_eq!(failure_reason(refused, provider), text::errors::TALK_SESSION_REFUSED);
        }
        assert_eq!(failure_reason(Some("talk_key_refused"), Some("gemini")), text::errors::TALK_KEY_REFUSED);
    }

    #[test]
    fn capture_failure_after_handshake_does_not_blame_the_server() {
        use text::errors::*;
        // WASAPI initialize_failed becomes AsrCaptureStreamCreateFailed at the
        // capture boundary and TalkMicrophoneFailed in the Talk AI worker.
        for (code, expected) in [
            ("asr_capture_stream_create_failed", TALK_MICROPHONE_FAILED),
            ("talk_microphone_failed", TALK_MICROPHONE_FAILED),
            ("talk_microphone_missing", TALK_MICROPHONE_MISSING),
            ("talk_key_refused", TALK_KEY_REFUSED),
            ("talk_handshake_refused", TALK_HANDSHAKE_REFUSED),
            ("talk_unreachable", text::errors_local::TALK_UNREACHABLE),
            ("talk_session_timeout", TALK_SESSION_TIMEOUT),
            ("talk_output_failed", TALK_OUTPUT_FAILED),
            ("other", text::output::FAILED),
            ("unknown", text::output::FAILED),
        ] {
            assert_eq!(failure_reason(Some(code), Some("vllm_omni")), expected);
        }
        assert_eq!(failure_reason(Some("talk_unreachable"), Some("openai")), TALK_UNREACHABLE);
    }

    #[test]
    fn both_modes_lock_from_the_start_request_until_the_session_ends() {
        for phase in [Phase::Starting, Phase::Connecting, Phase::Ready, Phase::Stopping] {
            assert!(locked(phase));
        }
        assert!(!locked(Phase::Idle));
        assert!(!locked(Phase::Failed));
    }

    #[test]
    fn a_saved_interval_between_presets_stays_selected() {
        let options = numbers(750, [500, 1000, 2000, 5000, 10000], |value| value.to_string());
        assert_eq!(options[1].0, "750");
        assert_eq!(options.len(), 6);
    }
}
