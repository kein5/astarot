//! Direct reads of feature readiness over the UI connection.

use super::Ui;
use serde_json::{Value, json};

pub const ENDPOINT: &str = "/get/data/feature_readiness";

// Watch::run sends changes on this same endpoint without a request id.
pub fn send_readiness(ui: &Ui) -> (usize, String) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let id = format!("readiness-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let from = ui.send_raw(&json!({ "endpoint": ENDPOINT, "request_id": id }).to_string());
    (from, id)
}

pub fn readiness_reply(ui: &Ui, from: usize, id: &str) -> Value {
    let answer = ui.wait_from(from, id, |line| line["endpoint"] == ENDPOINT && line["request_id"] == id);
    assert_eq!(answer["status"], 200, "{id}: {answer}");
    answer["result"].clone()
}

pub fn request_readiness(ui: &Ui) -> Value {
    let (from, id) = send_readiness(ui);
    readiness_reply(ui, from, &id)
}
