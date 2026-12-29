//! The endpoints the core answers are those of the specification
//! (`docs/spec/reference/ipc-endpoints.md`, written from the core by `tests/spec_catalog.rs` and
//! `tools/spec_catalog.py`): none is missing or left over, each waits for start-up exactly when
//! the specification says so, and the immediate ones skip the queue. The endpoints retired with
//! the Python backend are listed in `docs/records/core-integration.md`; none of them is wired.

mod common;

use std::collections::BTreeSet;
use astarot_core::controller::{Core, Services};
use astarot_core::dispatch::{IMMEDIATE_ENDPOINTS, Routes, canonical_lock_key};

struct Spec {
    endpoint: String,
    waits: bool,
    immediate: bool,
}

fn spec() -> Vec<Spec> {
    let text = include_str!("../../../docs/spec/reference/ipc-endpoints.md");
    // The requests of the English version, which comes first.
    let requests = text.split("## Requests").nth(1).unwrap().split("\n## ").next().unwrap();
    requests
        .lines()
        .filter(|line| line.starts_with("| `/"))
        .map(|line| {
            let cells: Vec<&str> = line.trim_matches('|').split(" | ").map(str::trim).collect();
            Spec {
                endpoint: cells[0].trim_matches('`').to_string(),
                waits: cells[2] == "waits",
                immediate: cells[3].contains("immediate"),
            }
        })
        .collect()
}

fn routes() -> Routes {
    let dir = tempfile::tempdir().unwrap();
    // Only the routes are listed; the keys stay in memory, never in the PC's credential store.
    let config = astarot_core::config::Config::open_with(
        common::environment(dir.path(), astarot_core::config::Platform::current()),
        astarot_core::config::secrets::MemoryStore::new(),
    );
    struct Quiet;
    impl astarot_core::dispatch::Output for Quiet {
        fn answer(&self, _: u16, _: Option<&str>, _: &serde_json::Value) {}
        fn received(&self, _: &str, _: &serde_json::Value) {}
        fn note(&self, _: &str) {}
    }
    let core = Core::new(config, std::sync::Arc::new(astarot_core::log::Log::disabled()), std::sync::Arc::new(Quiet), Services::default());
    astarot_core::controller::routes(&core)
}

/// The endpoints listed between `<!-- {name}:begin -->` and `<!-- {name}:end -->` in the
/// migration document: those still to wire, and those retired with the Python backend.
fn listed(name: &str) -> BTreeSet<String> {
    let text = include_str!("../../../docs/records/core-integration.md");
    let section = text.split(&format!("<!-- {name}:begin -->")).nth(1).unwrap().split(&format!("<!-- {name}:end -->")).next().unwrap();
    section
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|item| item.starts_with('/'))
        .map(str::to_string)
        .collect()
}

#[test]
fn every_endpoint_is_specified_and_waits_as_specified() {
    let spec = spec();
    assert!(spec.len() > 400, "the specification lists the requests");
    let routes = routes();
    for endpoint in routes.endpoints() {
        let entry = spec.iter().find(|s| s.endpoint == endpoint).unwrap_or_else(|| panic!("{endpoint} is not in the specification"));
        assert_eq!(routes.get(endpoint).unwrap().wait_for_init, entry.waits, "{endpoint}: waiting for start-up");
        assert_eq!(IMMEDIATE_ENDPOINTS.contains(&endpoint), entry.immediate, "{endpoint}: skipping the queue");
    }
    for entry in spec.iter().filter(|s| s.immediate) {
        assert!(IMMEDIATE_ENDPOINTS.contains(&entry.endpoint.as_str()), "{} skips the queue", entry.endpoint);
    }
}

/// What start-up checks or starts is written only after it (RV-14 in `docs/spec/atomicity.md`,
/// #2056). Start-up checks the translation and recognition engines with the keys, URLs and models
/// it read first and starts the WebSocket and OBS servers with their settings, without the lock
/// keys of those requests, and keeps what it found as it comes: a key, a URL, a model or a server
/// setting saved meanwhile was overwritten. So every request that writes under a service's lock
/// key (`/lock/credential/<service>`) or the servers' (`/lock/obs_websocket_lifecycle`) waits for
/// start-up to end. The reads keep the wait each had.
#[test]
fn the_writes_of_what_start_up_checks_wait_for_it_to_end() {
    let routes = routes();
    // RV-14: check the independent list first. Losing a lock must not take
    // the affected operation out of the startup barrier test.
    let groups: std::collections::BTreeMap<String, Vec<String>> =
        serde_json::from_str(include_str!("../../../docs/spec/startup-writers.json")).unwrap();
    let mut writers = BTreeSet::new();
    for (lock, endpoints) in groups {
        for endpoint in endpoints {
            let route = routes.get(&endpoint).unwrap_or_else(|| panic!("missing route {endpoint}"));
            assert_eq!(canonical_lock_key(&endpoint), lock, "wrong startup lock for {endpoint}");
            assert!(route.wait_for_init, "{endpoint} runs during start-up");
            assert!(writers.insert(endpoint.clone()), "duplicate startup writer {endpoint}");
        }
    }
    for endpoint in routes.endpoints().filter(|e| !e.starts_with("/get/")) {
        let lock = canonical_lock_key(endpoint);
        if lock.starts_with("/lock/credential/") || lock == "/lock/obs_websocket_lifecycle" {
            assert!(writers.contains(endpoint), "missing startup contract for {endpoint}");
        }
    }
}

#[test]
fn the_specification_lists_what_is_wired_and_none_of_the_retired() {
    let spec: BTreeSet<String> = spec().into_iter().map(|s| s.endpoint).collect();
    let wired: BTreeSet<String> = routes().endpoints().map(str::to_string).collect();
    assert_eq!(
        spec.symmetric_difference(&wired).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "docs/spec/reference/ipc-endpoints.md is not the core's; write it again (tests/spec_catalog.rs)"
    );
    let retired = listed("retired-endpoints");
    assert!(!retired.is_empty(), "the retired endpoints were not read");
    assert!(retired.is_disjoint(&wired), "a retired endpoint is wired: {:?}", retired.intersection(&wired).collect::<Vec<_>>());
    assert_eq!(listed("remaining-endpoints"), BTreeSet::new(), "docs/records/core-integration.md lists endpoints left to wire");
}
