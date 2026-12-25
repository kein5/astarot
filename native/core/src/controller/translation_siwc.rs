//! Sign in with ChatGPT (SIWC) direct translation integration in the core.
//!
//! - OAuth tokens (`access_token`, `refresh_token`, `id_token`, `client_id`, `sub`, `scope`,
//!   `expires_at`) are kept ONLY in `CHATGPT_PLAN_TOKENS`, which lives in the OS credential store
//!   (`SECRET_SETTINGS`, ADR-013) and never enters `config.json`, UI snapshots, logs, or shared
//!   workflow files.
//! - `CHATGPT_PLAN_HOST_ID` holds a stable per-settings-folder `urn:uuid:<v4>` that is created
//!   once and never regenerated across restarts or account switches.
//! - Direct translation is strictly limited to the user's own speech (`TextSource::Mic` and
//!   `TextSource::Chat`). Other people's speech (`Speaker`, `Ocr`) is refused without sending
//!   any request or consuming quota.
//! - Stop All / workflow switch cancels any in-flight SIWC request via [`Cancel`] (CT-17).
//! - HTTP 429 halts further calls (no automatic retry, never falls back to a paid API key).
//! - HTTP 503 preserves stored credentials.

use super::messages::plan::node_values::TextSource;
use super::routes::{Builder, OPEN, WAIT};
use super::translation::Attempt;
use super::{Core, error, ok};
use crate::config::keys;
use crate::errors::{DiagnosticCause, ErrorReply, UiErrorCode};
use crate::protocol::Reply;
use crate::protocol::input::Text;
use astarot_translation::http::Cancel;
use astarot_translation::prompt::HistoryItem;
use astarot_translation::siwc::{
    self, AuthorizeParams, CallbackListener, SiwcEndpoints, SiwcError, SiwcModel, SiwcTranslation,
    USAGE_SETTINGS_URL,
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Engine identifier in `SELECTABLE_TRANSLATION_ENGINE_LIST` and `SELECTED_TRANSLATION_ENGINES`.
pub const CHATGPT_PLAN_ENGINE: &str = "ChatGPT_Plan";

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(180);
const REFRESH_MARGIN_SECS: u64 = 60;

/// Stored OAuth bundle kept exclusively in `CHATGPT_PLAN_TOKENS` (`SECRET_SETTINGS`).
/// Intentionally not `Debug`.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct StoredTokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub id_token: Option<String>,
    pub client_id: String,
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    pub scope: String,
    pub expires_at: u64,
}

impl StoredTokens {
    pub(crate) fn has_direct_scope(&self) -> bool {
        siwc::has_direct_scope(&self.scope)
    }

    fn needs_refresh(&self, now: u64) -> bool {
        self.expires_at <= now.saturating_add(REFRESH_MARGIN_SECS)
    }
}

/// Per-run SIWC runtime state held by [`super::translation::Translators`].
pub(crate) struct SiwcState {
    pub endpoints: SiwcEndpoints,
    pub open_browser: Arc<dyn Fn(&str) -> Result<(), ()> + Send + Sync>,
    /// Serializes token refreshes per registration so refresh token rotation never races.
    refresh_lock: Mutex<()>,
    /// Active cancel token for in-flight sign-in / Responses requests (CT-17).
    cancel: Mutex<Cancel>,
    /// Last discovered models with `display_name` metadata.
    models: Mutex<Vec<SiwcModel>>,
    /// Set on HTTP 429 or `rate_limit` SSE error to stop further calls until user resets/re-signs.
    rate_limited: AtomicBool,
}

impl SiwcState {
    pub(crate) fn new(ports: &super::TranslationPorts) -> Self {
        Self {
            endpoints: ports.siwc_endpoints.clone(),
            open_browser: Arc::clone(&ports.open_browser),
            refresh_lock: Mutex::new(()),
            cancel: Mutex::new(Cancel::new()),
            models: Mutex::new(Vec::new()),
            rate_limited: AtomicBool::new(false),
        }
    }

    pub(crate) fn cancel_all(&self) {
        let mut guard = self.cancel.lock().unwrap_or_else(|e| e.into_inner());
        guard.cancel();
        *guard = Cancel::new();
    }

