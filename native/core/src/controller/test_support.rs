//! What the controller's unit tests share.

use crate::config::secrets::SecretStore;
use crate::config::{Config, Environment, Platform};
use crate::controller::{Core, Services};
use crate::dispatch::Output;
use crate::log::Log;
use serde_json::Value;
use std::sync::Arc;

/// An output that drops what it is given.
pub(crate) struct Silent;

impl Output for Silent {
    fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
    fn received(&self, _: &str, _: &Value) {}
    fn note(&self, _: &str) {}
}

/// A core that is made and never started, with its settings in `dir`.
pub(crate) fn core(dir: &std::path::Path, services: Services) -> Arc<Core> {
    core_with_store(dir, services, crate::config::secrets::MemoryStore::new())
}

/// [`core`] with the keys in `store`.
pub(crate) fn core_with_store(dir: &std::path::Path, services: Services, store: Arc<dyn SecretStore>) -> Arc<Core> {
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
    let config = Config::open_with(env, store);
    Core::new(config, Arc::new(Log::disabled()), Arc::new(Silent), services)
}
