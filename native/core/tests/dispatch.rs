//! The request rules of `docs/spec/ipc-protocol.md` ("並行性とロック"), on the dispatcher with
//! handlers that block on purpose.

use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use astarot_core::dispatch::{
    CommandHooks, CoreCommand, Dispatcher, IMMEDIATE_ENDPOINTS, LockKey, Output, Routes, canonical_lock_key,
};
use astarot_core::protocol::input::{RealtimeGeneration, TranscriptionOff, TranscriptionOn};
use astarot_core::protocol::{
    Incoming, Reply, ReplyTo, encode_data, parse_line, request_line, request_line_with_id, response_line_for,
};

#[derive(Default)]
struct Lines(Mutex<Vec<(u16, Option<String>, Value, Instant)>>);

impl Output for Lines {
    fn answer(&self, status: u16, endpoint: Option<&str>, result: &Value) {
        self.0.lock().unwrap().push((status, endpoint.map(str::to_string), result.clone(), Instant::now()));
    }
    fn received(&self, _: &str, _: &Value) {}
    fn note(&self, _: &str) {}
}

impl Lines {
    fn wait(&self, count: usize) -> Vec<(u16, Option<String>, Value, Instant)> {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            let lines = self.0.lock().unwrap().clone();
            if lines.len() >= count || Instant::now() > deadline {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The lines so far, once `endpoint` has been answered (or after 40 s).
    fn wait_for(&self, endpoint: &str) -> Vec<(u16, Option<String>, Value, Instant)> {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            let lines = self.0.lock().unwrap().clone();
            if lines.iter().any(|line| line.1.as_deref() == Some(endpoint)) || Instant::now() > deadline {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn dispatcher(routes: Routes) -> (Arc<Dispatcher>, Arc<Lines>) {
    let lines = Arc::new(Lines::default());
    let dispatcher = Dispatcher::new(routes, lines.clone(), None);
    dispatcher.start(3);
    (dispatcher, lines)
}

#[test]
fn only_an_apply_that_can_select_the_engine_waits_for_startup() {
    let mut routes = Routes::new();
    let endpoint = "/run/apply_model_download";
    routes.add(endpoint, false, |_| Reply::ok(json!(true)));
    let (dispatcher, _) = dispatcher(routes);
    let select = json!({"select_if_empty":true});
    assert_eq!(dispatcher.call(Some(endpoint), &json!({})).status, 200);
    assert_eq!(dispatcher.call(Some(endpoint), &select).status, 423);
    dispatcher.open();
    assert_eq!(dispatcher.call(Some(endpoint), &select).status, 200);
    dispatcher.stop(Duration::from_secs(1));
}

// CT-01 (docs/spec/contracts.md): what status 404 means.
#[test]
fn an_unknown_endpoint_answers_404() {
    let (dispatcher, lines) = dispatcher(Routes::new());
    dispatcher.receive_line(&request_line("/get/data/nothing", None));
    let lines = lines.wait(1);
    assert_eq!((lines[0].0, lines[0].2.clone()), (404, json!("Invalid endpoint")));
    dispatcher.stop(Duration::from_secs(1));
}

#[test]
fn a_failed_typed_message_names_its_row_and_never_echoes_the_text() {
    let mut routes = Routes::new();
    routes.add("/run/send_message_box", false, |data| {
        if data["message"] == json!("panic") {
            panic!("handler failed on purpose");
        }
        Reply::ok(json!(true))
    });
    let (dispatcher, lines) = dispatcher(routes);
    dispatcher.receive_line(&request_line("/run/send_message_box", Some(&json!({ "id": "row-1", "message": "panic" }))));
    let lines = lines.wait(1);
    assert_eq!((lines[0].0, lines[0].2.clone()), (500, json!({ "message": "Internal error", "data": { "id": "row-1" } })));
    dispatcher.stop(Duration::from_secs(1));

    // Without an id there is nothing to name; the plain result stays.
    let (dispatcher, lines) = self::dispatcher(Routes::new());
    dispatcher.receive_line(&request_line("/run/send_message_box", Some(&json!({ "id": "row-2", "message": "secret" }))));
    dispatcher.receive_line(&request_line("/run/send_message_box", Some(&json!({ "message": "secret" }))));
    let lines = lines.wait(2);
    assert!(lines.iter().any(|line| line.2 == json!({ "message": "Invalid endpoint", "data": { "id": "row-2" } })));
    assert!(lines.iter().any(|line| line.2 == json!("Invalid endpoint")));
    assert!(lines.iter().all(|line| !line.2.to_string().contains("secret")));
    dispatcher.stop(Duration::from_secs(1));
}

// CT-01 (docs/spec/contracts.md): the form of a request.
#[test]
fn data_is_decoded_and_bad_data_becomes_an_empty_object() {
    let mut routes = Routes::new();
    routes.add("/set/data/echo", false, |data| Reply::ok(data.clone()));
    let (dispatcher, lines) = dispatcher(routes);
    dispatcher.receive_line(&request_line("/set/data/echo", Some(&json!({ "a": [1, "日本"] }))));
    dispatcher.receive_line(r#"{"endpoint": "/set/data/echo", "data": "not base64!"}"#);
    dispatcher.receive_line(r#"{"endpoint": "/set/data/echo"}"#);
    dispatcher.receive_line("not json");
    dispatcher.receive_line("");
    let lines = lines.wait(3);
    let results: Vec<Value> = lines.iter().map(|l| l.2.clone()).collect();
    assert!(results.contains(&json!({ "a": [1, "日本"] })));
    assert!(results.contains(&json!({})));
    assert!(results.contains(&Value::Null));
    assert_eq!(lines.len(), 3, "a malformed or empty line is skipped without an answer");
    dispatcher.stop(Duration::from_secs(1));
}

#[test]
fn requests_under_one_lock_run_in_order_and_others_run_beside_them() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut routes = Routes::new();
    for name in ["/set/enable/x", "/set/disable/x"] {
        let order = Arc::clone(&order);
        routes.add(name, false, move |data| {
            order.lock().unwrap().push(data.clone());
            std::thread::sleep(Duration::from_millis(80));
            Reply::ok(data.clone())
        });
    }
    routes.add("/get/data/other", false, |_| Reply::ok(json!("other")));
    let (dispatcher, lines) = dispatcher(routes);
    for i in 0..4 {
        let endpoint = if i % 2 == 0 { "/set/enable/x" } else { "/set/disable/x" };
        dispatcher.receive_line(&request_line(endpoint, Some(&json!(i))));
    }
    dispatcher.receive_line(&request_line("/get/data/other", None));
    let lines = lines.wait(5);
    assert_eq!(*order.lock().unwrap(), vec![json!(0), json!(1), json!(2), json!(3)], "enable and disable share one lock");
    assert_eq!(lines[0].1.as_deref(), Some("/get/data/other"), "another lock does not wait behind them");
    dispatcher.stop(Duration::from_secs(1));
}

/// LM Studio and Ollama have no key, but saving the address, checking the saved one, reading the
/// model list and choosing a model each replace or read the server's one connection: they take
/// turns under the server's own lock, as a provider's key requests do (#2020). The other server
/// does not wait for them.
#[test]
fn a_local_server_s_address_its_check_and_its_model_choice_take_turns() {
    for name in ["lmstudio", "ollama"] {
        let lock = format!("/lock/credential/{name}");
        for endpoint in [
            format!("/set/data/{name}_url"),
            format!("/run/{name}_connection"),
            format!("/get/data/selectable_{name}_model_list"),
            format!("/set/data/selected_{name}_model"),
        ] {
            assert_eq!(canonical_lock_key(&endpoint), lock, "{endpoint}");
        }
        let read = format!("/get/data/connected_{name}");
        assert_eq!(canonical_lock_key(&read), read, "what only reads keeps its own lock");
    }

    let order = Arc::new(Mutex::new(Vec::new()));
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Arc::new(Mutex::new(held));
    let mut routes = Routes::new();
    let ollama =
        ["/run/ollama_connection", "/set/data/ollama_url", "/get/data/selectable_ollama_model_list", "/set/data/selected_ollama_model"];
    for endpoint in ollama.into_iter().chain(["/run/lmstudio_connection"]) {
        let (order, held) = (Arc::clone(&order), Arc::clone(&held));
        routes.add(endpoint, false, move |_| {
            order.lock().unwrap().push((endpoint, "starts"));
            if endpoint == "/run/ollama_connection" {
                // A check that takes its time: it ends only when the test lets it, after the other
                // server has answered. The save, the list and the choice wait for it.
                let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
            }
            order.lock().unwrap().push((endpoint, "ends"));
            Reply::ok(json!(true))
        });
    }
    let (dispatcher, lines) = dispatcher(routes);
    for endpoint in ollama.into_iter().chain(["/run/lmstudio_connection"]) {
        dispatcher.receive_line(&request_line(endpoint, None));
    }
    let answered: Vec<_> = lines.wait_for("/run/lmstudio_connection").into_iter().map(|line| line.1).collect();
    assert_eq!(
        answered,
        [Some("/run/lmstudio_connection".to_string())],
        "the other server does not wait, and the save, the list and the choice wait for the check"
    );
    release.send(()).unwrap();
    lines.wait(5);
    let ran: Vec<_> = order.lock().unwrap().iter().copied().filter(|(endpoint, _)| endpoint.contains("ollama")).collect();
    let in_turn: Vec<_> = ollama.into_iter().flat_map(|endpoint| [(endpoint, "starts"), (endpoint, "ends")]).collect();
    assert_eq!(ran, in_turn, "one at a time, in the order they came");
    dispatcher.stop(Duration::from_secs(1));
}

/// Google Cloud's key and Papago's Client ID and secret take turns as the other providers' keys
/// do (`docs/spec/ipc-protocol.md`, "Concurrency and locks"). A save checks the key with the
/// service before it takes the shared credential lock, so a delete sent right behind it ran
/// meanwhile, and the save then put the deleted key back (`docs/spec/atomicity.md`, RV-05). The
/// delete now waits for the save.
#[test]
fn google_cloud_and_papago_keys_take_turns_as_the_other_keys_do() {
    for (name, endpoints) in [
        ("google_cloud", &["/set/data/google_cloud_auth_key", "/delete/data/google_cloud_auth_key"][..]),
        ("papago", &["/set/data/papago_auth_key", "/delete/data/papago_auth_key", "/set/data/papago_client_id"][..]),
    ] {
        let lock = format!("/lock/credential/{name}");
        for endpoint in endpoints {
            assert_eq!(canonical_lock_key(endpoint), lock, "{endpoint}");
        }
    }
    for read in ["/get/data/google_cloud_auth_key", "/get/data/papago_auth_key", "/get/data/papago_client_id"] {
        assert_eq!(canonical_lock_key(read), read, "what only reads keeps its own lock");
    }
}

#[test]
fn a_stop_of_typing_never_overtakes_its_start() {
    // [`test_mainloop_typing_order.py`]: the start and the stop of the typing indicator share a
    // lock, held until the handler ends, and keep their order while start-up is not over.
    //
    // [`test_mainloop_typing_order.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_mainloop_typing_order.py
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut routes = Routes::new();
    for (name, value) in [("/run/typing_message_box", true), ("/run/stop_typing_message_box", false)] {
        let order = Arc::clone(&order);
        routes.add(name, true, move |_| {
            if value {
                // A start that takes its time: a stop on another worker must wait for it.
                std::thread::sleep(Duration::from_millis(150));
            }
            order.lock().unwrap().push(value);
            Reply::ok(json!(true))
        });
    }
    routes.add("/get/data/other", false, |_| Reply::ok(json!("other")));
    let (dispatcher, lines) = dispatcher(routes);
    for _ in 0..2 {
        dispatcher.receive_line(&request_line("/run/typing_message_box", None));
        dispatcher.receive_line(&request_line("/run/stop_typing_message_box", None));
    }
    dispatcher.receive_line(&request_line("/get/data/other", None));
    std::thread::sleep(Duration::from_millis(300));
    assert!(order.lock().unwrap().is_empty(), "nothing ran before start-up ended");
    dispatcher.open();
    let lines = lines.wait(5);
    assert_eq!(*order.lock().unwrap(), [true, false, true, false]);
    assert_eq!(lines[0].1.as_deref(), Some("/get/data/other"));
    dispatcher.stop(Duration::from_secs(1));
}

#[test]
fn an_endpoint_waiting_for_start_up_is_served_when_it_ends() {
    let mut routes = Routes::new();
    routes.add("/run/send_message_box", true, |_| Reply::ok(json!("sent")));
    routes.add("/get/data/version", false, |_| Reply::ok(json!("1")));
    let (dispatcher, lines) = dispatcher(routes);
    dispatcher.receive_line(&request_line("/run/send_message_box", Some(&json!({}))));
    dispatcher.receive_line(&request_line("/get/data/version", None));
    std::thread::sleep(Duration::from_millis(300));
    let early = lines.0.lock().unwrap().clone();
    assert_eq!(early.len(), 1, "only the open endpoint answered before start-up ended");
    assert_eq!(early[0].1.as_deref(), Some("/get/data/version"));
    dispatcher.open();
    let lines = lines.wait(2);
    assert_eq!((lines[1].0, lines[1].2.clone()), (200, json!("sent")));
    dispatcher.stop(Duration::from_secs(1));
}

#[test]
fn a_request_that_waits_for_start_up_too_long_answers_423() {
    let mut routes = Routes::new();
    routes.add("/set/enable/translation", true, |_| Reply::ok(json!(true)));
    let (dispatcher, lines) = dispatcher(routes);
    let start = Instant::now();
    dispatcher.receive_line(&request_line("/set/enable/translation", None));
    let lines = lines.wait(1);
    assert_eq!((lines[0].0, lines[0].2.clone()), (423, json!("Locked endpoint")));
    let waited = lines[0].3 - start;
    assert!(waited >= Duration::from_secs(29) && waited < Duration::from_secs(36), "about 30 s: {waited:?}");
    dispatcher.stop(Duration::from_secs(1));
}

/// A read under the lock of a write that waits for start-up stays behind it however long start-up
/// takes. The write takes the lock for a moment on each try, only to find that start-up has not
/// ended, and those moments do not start the read's 20 s (#2056).
#[test]
fn a_read_behind_a_write_waiting_for_start_up_does_not_give_up_while_start_up_runs() {
    let mut routes = Routes::new();
    routes.add("/set/data/ollama_url", true, |_| Reply::ok(json!("saved")));
    routes.add("/get/data/selectable_ollama_model_list", false, |_| Reply::ok(json!(["model"])));
    let (dispatcher, lines) = dispatcher(routes);
    dispatcher.receive_line(&request_line("/set/data/ollama_url", Some(&json!("http://127.0.0.1:11434"))));
    dispatcher.receive_line(&request_line("/get/data/selectable_ollama_model_list", None));
    std::thread::sleep(Duration::from_secs(22));
    let early = lines.0.lock().unwrap().clone();
    assert!(early.is_empty(), "answered while start-up ran: {early:?}");
    dispatcher.open();
    let answers: Vec<_> = lines.wait(2).into_iter().map(|line| (line.0, line.1, line.2)).collect();
    assert_eq!(
        answers,
        vec![
            (200, Some("/set/data/ollama_url".to_string()), json!("saved")),
            (200, Some("/get/data/selectable_ollama_model_list".to_string()), json!(["model"])),
        ]
    );
    dispatcher.stop(Duration::from_secs(1));
}

// CT-01 (docs/spec/contracts.md): what status 423 means.
#[test]
fn a_request_kept_from_its_lock_too_long_answers_423_without_running() {
    let runs = Arc::new(AtomicUsize::new(0));
    let mut routes = Routes::new();
    let counter = Arc::clone(&runs);
    routes.add("/run/slow", false, move |data| {
        counter.fetch_add(1, Ordering::SeqCst);
        if data == &json!("first") {
            std::thread::sleep(Duration::from_secs(21));
        }
        Reply::ok(data.clone())
    });
    let (dispatcher, lines) = dispatcher(routes);
    let start = Instant::now();
    dispatcher.receive_line(&request_line("/run/slow", Some(&json!("first"))));
    dispatcher.receive_line(&request_line("/run/slow", Some(&json!("second"))));
    let lines = lines.wait(2);
    let busy = lines.iter().find(|l| l.0 == 423).expect("the second request gave up");
    assert_eq!(busy.2, json!("Locked endpoint (busy)"));
    let waited = busy.3 - start;
    assert!(waited >= Duration::from_secs(19) && waited < Duration::from_secs(21), "about 20 s: {waited:?}");
    assert_eq!(runs.load(Ordering::SeqCst), 1, "it never ran");
    dispatcher.stop(Duration::from_secs(1));
}

// CT-20 (docs/spec/contracts.md): a stop is answered while other work holds every worker.
#[test]
fn a_stop_request_skips_a_busy_queue() {
    let mut routes = Routes::new();
    for name in ["/run/a", "/run/b", "/run/c", "/run/d"] {
        routes.add(name, false, |_| {
            std::thread::sleep(Duration::from_millis(1500));
            Reply::ok(json!(true))
        });
    }
    routes.add("/run/stop_voice", false, |_| Reply::ok(json!("stopped")));
    let (dispatcher, lines) = dispatcher(routes);
    for name in ["/run/a", "/run/b", "/run/c", "/run/d"] {
        dispatcher.receive_line(&request_line(name, None));
    }
    std::thread::sleep(Duration::from_millis(50));
    let start = Instant::now();
    dispatcher.receive_line(&request_line("/run/stop_voice", None));
    let lines = lines.wait(1);
    assert_eq!(lines[0].1.as_deref(), Some("/run/stop_voice"));
    assert!(lines[0].3 - start < Duration::from_millis(250), "answered at once while every worker was busy");
    dispatcher.stop(Duration::from_secs(3));
}

// CT-20 (docs/spec/contracts.md): every stop request, mute_voice and disable_tts among them and
// not only stop_voice, is answered at once while other work holds every worker.
#[test]
fn every_stop_request_skips_a_busy_queue() {
    for name in ["/run/stop_voice", "/run/mute_voice", "/run/disable_tts"] {
        assert!(IMMEDIATE_ENDPOINTS.contains(&name), "{name} skips the queue");
    }
    let busy = ["/run/a", "/run/b", "/run/c", "/run/d"];
    let mut routes = Routes::new();
    for name in busy {
        routes.add(name, false, |_| {
            std::thread::sleep(Duration::from_millis(1500));
            Reply::ok(json!(true))
        });
    }
    for name in IMMEDIATE_ENDPOINTS {
        routes.add(name, false, |_| Reply::ok(json!("stopped")));
    }
    let (dispatcher, lines) = dispatcher(routes);
    for name in busy {
        dispatcher.receive_line(&request_line(name, None));
    }
    std::thread::sleep(Duration::from_millis(50));
    let start = Instant::now();
    for name in IMMEDIATE_ENDPOINTS {
        dispatcher.receive_line(&request_line(name, None));
    }
    let lines = lines.wait(IMMEDIATE_ENDPOINTS.len());
    assert!(lines.len() >= IMMEDIATE_ENDPOINTS.len(), "not every stop was answered: {lines:?}");
    let stops = &lines[..IMMEDIATE_ENDPOINTS.len()];
    let answered: Vec<&str> = stops.iter().map(|line| line.1.as_deref().unwrap_or_default()).collect();
    assert_eq!(answered, IMMEDIATE_ENDPOINTS, "every stop is answered before the busy work");
    for line in stops {
        assert_eq!(line.0, 200, "{:?}", line.1);
        assert!(line.3 - start < Duration::from_millis(250), "{:?} answered at once while every worker was busy", line.1);
    }
    dispatcher.stop(Duration::from_secs(3));
}

// CT-31 (docs/spec/contracts.md): a request that names an origin the core does not know is refused
// before its handler runs, whatever it asks for.
#[test]
fn a_request_from_an_unknown_origin_is_refused() {
    let ran = Arc::new(AtomicUsize::new(0));
    let mut routes = Routes::new();
    for endpoint in ["/set/data/selected_tab_no", "/run/shutdown"] {
        let ran = Arc::clone(&ran);
        routes.add(endpoint, false, move |d| {
            ran.fetch_add(1, Ordering::SeqCst);
            Reply::ok(d.clone())
        });
    }
    let (dispatcher, lines) = dispatcher(routes);
    let relayed = |endpoint: &str, origin: &str| {
        format!(r#"{{"endpoint": "{endpoint}", "data": "{}", "origin": "{origin}"}}"#, encode_data(&json!("2")))
    };
    // "vr_panel" named the VR UI until it was removed.
    dispatcher.receive_line(&relayed("/set/data/selected_tab_no", "vr_panel"));
    dispatcher.receive_line(&relayed("/set/data/selected_tab_no", "elsewhere"));
    dispatcher.receive_line(&relayed("/run/shutdown", "elsewhere"));
    let lines = lines.wait(3);
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|l| l.0 == 403 && l.2 == json!({ "error_code": "request_origin_refused" })), "{lines:?}");
    assert_eq!(ran.load(Ordering::SeqCst), 0, "no handler ran");
    dispatcher.stop(Duration::from_secs(1));
}

// #1236: the settings window asks for what the main window may, and its answers name it, so each
// window tells its own answers from the other's. The main window's answers name no origin.
#[derive(Default)]
struct Origins(Mutex<Vec<(u16, Option<String>, Option<Value>)>>);

impl Output for Origins {
    fn answer(&self, status: u16, endpoint: Option<&str>, result: &Value) {
        let _ = result;
        self.0.lock().unwrap().push((status, endpoint.map(str::to_string), None));
    }
    fn answer_for(&self, status: u16, endpoint: Option<&str>, _: &Value, to: &ReplyTo) {
        self.0.lock().unwrap().push((status, endpoint.map(str::to_string), to.origin.clone()));
    }
    fn received(&self, _: &str, _: &Value) {}
    fn note(&self, _: &str) {}
}

// #1327: the answer to a request repeats its request_id, so the UI matches the answer to the one
// request that asked, whether the request waited in the queue, was answered at once or refused.
#[derive(Default)]
struct RequestIds(Mutex<Vec<(u16, Option<String>, ReplyTo)>>);

impl Output for RequestIds {
    fn answer(&self, status: u16, endpoint: Option<&str>, _: &Value) {
        self.0.lock().unwrap().push((status, endpoint.map(str::to_string), ReplyTo::default()));
    }
    fn answer_for(&self, status: u16, endpoint: Option<&str>, _: &Value, to: &ReplyTo) {
        self.0.lock().unwrap().push((status, endpoint.map(str::to_string), to.clone()));
    }
    fn received(&self, _: &str, _: &Value) {}
    fn note(&self, _: &str) {}
}

#[test]
fn an_answer_repeats_the_request_id_of_its_request() {
    let mut routes = Routes::new();
    routes.add("/set/data/osc_port", false, |d| Reply::ok(d.clone()));
    routes.add("/run/stop_voice", false, |_| Reply::ok(json!(true)));
    let ids = Arc::new(RequestIds::default());
    let dispatcher = Dispatcher::new(routes, ids.clone(), None);
    dispatcher.start(3);
    let line = |endpoint: &str, extra: &str| {
        format!(r#"{{"endpoint": "{endpoint}", "data": "{}"{extra}}}"#, encode_data(&json!(9001)))
    };
    dispatcher.receive_line(&line("/set/data/osc_port", r#", "request_id": "queued""#));
    dispatcher.receive_line(&line("/run/stop_voice", r#", "request_id": "at-once""#));
    dispatcher.receive_line(&line("/set/data/osc_port", r#", "request_id": "relayed", "origin": "elsewhere""#));
    dispatcher.receive_line(&line("/set/data/osc_port", ""));
    let deadline = Instant::now() + Duration::from_secs(10);
    while ids.0.lock().unwrap().len() < 4 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut answers = ids.0.lock().unwrap().clone();
    answers.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    let to = |id: Option<&str>, origin: Option<&str>| ReplyTo { origin: origin.map(|o| json!(o)), request_id: id.map(str::to_string) };
    assert_eq!(answers, vec![
        (200, Some("/run/stop_voice".to_string()), to(Some("at-once"), None)),
        (200, Some("/set/data/osc_port".to_string()), to(None, None)),
        (200, Some("/set/data/osc_port".to_string()), to(Some("queued"), None)),
        (403, Some("/set/data/osc_port".to_string()), to(Some("relayed"), Some("elsewhere"))),
    ]);
    dispatcher.stop(Duration::from_secs(1));
}

#[test]
fn request_line_with_id_round_trips_through_parse_line() {
    let bare = parse_line(&request_line_with_id("/get/data/feature_readiness", None, "req-1"));
    match bare {
        Incoming::Request(request) => {
            assert_eq!(request.endpoint.as_deref(), Some("/get/data/feature_readiness"));
            assert_eq!(request.data, Value::Null);
            assert_eq!(request.reply_to.request_id.as_deref(), Some("req-1"));
        }
        other => panic!("expected request: {other:?}"),
    }

    let with_data = parse_line(&request_line_with_id("/set/data/osc_port", Some(&json!(9001)), "req-2"));
    match with_data {
        Incoming::Request(request) => {
            assert_eq!(request.endpoint.as_deref(), Some("/set/data/osc_port"));
            assert_eq!(request.data, json!(9001));
            assert_eq!(request.reply_to.request_id.as_deref(), Some("req-2"));
        }
        other => panic!("expected request: {other:?}"),
    }
}

#[test]
fn only_a_short_string_is_taken_as_a_request_id() {
    let request_id = |line: &str| match parse_line(line) {
        Incoming::Request(request) => request.reply_to.request_id,
        other => panic!("not a request: {other:?}"),
    };
    assert_eq!(request_id(r#"{"endpoint": "/x", "request_id": "a-1"}"#).as_deref(), Some("a-1"));
    assert_eq!(request_id(r#"{"endpoint": "/x"}"#), None);
    assert_eq!(request_id(r#"{"endpoint": "/x", "request_id": 7}"#), None);
    assert_eq!(request_id(r#"{"endpoint": "/x", "request_id": ""}"#), None);
    let longest = "a".repeat(astarot_core::protocol::REQUEST_ID_MAX_LEN);
    assert_eq!(request_id(&format!(r#"{{"endpoint": "/x", "request_id": "{longest}"}}"#)), Some(longest.clone()));
    assert_eq!(request_id(&format!(r#"{{"endpoint": "/x", "request_id": "{longest}a"}}"#)), None);
}

// CT-01 (docs/spec/contracts.md): the form of an answer line.
#[test]
fn an_answer_line_names_the_origin_and_request_id_only_when_the_request_had_them() {
    let line = |to: &ReplyTo| serde_json::from_str::<Value>(&response_line_for(200, Some("/x"), &json!(1), to)).unwrap();
    assert_eq!(line(&ReplyTo::default()), json!({ "status": 200, "endpoint": "/x", "result": 1 }));
    assert_eq!(
        line(&ReplyTo { origin: Some(json!("settings")), request_id: Some("r1".into()) }),
        json!({ "status": 200, "endpoint": "/x", "result": 1, "origin": "settings", "request_id": "r1" })
    );
    assert_eq!(
        line(&ReplyTo { origin: None, request_id: Some("r2".into()) }),
        json!({ "status": 200, "endpoint": "/x", "result": 1, "request_id": "r2" })
    );
}

#[test]
fn the_settings_window_may_ask_for_anything_and_its_answers_name_it() {
    let mut routes = Routes::new();
    routes.add("/set/data/deepl_auth_key", false, |d| Reply::ok(d.clone()));
    routes.add("/run/stop_voice", false, |_| Reply::ok(json!(true)));
    let origins = Arc::new(Origins::default());
    let dispatcher = Dispatcher::new(routes, origins.clone(), None);
    dispatcher.start(3);
    let line = |endpoint: &str, origin: Option<&str>| match origin {
        Some(origin) => format!(r#"{{"endpoint": "{endpoint}", "data": "{}", "origin": "{origin}"}}"#, encode_data(&json!("2"))),
        None => request_line(endpoint, Some(&json!("2"))),
    };
    dispatcher.receive_line(&line("/set/data/deepl_auth_key", Some("settings")));
    // A request answered at once names it too.
    dispatcher.receive_line(&line("/run/stop_voice", Some("settings")));
    dispatcher.receive_line(&line("/set/data/deepl_auth_key", None));
    let deadline = Instant::now() + Duration::from_secs(10);
    while origins.0.lock().unwrap().len() < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut answers = origins.0.lock().unwrap().clone();
    answers.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    assert_eq!(answers, vec![
        (200, Some("/run/stop_voice".to_string()), Some(json!("settings"))),
        (200, Some("/set/data/deepl_auth_key".to_string()), None),
        (200, Some("/set/data/deepl_auth_key".to_string()), Some(json!("settings"))),
    ]);
    dispatcher.stop(Duration::from_secs(1));
}

// CT-01 (docs/spec/contracts.md): what status 500 means.
#[test]
fn a_failing_handler_answers_500_and_the_next_request_still_runs() {
    let mut routes = Routes::new();
    routes.add("/run/broken", false, |_| panic!("broken on purpose"));
    routes.add("/get/data/fine", false, |_| Reply::ok(json!(1)));
    let (dispatcher, lines) = dispatcher(routes);
    dispatcher.receive_line(&request_line("/run/broken", None));
    dispatcher.receive_line(&request_line("/get/data/fine", None));
    let lines = lines.wait(2);
    assert!(lines.iter().any(|l| l.0 == 500 && l.2 == json!("Internal error")));
    assert!(lines.iter().any(|l| l.0 == 200));
    dispatcher.stop(Duration::from_secs(1));
}

#[test]
fn typed_commands_share_lock_keys_with_legacy_wire_requests() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut routes = Routes::new();
    {
        let order = Arc::clone(&order);
        routes.add("/set/disable/translation", false, move |_| {
            order.lock().unwrap().push("wire_disable");
            std::thread::sleep(Duration::from_millis(60));
            Reply::ok(json!(false))
        });
    }
    let cmd_order = Arc::clone(&order);
    let hooks = CommandHooks {
        handle: Arc::new(move |cmd| match cmd {
            CoreCommand::EnableTranslation => {
                cmd_order.lock().unwrap().push("typed_enable");
                std::thread::sleep(Duration::from_millis(60));
                Reply::ok(json!(true))
            }
            CoreCommand::GetVoiceStatus => Reply::ok(json!({ "ok": true })),
            other => Reply::status(404, format!("unexpected {other:?}")),
        }),
        stamp: None,
        publish: None,
    };
    let lines = Arc::new(Lines::default());
    let dispatcher = Dispatcher::with_commands(routes, lines.clone(), None, Some(hooks));
    dispatcher.open();
    dispatcher.start(3);

    dispatcher.receive_command(CoreCommand::EnableTranslation, ReplyTo::default());
    dispatcher.receive_line(&request_line("/set/disable/translation", None));
    dispatcher.receive_command(CoreCommand::EnableTranslation, ReplyTo::default());
    dispatcher.receive_command(CoreCommand::GetVoiceStatus, ReplyTo::default());

    let answered = lines.wait(4);
    assert_eq!(
        *order.lock().unwrap(),
        vec!["typed_enable", "wire_disable", "typed_enable"],
        "typed commands and legacy wire requests serialize in FIFO order under one LockKey"
    );
    assert_eq!(
        answered[0].1.as_deref(),
        Some("/get/data/voice_status"),
        "an independent typed command runs beside a busy lock"
    );
    assert_eq!(LockKey::for_endpoint("/set/disable/translation"), CoreCommand::EnableTranslation.lock_key());
    dispatcher.stop(Duration::from_secs(1));
}

#[test]
fn typed_wait_command_waits_for_startup_and_runs_when_open() {
    let hooks = CommandHooks {
        handle: Arc::new(|cmd| match cmd {
            CoreCommand::EnableTranslation => Reply::ok(json!(true)),
            CoreCommand::GetVoiceStatus => Reply::ok(json!({ "ready": false })),
            _ => Reply::status(404, "Invalid endpoint"),
        }),
        stamp: None,
        publish: None,
    };
    let lines = Arc::new(Lines::default());
    let dispatcher = Dispatcher::with_commands(Routes::new(), lines.clone(), None, Some(hooks));
    dispatcher.start(3);

    dispatcher.receive_command(CoreCommand::EnableTranslation, ReplyTo::default());
    dispatcher.receive_command(CoreCommand::GetVoiceStatus, ReplyTo::default());
    let first = lines.wait(1);
    assert_eq!(first[0].1.as_deref(), Some("/get/data/voice_status"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(lines.0.lock().unwrap().len(), 1, "WAIT command stays queued before startup ends");

    dispatcher.open();
    let all = lines.wait(2);
    assert_eq!((all[1].0, all[1].1.as_deref(), all[1].2.clone()), (200, Some("/set/enable/translation"), json!(true)));
    dispatcher.stop(Duration::from_secs(1));
}

// CT-20 (docs/spec/contracts.md): a typed stop command is answered while other work holds every worker.
#[test]
fn typed_immediate_stop_skips_busy_queue() {
    let mut routes = Routes::new();
    for name in ["/run/a", "/run/b", "/run/c", "/run/d"] {
        routes.add(name, false, |_| {
            std::thread::sleep(Duration::from_millis(1200));
            Reply::ok(json!(true))
        });
    }
    let hooks = CommandHooks {
        handle: Arc::new(|cmd| match cmd {
            CoreCommand::StopVoice => Reply::ok(json!("stopped")),
            _ => Reply::status(404, "Invalid endpoint"),
        }),
        stamp: None,
        publish: None,
    };
    let lines = Arc::new(Lines::default());
    let dispatcher = Dispatcher::with_commands(routes, lines.clone(), None, Some(hooks));
    dispatcher.start(3);

    for name in ["/run/a", "/run/b", "/run/c", "/run/d"] {
        dispatcher.receive_line(&request_line(name, None));
    }
    std::thread::sleep(Duration::from_millis(50));
    let start = Instant::now();
    dispatcher.receive_command(CoreCommand::StopVoice, ReplyTo { origin: None, request_id: Some("stop-typed".into()) });
    let answered = lines.wait(1);
    assert_eq!((answered[0].0, answered[0].1.as_deref(), answered[0].2.clone()), (200, Some("/run/stop_voice"), json!("stopped")));
    assert!(answered[0].3 - start < Duration::from_millis(250), "immediate command answered without waiting for workers");
    dispatcher.stop(Duration::from_secs(3));
}

#[test]
fn typed_command_stamps_publishes_echoes_request_id_and_handles_origin_and_panic() {
    let hooks = CommandHooks {
        handle: Arc::new(|cmd| match cmd {
            CoreCommand::EnableTranscriptionSend(on) => {
                assert_eq!(on.generation, RealtimeGeneration::At(42));
                assert_eq!(on.mute_sync_losses, Some(7));
                Reply::ok(json!(true))
            }
            CoreCommand::DisableTranscriptionSend(_) => panic!("typed panic on purpose"),
            CoreCommand::GetVoiceRoute => Reply::ok(json!({ "phase": "open" })),
            _ => Reply::status(404, "Invalid endpoint"),
        }),
        stamp: Some(Arc::new(|cmd| {
            if let CoreCommand::EnableTranscriptionSend(on) = cmd {
                on.generation = RealtimeGeneration::At(42);
                on.mute_sync_losses = Some(7);
            }
        })),
        publish: Some(Arc::new(|cmd, status, result, send| {
            if status == 200 && matches!(cmd, CoreCommand::EnableTranscriptionSend(on) if on.settings_resume) {
                send(&json!("published_under_lock"));
            } else {
                send(result);
            }
        })),
    };
    let ids = Arc::new(RequestIds::default());
    let dispatcher = Dispatcher::with_commands(Routes::new(), ids.clone(), None, Some(hooks));
    dispatcher.open();
    dispatcher.start(2);

    dispatcher.receive_command(
        CoreCommand::EnableTranscriptionSend(TranscriptionOn::settings_resume()),
        ReplyTo { origin: Some(json!("settings")), request_id: Some("req-stamp".into()) },
    );
    dispatcher.receive_command(
        CoreCommand::GetVoiceRoute,
        ReplyTo { origin: Some(json!("elsewhere")), request_id: Some("req-refused".into()) },
    );
    dispatcher.receive_command(
        CoreCommand::DisableTranscriptionSend(TranscriptionOff::default()),
        ReplyTo { origin: None, request_id: Some("req-panic".into()) },
    );
    dispatcher.receive_command(
        CoreCommand::GetVoiceRoute,
        ReplyTo { origin: None, request_id: Some("req-after-panic".into()) },
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    while ids.0.lock().unwrap().len() < 4 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut answers = ids.0.lock().unwrap().clone();
    answers.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    let to = |id: &str, origin: Option<&str>| ReplyTo { origin: origin.map(|o| json!(o)), request_id: Some(id.into()) };
    assert_eq!(answers, vec![
        (200, Some("/get/data/voice_route".to_string()), to("req-after-panic", None)),
        (200, Some("/set/enable/transcription_send".to_string()), to("req-stamp", Some("settings"))),
        (403, Some("/get/data/voice_route".to_string()), to("req-refused", Some("elsewhere"))),
        (500, Some("/set/disable/transcription_send".to_string()), to("req-panic", None)),
    ]);
    dispatcher.stop(Duration::from_secs(1));
}