    fn current_cancel(&self) -> Cancel {
        self.cancel.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn random_base64url(bytes: usize) -> Result<String, SiwcError> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|_| SiwcError::Answer)?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

fn siwc_cause(err: SiwcError) -> DiagnosticCause {
    let cause = DiagnosticCause::new("translation.chatgpt_plan", err.reason());
    match err {
        SiwcError::Status(status) => cause.with(crate::errors::Detail::HttpStatus(status)),
        _ => cause,
    }
}

impl Core {
    /// Returns the stable `ext_agent_host_id` (`urn:uuid:<v4>`), creating and persisting it once
    /// if missing. Never regenerated across restarts or account switches.
    pub(crate) fn chatgpt_plan_host_id(&self) -> String {
        let saved = self.config().read(keys::CHATGPT_PLAN_HOST_ID);
        if !saved.trim().is_empty() {
            return saved;
        }
        let generated = format!("urn:uuid:{}", uuid::Uuid::new_v4());
        let _ = self.config().write(keys::CHATGPT_PLAN_HOST_ID, generated.clone());
        generated
    }

    pub(crate) fn read_chatgpt_plan_tokens(&self) -> Option<StoredTokens> {
        let raw = self.config().read(keys::CHATGPT_PLAN_TOKENS);
        if raw.trim().is_empty() {
            return None;
        }
        serde_json::from_str(&raw).ok()
    }

    fn save_chatgpt_plan_tokens(&self, tokens: &StoredTokens) -> bool {
        let Ok(raw) = serde_json::to_string(tokens) else {
            return false;
        };
        self.config().write(keys::CHATGPT_PLAN_TOKENS, raw).is_ok()
    }

    fn clear_chatgpt_plan_tokens(&self) {
        let _ = self.config().write(keys::CHATGPT_PLAN_TOKENS, String::new());
    }

    /// Whether ChatGPT Plan is configured and permitted to be selected (never triggers network).
    pub(crate) fn chatgpt_plan_configured(&self) -> bool {
        if !self.config().read(keys::CHATGPT_PLAN_CONSENT) {
            return false;
        }
        let Some(tokens) = self.read_chatgpt_plan_tokens() else {
            return false;
        };
        tokens.has_direct_scope() && !self.translation.siwc.rate_limited.load(Ordering::Acquire)
    }

    /// Ensures models are discovered for a signed-in ChatGPT Plan session at first use.
    pub(crate) fn ensure_chatgpt_plan(&self) -> bool {
        if !self.chatgpt_plan_configured() {
            return false;
        }
        if !self.config().read(keys::SELECTABLE_CHATGPT_PLAN_MODEL_LIST).is_empty()
            && self.config().read(keys::SELECTED_CHATGPT_PLAN_MODEL).is_some()
        {
            return true;
        }
        let Some(tokens) = self.fresh_chatgpt_plan_tokens() else {
            return false;
        };
        let cancel = self.translation.siwc.current_cancel();
        match siwc::list_models(
            &self.translation.transport,
            &self.translation.siwc.endpoints,
            &tokens.access_token,
            &cancel,
        ) {
            Ok(models) => {
                self.publish_chatgpt_plan_models(models);
                true
            }
            Err(SiwcError::RateLimited) => {
                self.translation.siwc.rate_limited.store(true, Ordering::Release);
                self.set_engine_status(CHATGPT_PLAN_ENGINE, false);
                false
            }
            Err(_) => false,
        }
    }

    fn publish_chatgpt_plan_models(&self, models: Vec<SiwcModel>) {
        let slugs: Vec<String> = models.iter().map(|m| m.slug.clone()).collect();
        let previous = self.config().read(keys::SELECTED_CHATGPT_PLAN_MODEL);
        let choice = previous
            .filter(|saved| slugs.iter().any(|s| s == saved))
            .or_else(|| slugs.first().cloned());
        *self.translation.siwc.models.lock().unwrap_or_else(|e| e.into_inner()) = models;
        self.publish_models(
            keys::SELECTABLE_CHATGPT_PLAN_MODEL_LIST,
            keys::SELECTED_CHATGPT_PLAN_MODEL,
            &slugs,
            choice.as_deref(),
        );
    }

    /// Returns a fresh token bundle, refreshing under `refresh_lock` when near expiry.
    /// Never deletes credentials on transient 503 errors.
    fn fresh_chatgpt_plan_tokens(&self) -> Option<StoredTokens> {
        let tokens = self.read_chatgpt_plan_tokens()?;
        if !tokens.has_direct_scope() {
            return None;
        }
        let now = now_epoch_secs();
        if !tokens.needs_refresh(now) {
            return Some(tokens);
        }
        self.refresh_chatgpt_plan_tokens(&tokens).ok()
    }

