//! The ways the settings are opened. The settings layer ([`crate::config`]) knows nothing of the
//! layers above it, so the translation weights it checks the settings against, which the local
//! translation's runtimes list, are handed to it here.

use crate::config::{Config, Environment, infer_linux_ui_language, secrets};
use crate::controller::translation;
use serde_json::Value;
use std::sync::Arc;

impl Config {
    /// Fills in the defaults, reads `config.json` and saves it back when that changes it. The
    /// keys go to the app's store ([`secrets::default_store`]).
    pub fn open(env: Environment) -> Arc<Config> {
        let store = secrets::default_store(&env);
        Self::open_with(env, store)
    }

    /// [`Config::open`] with the keys in `store`.
    pub fn open_with(env: Environment, store: Arc<dyn secrets::SecretStore>) -> Arc<Config> {
        Self::open_with_runtimes(env, store, None, None)
    }

    /// [`Config::open_with`] with explicit Linux locale values (`LC_MESSAGES`, `LANG`) instead of
    /// reading the process environment. Used by tests to verify first-run OS language inference
    /// deterministically.
    pub fn open_with_linux_locale(
        env: Environment,
        store: Arc<dyn secrets::SecretStore>,
        lc_messages: Option<&str>,
        lang: Option<&str>,
    ) -> Arc<Config> {
        let inferred = infer_linux_ui_language(lc_messages, lang);
        Self::open_with_runtimes(env, store, None, Some(inferred))
    }

    pub(crate) fn open_for_host(
        env: Environment,
        store: Arc<dyn secrets::SecretStore>,
        quick_chat_default: Option<fn(&Value) -> Option<Value>>,
    ) -> Arc<Config> {
        Self::open_with_runtimes(env, store, quick_chat_default, None)
    }

    fn open_with_runtimes(
        env: Environment,
        store: Arc<dyn secrets::SecretStore>,
        quick_chat_default: Option<fn(&Value) -> Option<Value>>,
        linux_locale_language: Option<&'static str>,
    ) -> Arc<Config> {
        let weights = translation::weight_ids(&env);
        Self::open_with_weights(env, store, &weights, quick_chat_default, linux_locale_language)
    }
}
