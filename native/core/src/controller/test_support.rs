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
    core_telling(dir, services, store, Arc::new(Silent))
}

/// [`core_with_store`] whose notifications go to `output`.
pub(crate) fn core_telling(dir: &std::path::Path, services: Services, store: Arc<dyn SecretStore>, output: Arc<dyn Output>) -> Arc<Core> {
    core_as(Platform::current(), dir, services, store, output)
}

fn core_as(platform: Platform, dir: &std::path::Path, services: Services, store: Arc<dyn SecretStore>, output: Arc<dyn Output>) -> Arc<Core> {
    let env = Environment {
        version: "0.0.0".into(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.join("app"),
        data_dir: dir.join("data"),
        platform,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".into()),
    };
    let config = Config::open_with(env, store);
    Core::new(config, Arc::new(Log::disabled()), output, services)
}

/// A core like [`core`] on `platform`, whatever this PC runs.
pub(crate) fn core_for(dir: &std::path::Path, platform: Platform) -> Arc<Core> {
    core_as(platform, dir, Services::default(), crate::config::secrets::MemoryStore::new(), Arc::new(Silent))
}

/// A core like [`core`] on a PC with the memories of `machine`.
pub(crate) fn core_on(dir: &std::path::Path, machine: super::resource_budget::Machine) -> Arc<Core> {
    core(dir, Services { machine_memory: Arc::new(move || machine), ..Services::default() })
}

/// What the switches are predicted to use once the memories' sizes, read on a thread of their
/// own, are known.
pub(crate) fn resource_outlook(core: &Core) -> super::resource_budget::Outlook {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(outlook) = core.resource_outlook() {
            return outlook;
        }
        assert!(std::time::Instant::now() < deadline, "the memories' sizes were never read");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