    fn refresh_chatgpt_plan_tokens(&self, current: &StoredTokens) -> Result<StoredTokens, SiwcError> {
        let _guard = self.translation.siwc.refresh_lock.lock().unwrap_or_else(|e| e.into_inner());
        // Re-read in case a concurrent thread already rotated the tokens.
        let latest = self.read_chatgpt_plan_tokens().ok_or(SiwcError::Unauthorized)?;
        let now = now_epoch_secs();
        if latest.access_token != current.access_token && !latest.needs_refresh(now) {
            return Ok(latest);
        }
        let refresh = latest.refresh_token.as_deref().ok_or(SiwcError::Unauthorized)?;
        let cancel = self.translation.siwc.current_cancel();
        let refreshed = siwc::refresh_tokens(
            &self.translation.transport,
            &self.translation.siwc.endpoints,
            &latest.client_id,
            refresh,
            &cancel,
        )?;
        let updated = StoredTokens {
            access_token: refreshed.access_token,
            refresh_token: refreshed.refresh_token.or(latest.refresh_token),
            id_token: refreshed.id_token.or(latest.id_token),
            client_id: latest.client_id,
            sub: latest.sub,
            email: latest.email,
            scope: if refreshed.scope.is_empty() { latest.scope } else { refreshed.scope },
            expires_at: now_epoch_secs().saturating_add(refreshed.expires_in),
        };
        if !self.save_chatgpt_plan_tokens(&updated) {
            return Err(SiwcError::Failed);
        }
        Ok(updated)
    }

    /// Executes one direct SIWC translation. Strictly enforces own-speech-only (`Mic` / `Chat`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn attempt_chatgpt_plan(
        &self,
        source_kind: TextSource,
        source_lang: &str,
        target_lang: &str,
        text: &str,
        history: &[HistoryItem],
        instructions: &str,
        stop_generation: u64,
    ) -> Attempt {
        // Fixed decision: ChatGPT Plan (SIWC) translates own speech (Mic / Chat) only.
        if !source_kind.is_own_speech() {
            return Attempt::OwnSpeechOnly;
        }
        if !self.config().read(keys::CHATGPT_PLAN_CONSENT) {
            return Attempt::Failed;
        }
        if self.translation.siwc.rate_limited.load(Ordering::Acquire) {
            return Attempt::Failed;
        }
        let Some(mut tokens) = self.fresh_chatgpt_plan_tokens() else {
            return Attempt::Failed;
        };
        if !tokens.has_direct_scope() {
            return Attempt::Failed;
        }
        let Some(model) = self.config().read(keys::SELECTED_CHATGPT_PLAN_MODEL) else {
            return Attempt::Failed;
        };
        if self.translation.stop_generation.load(Ordering::Acquire) != stop_generation {
            return Attempt::Failed;
        }

        let _request = self.translation.requests.read().unwrap();
        let cancel = self.translation.siwc.current_cancel();
        let glossary = self.translation_glossary(text);
        let req = SiwcTranslation {
            model: &model,
            text,
            source_lang,
            target_lang,
            history,
            glossary: &glossary,
            instructions,
            effort: "low",
        };

        let mut result = siwc::translate(
            &self.translation.transport,
            &self.translation.siwc.endpoints,
            &tokens.access_token,
            &req,
            &cancel,
        );
        // On 401 Unauthorized, perform a single serialized token refresh and try once more.
        // Never retry on 429, 503, or any inference failure.
        if result == Err(SiwcError::Unauthorized)
            && let Ok(refreshed) = self.refresh_chatgpt_plan_tokens(&tokens)
        {
            tokens = refreshed;
            if self.translation.stop_generation.load(Ordering::Acquire) == stop_generation {
                result = siwc::translate(
                    &self.translation.transport,
                    &self.translation.siwc.endpoints,
                    &tokens.access_token,
                    &req,
                    &cancel,
                );
            }
        }

        if self.translation.stop_generation.load(Ordering::Acquire) != stop_generation {
            return Attempt::Failed;
        }

        match result {
            Ok(translated) => Attempt::Text(translated),
            Err(SiwcError::RateLimited) => {
                self.translation.siwc.rate_limited.store(true, Ordering::Release);
                self.step("ChatGPT Plan: usage limit reached; halting further requests");
                self.notify_error(
                    super::run_endpoint("error_translation_engine"),
                    ErrorReply::new(
                        UiErrorCode::ChatgptPlanRateLimited,
                        json!({ "usage_url": USAGE_SETTINGS_URL }),
                    ),
                );
                Attempt::Failed
            }
            Err(SiwcError::ServiceUnavailable) => {
                // Keep credentials intact on 503.
                self.step("ChatGPT Plan: service temporarily unavailable; credentials preserved");
                Attempt::Failed
            }
            Err(err) => {
                self.step_with("Translation: the provider failed", &json!({ "provider": CHATGPT_PLAN_ENGINE }));
                self.log().diagnostic(UiErrorCode::TranslationEngineLimit, &siwc_cause(err));
                Attempt::Failed
            }
        }
    }

    // ------------------------------------------------------------------------- IPC handlers

    fn chatgpt_plan_status(&self) -> Reply {
        let consent = self.config().read(keys::CHATGPT_PLAN_CONSENT);
        let tokens = self.read_chatgpt_plan_tokens();
        let signed_in = tokens.is_some();
        let has_direct_scope = tokens.as_ref().is_some_and(StoredTokens::has_direct_scope);
        let email = tokens.as_ref().and_then(|t| t.email.clone());
        let selected_model = self.config().read(keys::SELECTED_CHATGPT_PLAN_MODEL);
        let rate_limited = self.translation.siwc.rate_limited.load(Ordering::Acquire);
        let models: Vec<Value> = {
            let cached = self.translation.siwc.models.lock().unwrap_or_else(|e| e.into_inner());
            if !cached.is_empty() {
                cached
                    .iter()
                    .map(|m| json!({ "slug": m.slug, "display_name": m.display_name }))
                    .collect()
            } else {
                self.config()
                    .read(keys::SELECTABLE_CHATGPT_PLAN_MODEL_LIST)
                    .into_iter()
                    .filter_map(|v| v.as_str().map(|s| json!({ "slug": s, "display_name": s })))
                    .collect()
            }
        };
        ok(json!({
            "consent": consent,
            "signed_in": signed_in,
            "has_direct_scope": has_direct_scope,
            "email": email,
            "selected_model": selected_model,
            "models": models,
            "rate_limited": rate_limited,
            "usage_url": USAGE_SETTINGS_URL,
        }))
    }

    fn set_chatgpt_plan_consent(&self, data: &Value) -> Reply {
        let Some(accepted) = data.as_bool() else {
            return error(UiErrorCode::ValidationConfigValueInvalid, self.config().read_json(keys::CHATGPT_PLAN_CONSENT));
        };
        if self.config().write(keys::CHATGPT_PLAN_CONSENT, accepted).is_err() {
            return Reply::status(500, "Internal error");
        }
        if !accepted {
            self.set_engine_status(CHATGPT_PLAN_ENGINE, false);
            self.update_translation_engine_and_list();
        } else if self.chatgpt_plan_configured() {
            self.set_engine_status(CHATGPT_PLAN_ENGINE, true);
            self.update_translation_engine_and_list();
        }
        ok(json!(accepted))
    }

    fn set_chatgpt_plan_model(&self, Text(model): Text) -> Reply {
        let offered = self.config().read(keys::SELECTABLE_CHATGPT_PLAN_MODEL_LIST);
        if !offered.iter().any(|m| m.as_str() == Some(model.as_str())) {
            return error(
                UiErrorCode::ModelChatgptPlanInvalid,
                self.config().read_json(keys::SELECTED_CHATGPT_PLAN_MODEL),
            );
        }
        self.config().store_json(keys::SELECTED_CHATGPT_PLAN_MODEL, json!(model));
        ok(self.config().read_json(keys::SELECTED_CHATGPT_PLAN_MODEL))
    }

    fn chatgpt_plan_sign_in(&self) -> Reply {
        if !self.config().read(keys::CHATGPT_PLAN_CONSENT) {
            return error(UiErrorCode::ChatgptPlanConsentRequired, Value::Null);
        }
        match self.run_chatgpt_plan_sign_in() {
            Ok(()) => self.chatgpt_plan_status(),
            Err(SiwcError::MissingDirectScope) => {
                error(UiErrorCode::AuthChatgptPlanScopeMissing, Value::Null)
            }
            Err(err) => {
                self.step("ChatGPT Plan: sign-in did not complete");
                self.log().diagnostic(UiErrorCode::AuthChatgptPlanFailed, &siwc_cause(err));
                error(UiErrorCode::AuthChatgptPlanFailed, Value::Null)
            }
        }
    }

    fn run_chatgpt_plan_sign_in(&self) -> Result<(), SiwcError> {
        let existing = self.read_chatgpt_plan_tokens();
        let existing_client_id = existing.as_ref().map(|t| t.client_id.clone());
        let existing_sub = existing.as_ref().map(|t| t.sub.clone());

        let host_id = self.chatgpt_plan_host_id();
        let listener = CallbackListener::bind()?;
        let redirect_uri = listener.redirect_uri();
        let state = random_base64url(24)?;
        let nonce = random_base64url(24)?;
        let verifier = random_base64url(32)?;
        let challenge = siwc::pkce_s256_challenge(&verifier);

        let authorize_url = siwc::build_authorize_url(
            &self.translation.siwc.endpoints,
            &AuthorizeParams {
                host_id: &host_id,
                redirect_uri: &redirect_uri,
                state: &state,
                nonce: &nonce,
                code_challenge: &challenge,
                existing_client_id: existing_client_id.as_deref(),
            },
        );
        (self.translation.siwc.open_browser)(&authorize_url).map_err(|_| SiwcError::Failed)?;

        let cancel = self.translation.siwc.current_cancel();
        let callback = listener.wait(&state, existing_client_id.is_none(), SIGN_IN_TIMEOUT, &cancel)?;
        let client_id = callback
            .client_id
            .or(existing_client_id)
            .ok_or(SiwcError::MissingClientId)?;

        let exchanged = siwc::exchange_code(
            &self.translation.transport,
            &self.translation.siwc.endpoints,
            &client_id,
            &redirect_uri,
            &callback.code,
            &verifier,
            &cancel,
        )?;
        let id_token = exchanged.id_token.as_deref().ok_or(SiwcError::InvalidIdToken)?;
        let jwks = siwc::fetch_jwks(
            &self.translation.transport,
            &self.translation.siwc.endpoints,
            &cancel,
        )?;
        let identity = siwc::verify_id_token(
            id_token,
            &jwks,
            &self.translation.siwc.endpoints.issuer,
            &client_id,
            &nonce,
            existing_sub.as_deref(),
            now_epoch_secs(),
        )?;

        let stored = StoredTokens {
            access_token: exchanged.access_token.clone(),
            refresh_token: exchanged.refresh_token,
            id_token: exchanged.id_token,
            client_id,
            sub: identity.sub,
            email: identity.email,
            scope: exchanged.scope,
            expires_at: now_epoch_secs().saturating_add(exchanged.expires_in),
        };
        let _guard = self.credential_lock.lock().unwrap();
        if !self.save_chatgpt_plan_tokens(&stored) {
            return Err(SiwcError::Failed);
        }
        self.translation.siwc.rate_limited.store(false, Ordering::Release);

        // Even if signed in, direct translation remains disabled without `chatgpt.tokens.use.direct`.
        if !stored.has_direct_scope() {
            self.set_engine_status(CHATGPT_PLAN_ENGINE, false);
            self.publish_models(
                keys::SELECTABLE_CHATGPT_PLAN_MODEL_LIST,
                keys::SELECTED_CHATGPT_PLAN_MODEL,
                &[],
                None,
            );
            self.update_translation_engine_and_list();
            return Err(SiwcError::MissingDirectScope);
        }

        let models = siwc::list_models(
            &self.translation.transport,
            &self.translation.siwc.endpoints,
            &stored.access_token,
            &cancel,
        )?;
        self.publish_chatgpt_plan_models(models);
        self.set_engine_status(CHATGPT_PLAN_ENGINE, true);
        self.update_translation_engine_and_list();
        Ok(())
    }

    fn chatgpt_plan_sign_out(&self) -> Reply {
        self.translation.siwc.cancel_all();
        let tokens = self.read_chatgpt_plan_tokens();
        if let Some(tokens) = tokens
            && let Some(refresh) = tokens.refresh_token.as_deref()
        {
            let _ = siwc::revoke_token(
                &self.translation.transport,
                &self.translation.siwc.endpoints,
                &tokens.client_id,
                refresh,
            );
        }
        let _guard = self.credential_lock.lock().unwrap();
        self.clear_chatgpt_plan_tokens();
        self.translation.siwc.rate_limited.store(false, Ordering::Release);
        self.translation.siwc.models.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.set_engine_status(CHATGPT_PLAN_ENGINE, false);
        self.publish_models(
            keys::SELECTABLE_CHATGPT_PLAN_MODEL_LIST,
            keys::SELECTED_CHATGPT_PLAN_MODEL,
            &[],
            None,
        );
        self.update_translation_engine_and_list();
        self.chatgpt_plan_status()
    }
}

pub(crate) fn add_siwc_routes(b: &mut Builder<'_>) {
    b.with("/get/data/chatgpt_plan_status", OPEN, |core, _| core.chatgpt_plan_status());
    b.with("/set/data/chatgpt_plan_consent", WAIT, |core, data| core.set_chatgpt_plan_consent(data));
    b.command("/set/data/selected_chatgpt_plan_model", WAIT, |core, model| core.set_chatgpt_plan_model(model));
    b.with("/run/chatgpt_plan_sign_in", WAIT, |core, _| core.chatgpt_plan_sign_in());
    b.with("/run/chatgpt_plan_sign_out", WAIT, |core, _| core.chatgpt_plan_sign_out());
}
