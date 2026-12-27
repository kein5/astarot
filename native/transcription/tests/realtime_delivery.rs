//! Realtime caption and final delivery (`realtime/delivery.rs`): payload shape, translation and
//! outcome settlement, quiet/held/revoked/filtered/failed arms, `Output` commit guarantees, queue
//! overflow, 2-second expiry window, close timeout, and shutdown against the shared `FakeAsr` and
//! `FakeCapture` stand-ins.

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use astarot_test_fakes::asr::{FakeAsr, RealtimeFault};
use astarot_test_fakes::transcription_capture::{FakeCapture, speech};
use astarot_transcription::capture::Source;
use astarot_transcription::realtime::delivery::{Admission, Current, Delivery, Display, FinalTranscript, Output, Process, Publish, monotonic_ns};
use astarot_transcription::realtime::{Code, Session};
use common::{diagnostics, endpoint, eventually_or, eventually_within, session_options};
use serde_json::{Value, json};

fn display(log: &Arc<Mutex<Vec<Value>>>) -> Arc<dyn Fn(Display) + Send + Sync> {
    let log = log.clone();
    Arc::new(move |row| log.lock().unwrap().push(row.payload()))
}

fn start_session(asr: &FakeAsr, capture: &FakeCapture, diag: Option<astarot_transcription::diagnostics::Diagnostics>) -> Session {
    let mut options = session_options(&asr.base());
    options.diagnostics = diag;
    let session = Session::new(
        Source::Mic,
        options,
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture.clone()),
    );
    session.start().unwrap();
    eventually_or(
        "session ready",
        || session.state() == "ready",
        || format!("state={} error={:?}", session.state(), session.error()),
    );
    session
}

#[test]
fn monotonic_ns_is_non_decreasing_and_tracks_elapsed_time() {
    let t0 = Instant::now();
    let n0 = monotonic_ns(t0);
    std::thread::sleep(Duration::from_millis(15));
    let t1 = Instant::now();
    let n1 = monotonic_ns(t1);
    assert!(n0 > 0);
    assert!(n1 >= n0 + 10_000_000, "n0={n0} n1={n1}");
}

#[test]
fn delivers_partial_final_translated_and_outcome_with_diagnostics_and_on_stopped() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "hello world".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.hear(Source::Mic, &[speech(300)]);
    let (diag, log) = diagnostics();
    let session = start_session(&asr, &capture, Some(diag));

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let (item2_queued_tx, item2_queued_rx) = channel();
    let item2_queued_tx = Mutex::new(Some(item2_queued_tx));
    let item2_queued_rx = Mutex::new(item2_queued_rx);
    let pub_log = Arc::clone(&published);
    let publish: Publish = Arc::new(move |value| {
        if value["item_id"] == "item_2"
            && value["state"] == "final"
            && let Some(tx) = item2_queued_tx.lock().unwrap().take()
        {
            let _ = tx.send(());
        }
        pub_log.lock().unwrap().push(value);
        true
    });
    let process: Process = Arc::new(move |update, current, output| {
        assert!(current());
        if update.item_id() == "item_1" {
            // Wait until item_2's final is queued, then hold 35 ms so both `realtime_queue_ms`
            // (for item_2) and `realtime_total_ms` (for item_1) are deterministically >= 20 ms.
            let _ = item2_queued_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(35));
        }
        assert!(output(&mut || true));
        Ok(Some(json!({
            "original": update.text(),
            "translations": ["こんにちは世界"],
        })))
    });
    let admitted: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
    let errors = Arc::new(Mutex::new(Vec::<Code>::new()));
    let err_log = Arc::clone(&errors);
    let stopped = Arc::new(AtomicUsize::new(0));
    let stopped_flag = Arc::clone(&stopped);

    let delivery = Delivery::new(
        session,
        display(&published),
        Arc::new(move |_| Admission {
            publish: Arc::clone(&publish),
            process: Arc::clone(&process),
            admitted: Arc::clone(&admitted),
            quiet: false,
            held: false,
        }),
        Arc::new(move |code| err_log.lock().unwrap().push(code)),
        Box::new(move || {
            stopped_flag.fetch_add(1, Ordering::SeqCst);
        }),
    );
    delivery.start().unwrap();

    // Trigger two utterances back-to-back: item_1 sleeps 30 ms in `process`, so item_2 waits in
    // the queue long enough to give a measurable `realtime_queue_ms` in milliseconds.
    asr.behaviour.realtime_announce.fetch_add(2, Ordering::SeqCst);
    eventually_or(
        "both outcome payloads published",
        || published.lock().unwrap().iter().filter(|p| p["state"] == "outcome").count() >= 2,
        || format!("published={:?}", *published.lock().unwrap()),
    );

    let items = published.lock().unwrap().clone();
    let partial = items.iter().find(|p| p["state"] == "partial").expect("partial payload");
    assert_eq!(partial["source"], "mic");
    assert_eq!(partial["translations"], json!([]));
    assert!(partial["expires_ns"].as_u64().unwrap() > 0);

    let final_p = items.iter().find(|p| p["state"] == "final").expect("final payload");
    let item_id = final_p["item_id"].as_str().unwrap();
    let final_rev = final_p["revision"].as_u64().unwrap();
    assert_eq!(final_p["text"], "hello world");

    let translated = items.iter().find(|p| p["state"] == "translated").expect("translated payload");
    assert_eq!(translated["item_id"], item_id);
    assert_eq!(translated["revision"], final_rev + 1);
    assert_eq!(translated["original"], "hello world");
    assert_eq!(translated["translations"], json!(["こんにちは世界"]));

    let outcome = items.iter().find(|p| p["state"] == "outcome").expect("outcome payload");
    assert_eq!(outcome["item_id"], item_id);
    assert_eq!(outcome["revision"], final_rev + 2);
    assert_eq!(outcome["outcome"], "delivered");
    assert_eq!(outcome["reason"], Value::Null);

    assert!(errors.lock().unwrap().is_empty());
    assert!(delivery.close(Duration::from_secs(2)));
    assert_eq!(stopped.load(Ordering::SeqCst), 1);

    let lines = log.lock().unwrap().clone();
    let summary = lines
        .iter()
        .find(|l| {
            l.contains("[utterance-summary][mic] reason=stop")
                && l.contains("realtime_delivery=2")
                && l.contains("realtime_processed=2")
        })
        .unwrap_or_else(|| panic!("expected realtime delivery diagnostics summary, got {lines:?}"));
    // Extract `realtime_total_ms(...max=X)` and `realtime_queue_ms(...max=Y)` to verify ms scale.
    let extract_max = |metric: &str| -> f64 {
        let start = summary.find(metric).unwrap_or_else(|| panic!("missing {metric} in {summary}"));
        let tail = &summary[start..];
        let max_pos = tail.find("max=").unwrap() + 4;
        let end = tail[max_pos..].find(')').unwrap();
        tail[max_pos..max_pos + end].parse::<f64>().unwrap()
    };
    let total_ms = extract_max("realtime_total_ms(");
    let queue_ms = extract_max("realtime_queue_ms(");
    assert!(
        (20.0..500.0).contains(&total_ms),
        "realtime_total_ms should be in ms (~30ms+), got {total_ms} from {summary}"
    );
    assert!(
        (5.0..500.0).contains(&queue_ms),
        "realtime_queue_ms should be in ms (queued behind item_1), got {queue_ms} from {summary}"
    );
}

#[test]
fn settles_empty_quiet_held_and_revoked_finals_without_invoking_process() {
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = start_session(&asr, &capture, None);

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let process_calls = Arc::new(AtomicUsize::new(0));
    let final_index = Arc::new(AtomicUsize::new(0));

    let pub_log = Arc::clone(&published);
    let proc_calls = Arc::clone(&process_calls);
    let idx = Arc::clone(&final_index);

    let delivery = Delivery::new(
        session,
        display(&published),
        Arc::new(move |_| {
            let log = Arc::clone(&pub_log);
            let publish: Publish = Arc::new(move |value| {
                log.lock().unwrap().push(value);
                true
            });
            let calls = Arc::clone(&proc_calls);
            let process: Process = Arc::new(move |_, _, _| {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(None)
            });
            let mode = idx.fetch_add(1, Ordering::SeqCst);
            Admission {
                publish,
                process,
                admitted: Arc::new(move || mode != 2),
                quiet: mode == 0,
                held: mode == 1,
            }
        }),
        Arc::new(|_| {}),
        Box::new(|| {}),
    );
    delivery.start().unwrap();

    // 1. Whitespace-only final -> discarded, no outcome.
    *asr.behaviour.text.lock().unwrap() = "   ".into();
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    eventually_or(
        "empty final discarded",
        || published.lock().unwrap().iter().any(|p| p["state"] == "discarded" && p["text"] == ""),
        || format!("published={:?}", *published.lock().unwrap()),
    );

    assert_eq!(final_index.load(Ordering::SeqCst), 0, "an empty final reached admission");

    // 2. quiet, 3. held, 4. immediately revoked.
    *asr.behaviour.text.lock().unwrap() = "spoken".into();
    for expected_reason in ["quiet", "held", "revoked"] {
        asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
        eventually_or(
            &format!("settled with reason {expected_reason}"),
            || {
                published
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|p| p["state"] == "outcome" && p["outcome"] == "not_delivered" && p["reason"] == expected_reason)
            },
            || format!("published={:?}", *published.lock().unwrap()),
        );
    }

    assert_eq!(process_calls.load(Ordering::SeqCst), 0);
    assert!(delivery.close(Duration::from_secs(2)));
    assert!(
        !published.lock().unwrap().iter().any(|p| p["item_id"] == "item_1" && p["state"] == "outcome"),
        "empty discarded final must not emit an outcome: {:?}",
        *published.lock().unwrap()
    );
}

#[test]
fn handles_process_outcomes_filtered_vrchat_off_not_delivered_failed_and_err() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "line".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = start_session(&asr, &capture, None);

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let errors = Arc::new(Mutex::new(Vec::<Code>::new()));
    let step = Arc::new(AtomicUsize::new(0));

    let pub_log = Arc::clone(&published);
    let step_fn = Arc::clone(&step);
    let err_log = Arc::clone(&errors);

    let delivery = Delivery::new(
        session,
        display(&published),
        Arc::new(move |_| {
            let log = Arc::clone(&pub_log);
            let publish: Publish = Arc::new(move |value| {
                log.lock().unwrap().push(value);
                true
            });
            let s = Arc::clone(&step_fn);
            let process: Process = Arc::new(move |update, _, _| match s.fetch_add(1, Ordering::SeqCst) {
                0 => Ok(None),
                1 => Ok(Some(json!({
                    "delivery_outcome": "delivered",
                    "delivery_reason": "vrchat_off",
                    "original": update.text(),
                    "translations": ["t1"],
                }))),
                2 => Ok(Some(json!({
                    "delivery_outcome": "not_delivered",
                    "delivery_reason": "blocked",
                    "original": update.text(),
                    "translations": ["t2"],
                }))),
                3 => Ok(Some(json!({
                    "delivery_outcome": "failed",
                    "delivery_reason": "send_failed",
                    "original": update.text(),
                    "translations": ["t3"],
                }))),
                4 => Err(()),
                _ => Ok(Some(json!({
                    "original": update.text(),
                    "translations": ["t5"],
                }))),
            });
            Admission {
                publish,
                process,
                admitted: Arc::new(|| true),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(move |code| err_log.lock().unwrap().push(code)),
        Box::new(|| {}),
    );
    delivery.start().unwrap();

    for expected_count in 1..=6 {
        asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
        eventually_or(
            &format!("outcome #{expected_count}"),
            || published.lock().unwrap().iter().filter(|p| p["state"] == "outcome").count() >= expected_count,
            || format!("published={:?}", *published.lock().unwrap()),
        );
    }

    let items = published.lock().unwrap().clone();
    let outcomes: Vec<(&str, Option<&str>)> = items
        .iter()
        .filter(|p| p["state"] == "outcome")
        .map(|p| (p["outcome"].as_str().unwrap(), p["reason"].as_str()))
        .collect();
    assert_eq!(
        outcomes,
        vec![
            ("not_delivered", Some("filtered")),
            ("delivered", Some("vrchat_off")),
            ("not_delivered", Some("blocked")),
            ("failed", Some("send_failed")),
            ("failed", Some("processing_failed")),
            ("delivered", None),
        ]
    );
    // `failed` outcome (case 3) must NOT publish a `translated` payload.
    let translated_texts: Vec<&str> = items
        .iter()
        .filter(|p| p["state"] == "translated")
        .filter_map(|p| p["translations"][0].as_str())
        .collect();
    assert_eq!(translated_texts, vec!["t1", "t2", "t5"]);
    // `Err(())` reported one non-terminal `RealtimeFinalFailed`, and item #6 still delivered.
    assert_eq!(*errors.lock().unwrap(), vec![Code::RealtimeFinalFailed]);
    assert!(delivery.close(Duration::from_secs(2)));
}

#[test]
fn output_commit_survives_revocation_and_blocks_premature_settle() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "commit me".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = start_session(&asr, &capture, None);

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let errors = Arc::new(Mutex::new(Vec::<Code>::new()));
    let admitted_flag = Arc::new(AtomicBool::new(true));
    let revoked_checks = Arc::new(AtomicUsize::new(0));
    let (in_output_tx, in_output_rx) = channel();
    let (release_tx, release_rx) = channel();
    let release_rx = Arc::new(Mutex::new(release_rx));
    let mode = Arc::new(AtomicUsize::new(0));
    let skipped_action_ran = Arc::new(AtomicBool::new(false));

    let pub_log = Arc::clone(&published);
    let err_log = Arc::clone(&errors);
    let adm = Arc::clone(&admitted_flag);
    let rev_checks = Arc::clone(&revoked_checks);
    let mode_fn = Arc::clone(&mode);
    let skipped_fn = Arc::clone(&skipped_action_ran);

    let delivery = Delivery::new(
        session,
        display(&published),
        Arc::new(move |_| {
            let log = Arc::clone(&pub_log);
            let publish: Publish = Arc::new(move |value| {
                log.lock().unwrap().push(value);
                true
            });
            let adm_check = Arc::clone(&adm);
            let adm_in_proc = Arc::clone(&adm);
            let rev_count = Arc::clone(&rev_checks);
            let tx = in_output_tx.clone();
            let rx = Arc::clone(&release_rx);
            let m = Arc::clone(&mode_fn);
            let skipped = Arc::clone(&skipped_fn);
            let process: Process = Arc::new(move |update, current: Current, output: Output| {
                match m.fetch_add(1, Ordering::SeqCst) {
                    0 => {
                        // Enter `output`, wait for revocation while `output_pending == true`,
                        // then commit (`true`) and return `vrchat_off`.
                        let committed = output(&mut || {
                            let _ = tx.send(());
                            let _ = rx.lock().unwrap().recv();
                            true
                        });
                        assert!(committed);
                        assert!(!current(), "revoked while output ran");
                        Ok(Some(json!({
                            "delivery_outcome": "delivered",
                            "delivery_reason": "vrchat_off",
                            "original": update.text(),
                            "translations": ["x"],
                        })))
                    }
                    _ => {
                        // Output returns `false`, then revocation happens before `Err(())`:
                        // subsequent `output` call must not run action, and `Err(())` must not
                        // invoke `on_error`.
                        let sent = output(&mut || false);
                        assert!(!sent);
                        adm_in_proc.store(false, Ordering::SeqCst);
                        let after_revoke = output(&mut || {
                            skipped.store(true, Ordering::SeqCst);
                            true
                        });
                        assert!(!after_revoke);
                        Err(())
                    }
                }
            });
            Admission {
                publish,
                process,
                admitted: Arc::new(move || {
                    let ok = adm_check.load(Ordering::SeqCst);
                    if !ok {
                        rev_count.fetch_add(1, Ordering::SeqCst);
                    }
                    ok
                }),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(move |code| err_log.lock().unwrap().push(code)),
        Box::new(|| {}),
    );
    delivery.start().unwrap();

    // Case 0: revoke admission while `output` is running and wait for `settle_invalid` on the
    // read thread to actually observe the revocation (`revoked_checks >= 2`). It must NOT settle
    // while `output_pending == true`.
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    in_output_rx.recv_timeout(Duration::from_secs(5)).expect("entered output");
    revoked_checks.store(0, Ordering::SeqCst);
    admitted_flag.store(false, Ordering::SeqCst);
    eventually_or(
        "read thread ran settle_invalid while output is pending",
        || revoked_checks.load(Ordering::SeqCst) >= 2,
        || format!("revoked_checks={}", revoked_checks.load(Ordering::SeqCst)),
    );
    assert!(
        !published.lock().unwrap().iter().any(|p| p["state"] == "outcome"),
        "output_pending must prevent premature settle_invalid"
    );
    release_tx.send(()).unwrap();
    eventually_or(
        "committed outcome delivered",
        || published.lock().unwrap().iter().any(|p| p["state"] == "outcome"),
        || format!("published={:?}", *published.lock().unwrap()),
    );
    let first_outcome = published.lock().unwrap().iter().find(|p| p["state"] == "outcome").unwrap().clone();
    assert_eq!(first_outcome["outcome"], "delivered");
    assert_eq!(first_outcome["reason"], "vrchat_off");

    // Case 1: re-admit, run uncommitted output + revoke + Err(()).
    admitted_flag.store(true, Ordering::SeqCst);
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    eventually_or(
        "second outcome settled as revoked",
        || published.lock().unwrap().iter().filter(|p| p["state"] == "outcome").count() >= 2,
        || format!("published={:?}", *published.lock().unwrap()),
    );
    let second_outcome = published
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p["state"] == "outcome")
        .nth(1)
        .unwrap()
        .clone();
    assert_eq!(second_outcome["outcome"], "not_delivered");
    assert_eq!(second_outcome["reason"], "revoked");
    assert!(!skipped_action_ran.load(Ordering::SeqCst));
    assert!(errors.lock().unwrap().is_empty(), "revoked Err(()) must not call on_error");
    assert!(delivery.close(Duration::from_secs(2)));
}

#[test]
fn shown_flag_and_revocation_during_translated_publish_control_outcome() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "show test".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = start_session(&asr, &capture, None);

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let final_seq = Arc::new(AtomicUsize::new(0));
    let done_count = Arc::new(AtomicUsize::new(0));

    let pub_log = Arc::clone(&published);
    let seq = Arc::clone(&final_seq);
    let done = Arc::clone(&done_count);

    let delivery = Delivery::new(
        session,
        display(&published),
        Arc::new(move |_| {
            let case = seq.fetch_add(1, Ordering::SeqCst);
            let still_admitted = Arc::new(AtomicBool::new(true));
            let adm_for_pub = Arc::clone(&still_admitted);
            let adm_for_check = Arc::clone(&still_admitted);
            let log = Arc::clone(&pub_log);
            let publish: Publish = Arc::new(move |value| {
                let state = value["state"].as_str().unwrap_or("").to_string();
                log.lock().unwrap().push(value);
                match (case, state.as_str()) {
                    // Case 0: initial final not shown, filtered -> no outcome emitted.
                    (0, "final") => false,
                    // Case 1: initial final not shown, translated IS shown -> outcome emitted.
                    (1, "final") => false,
                    (1, "translated") => true,
                    // Case 2: publishing translated revokes admission -> outcome becomes revoked.
                    (2, "translated") => {
                        adm_for_pub.store(false, Ordering::SeqCst);
                        true
                    }
                    _ => true,
                }
            });
            let done_proc = Arc::clone(&done);
            let process: Process = Arc::new(move |u, _, _| {
                let res = match case {
                    0 => Ok(None),
                    2 => Ok(Some(json!({
                        "delivery_outcome": "delivered",
                        "delivery_reason": "vrchat_off",
                        "original": u.text(),
                        "translations": ["ok"],
                    }))),
                    _ => Ok(Some(json!({ "original": u.text(), "translations": ["ok"] }))),
                };
                done_proc.fetch_add(1, Ordering::SeqCst);
                res
            });
            Admission {
                publish,
                process,
                admitted: Arc::new(move || adm_for_check.load(Ordering::SeqCst)),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(|_| {}),
        Box::new(|| {}),
    );
    delivery.start().unwrap();

    for expected in 1..=3 {
        asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
        eventually_or(
            &format!("case {expected} processed"),
            || done_count.load(Ordering::SeqCst) >= expected,
            || format!("done={} published={:?}", done_count.load(Ordering::SeqCst), *published.lock().unwrap()),
        );
    }
    // Wait for case 2's outcome to be published.
    eventually_or(
        "two outcomes published (case 0 skipped, case 1 & 2 emitted)",
        || published.lock().unwrap().iter().filter(|p| p["state"] == "outcome").count() == 2,
        || format!("published={:?}", *published.lock().unwrap()),
    );

    let items = published.lock().unwrap().clone();
    let outcomes: Vec<&Value> = items.iter().filter(|p| p["state"] == "outcome").collect();
    assert_eq!(outcomes.len(), 2);
    assert_eq!(outcomes[0]["item_id"], "item_2");
    assert_eq!(outcomes[0]["outcome"], "delivered");
    assert_eq!(outcomes[1]["item_id"], "item_3");
    assert_eq!(outcomes[1]["outcome"], "not_delivered");
    assert_eq!(outcomes[1]["reason"], "revoked");
    assert!(delivery.close(Duration::from_secs(2)));
}

#[test]
fn final_queue_full_fails_stops_delivery_and_close_times_out_while_blocked() {
    // Part A: queue full (FINALS = 4).
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "burst".into();
    asr.behaviour.realtime_after.store(1, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = start_session(&asr, &capture, None);

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let errors = Arc::new(Mutex::new(Vec::<Code>::new()));
    let stopped = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let release_rx = Arc::new(Mutex::new(release_rx));

    let pub_log = Arc::clone(&published);
    let err_log = Arc::clone(&errors);
    let stopped_flag = Arc::clone(&stopped);

    let delivery = Delivery::new(
        session,
        display(&published),
        Arc::new(move |_| {
            let log = Arc::clone(&pub_log);
            let tx = entered_tx.clone();
            let rx = Arc::clone(&release_rx);
            Admission {
                publish: Arc::new(move |value| {
                    log.lock().unwrap().push(value);
                    true
                }),
                process: Arc::new(move |_, _, _| {
                    let _ = tx.send(());
                    let _ = rx.lock().unwrap().recv();
                    Ok(None)
                }),
                admitted: Arc::new(|| true),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(move |code| err_log.lock().unwrap().push(code)),
        Box::new(move || stopped_flag.store(true, Ordering::SeqCst)),
    );
    delivery.start().unwrap();

    entered_rx.recv_timeout(Duration::from_secs(5)).expect("first final entered process");
    eventually_or(
        "queue_full error reported",
        || errors.lock().unwrap().contains(&Code::RealtimeFinalQueueFull),
        || format!("errors={:?} published={:?}", *errors.lock().unwrap(), *published.lock().unwrap()),
    );
    assert!(
        published
            .lock()
            .unwrap()
            .iter()
            .any(|p| p["state"] == "outcome" && p["outcome"] == "failed" && p["reason"] == "queue_full")
    );
    // Verify queue-full itself stopped the read thread (before `close` requests stop).
    eventually_or(
        "on_stopped invoked by queue_full before close",
        || stopped.load(Ordering::SeqCst),
        || "on_stopped was not triggered by queue_full".into(),
    );
    // While `process` is still blocked, `close` with a short timeout must return false.
    assert!(!delivery.close(Duration::from_millis(30)));
    release_tx.send(()).unwrap();
    assert!(delivery.close(Duration::from_secs(2)));
}

#[test]
fn expiry_discards_late_updates_at_read_and_settles_expired_finals() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "late".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = start_session(&asr, &capture, None);

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let hold_first_display = Arc::new(AtomicBool::new(true));
    let (proc_entered_tx, proc_entered_rx) = channel();
    let (proc_release_tx, proc_release_rx) = channel();
    let proc_release_rx = Arc::new(Mutex::new(proc_release_rx));
    let (proc_cur_tx, proc_cur_rx) = channel();

    let pub_log = Arc::clone(&published);
    let hold_flag = Arc::clone(&hold_first_display);
    let admissions = Arc::new(AtomicUsize::new(0));
    let calls = admissions.clone();

    let delivery = Delivery::new(
        session,
        {
            let show = display(&published);
            Arc::new(move |row| {
                // Delay the very first partial's display by 2.15s so the immediately following final
                // sits in the session mailbox past FINAL_WINDOW (2s) and is discarded at `read`.
                if matches!(row, Display::Preview(_)) && hold_flag.swap(false, Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(2150));
                }
                show(row);
            })
        },
        Arc::new(move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            let log = Arc::clone(&pub_log);
            let tx = proc_entered_tx.clone();
            let rx = Arc::clone(&proc_release_rx);
            let cur_tx = proc_cur_tx.clone();
            Admission {
                publish: Arc::new(move |value| {
                    log.lock().unwrap().push(value);
                    true
                }),
                process: Arc::new(move |_, current, _| {
                    let _ = tx.send(());
                    let _ = rx.lock().unwrap().recv();
                    let _ = cur_tx.send(current());
                    Ok(None)
                }),
                admitted: Arc::new(|| true),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(|_| {}),
        Box::new(|| {}),
    );
    delivery.start().unwrap();

    // Utterance 1: partial holds display for 2.15s -> final is already expired when `read` pops it.
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    eventually_within(
        "expired final discarded at read",
        Duration::from_secs(6),
        || published.lock().unwrap().iter().any(|p| p["item_id"] == "item_1" && p["state"] == "discarded"),
        || format!("published={:?}", *published.lock().unwrap()),
    );

    assert_eq!(admissions.load(Ordering::SeqCst), 0, "an expired final reached admission");
    assert!(!published.lock().unwrap().iter().any(|p| p["item_id"] == "item_1" && p["state"] == "outcome"));

    // Utterance 2: enters `process`, waits past 2s deadline -> `settle_invalid` settles as expired.
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    proc_entered_rx.recv_timeout(Duration::from_secs(5)).expect("second final entered process");
    eventually_within(
        "in-flight final settles as expired",
        Duration::from_secs(6),
        || {
            published
                .lock()
                .unwrap()
                .iter()
                .any(|p| p["item_id"] == "item_2" && p["state"] == "outcome" && p["outcome"] == "not_delivered" && p["reason"] == "expired")
        },
        || format!("published={:?}", *published.lock().unwrap()),
    );
    // Confirm `current()` reports false due to expiry BEFORE calling `delivery.close()`.
    proc_release_tx.send(()).unwrap();
    let still_current = proc_cur_rx.recv_timeout(Duration::from_secs(5)).expect("process should report current()");
    assert!(!still_current, "expired final must report current() == false before delivery stops");
    assert!(delivery.close(Duration::from_secs(2)));
}

#[test]
fn session_failure_stops_delivery_and_calls_on_stopped() {
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = start_session(&asr, &capture, None);

    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_flag = Arc::clone(&stopped);
    let delivery = Delivery::new(
        session.clone(),
        Arc::new(|_| {}),
        Arc::new(|_| Admission {
            publish: Arc::new(|_| true),
            process: Arc::new(|_, _, _| Ok(None)),
            admitted: Arc::new(|| true),
            quiet: false,
            held: false,
        }),
        Arc::new(|_| {}),
        Box::new(move || stopped_flag.store(true, Ordering::SeqCst)),
    );
    delivery.start().unwrap();

    // Break the session via capture error; delivery's read loop must stop and invoke on_stopped.
    capture.break_device(Source::Mic);
    eventually_or(
        "delivery stopped after session failed",
        || stopped.load(Ordering::SeqCst),
        || format!("session_state={}", session.state()),
    );
    assert!(delivery.close(Duration::from_secs(2)));

    // Also verify session drop fault cleans up cleanly.
    let asr2 = FakeAsr::start();
    *asr2.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::Drop;
    let capture2 = FakeCapture::new();
    let session2 = Session::new(
        Source::Mic,
        session_options(&asr2.base()),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(capture2),
    );
    session2.start().unwrap();
    let stopped2 = Arc::new(AtomicBool::new(false));
    let stopped2_flag = Arc::clone(&stopped2);
    let delivery2 = Delivery::new(
        session2,
        Arc::new(|_| {}),
        Arc::new(|_| Admission {
            publish: Arc::new(|_| true),
            process: Arc::new(|_, _, _| Ok(None)),
            admitted: Arc::new(|| true),
            quiet: false,
            held: false,
        }),
        Arc::new(|_| {}),
        Box::new(move || stopped2_flag.store(true, Ordering::SeqCst)),
    );
    delivery2.start().unwrap();
    eventually_or(
        "delivery2 stopped on server drop",
        || stopped2.load(Ordering::SeqCst),
        || "delivery2 still running".into(),
    );
    assert!(delivery2.close(Duration::from_secs(2)));
}

#[test]
fn queued_revoked_final_skips_process() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "queued".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let session = start_session(&asr, &capture, None);

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let processed_items = Arc::new(Mutex::new(Vec::<String>::new()));
    let (first_entered_tx, first_entered_rx) = channel();
    let (release_first_tx, release_first_rx) = channel();
    let release_first_rx = Arc::new(Mutex::new(release_first_rx));
    let (read_blocked_tx, read_blocked_rx) = channel();
    let (release_read_tx, release_read_rx) = channel();
    let release_read_rx = Arc::new(Mutex::new(release_read_rx));
    let second_admitted = Arc::new(AtomicBool::new(true));

    let pub_log = Arc::clone(&published);
    let proc_log = Arc::clone(&processed_items);
    let second_adm = Arc::clone(&second_admitted);

    let delivery = Delivery::new(
        session,
        display(&published),
        Arc::new(move |update: &FinalTranscript| {
            let log = Arc::clone(&pub_log);
            let proc_items = Arc::clone(&proc_log);
            let tx = first_entered_tx.clone();
            let rx = Arc::clone(&release_first_rx);
            let read_tx = read_blocked_tx.clone();
            let read_rx = Arc::clone(&release_read_rx);
            let is_second = update.item_id() == "item_2";
            let adm_flag = Arc::clone(&second_adm);
            Admission {
                publish: Arc::new(move |value| {
                    let block_read = value["item_id"] == "item_3" && value["state"] == "final";
                    log.lock().unwrap().push(value);
                    if block_read {
                        // Hold `Delivery::read` here so `settle_invalid` cannot remove `item_2`
                        // before `Delivery::translate` pops `item_2` and hits its `!current()` guard.
                        let _ = read_tx.send(());
                        let _ = read_rx.lock().unwrap().recv();
                    }
                    true
                }),
                process: Arc::new(move |u, _, _| {
                    proc_items.lock().unwrap().push(u.item_id().to_owned());
                    if u.item_id() == "item_1" {
                        let _ = tx.send(());
                        let _ = rx.lock().unwrap().recv();
                    }
                    Ok(Some(json!({ "original": u.text(), "translations": ["ok"] })))
                }),
                admitted: Arc::new(move || !is_second || adm_flag.load(Ordering::SeqCst)),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(|_| {}),
        Box::new(|| {}),
    );
    delivery.start().unwrap();

    // Announce item_1 (blocks in process), then item_2 and item_3. Blocking `read` while it
    // publishes item_3's final guarantees item_2 is already in the `finals` queue and prevents
    // `read`'s `settle_invalid` from settling item_2 before `translate` pops it.
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    first_entered_rx.recv_timeout(Duration::from_secs(5)).expect("item_1 entered process");
    asr.behaviour.realtime_announce.fetch_add(2, Ordering::SeqCst);
    read_blocked_rx.recv_timeout(Duration::from_secs(5)).expect("read blocked on item_3 final publish");

    // Revoke item_2 while `read` is blocked, then release item_1 so `translate` settles item_2
    // via its own `!current()` check before `read` can resume.
    second_admitted.store(false, Ordering::SeqCst);
    release_first_tx.send(()).unwrap();

    eventually_or(
        "item_2 settled as revoked by translate while read is blocked",
        || {
            published.lock().unwrap().iter().any(|p| {
                p["item_id"] == "item_2"
                    && p["state"] == "outcome"
                    && p["outcome"] == "not_delivered"
                    && p["reason"] == "revoked"
            })
        },
        || format!("published={:?}", *published.lock().unwrap()),
    );

    release_read_tx.send(()).unwrap();
    eventually_or(
        "item_3 delivered after read resumes",
        || {
            published.lock().unwrap().iter().any(|p| {
                p["item_id"] == "item_3" && p["state"] == "outcome" && p["outcome"] == "delivered"
            })
        },
        || format!("published={:?}", *published.lock().unwrap()),
    );
    assert_eq!(
        *processed_items.lock().unwrap(),
        vec!["item_1".to_string(), "item_3".to_string()],
        "item_2 must not enter process after being revoked in the queue"
    );
    assert!(delivery.close(Duration::from_secs(2)));
}

#[test]
fn delivery_stop_invalidates_current_and_server_failed_event_is_discarded() {
    // Part A: stopping Delivery (with `admitted` still true) must make `current()` false, skip
    // running any `Output` action, and settle an in-flight final as `revoked`.
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "stop-check".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    let (diag, log) = diagnostics();
    let session = start_session(&asr, &capture, Some(diag));

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let release_rx = Arc::new(Mutex::new(release_rx));
    let current_after_stop = Arc::new(AtomicBool::new(true));
    let output_action_ran = Arc::new(AtomicBool::new(false));

    let pub_log = Arc::clone(&published);
    let cur_after = Arc::clone(&current_after_stop);
    let action_ran = Arc::clone(&output_action_ran);

    let delivery = Delivery::new(
        session,
        display(&published),
        Arc::new(move |_| {
            let log = Arc::clone(&pub_log);
            let tx = entered_tx.clone();
            let rx = Arc::clone(&release_rx);
            let cur = Arc::clone(&cur_after);
            let ran = Arc::clone(&action_ran);
            Admission {
                publish: Arc::new(move |v| {
                    log.lock().unwrap().push(v);
                    true
                }),
                process: Arc::new(move |u, current, output| {
                    let _ = tx.send(());
                    let _ = rx.lock().unwrap().recv();
                    cur.store(current(), Ordering::SeqCst);
                    let went_out = output(&mut || {
                        ran.store(true, Ordering::SeqCst);
                        true
                    });
                    assert!(!went_out, "output must return false after delivery stop");
                    Ok(Some(json!({ "original": u.text(), "translations": ["t"] })))
                }),
                admitted: Arc::new(|| true),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(|_| {}),
        Box::new(|| {}),
    );
    delivery.start().unwrap();

    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    entered_rx.recv_timeout(Duration::from_secs(5)).expect("entered process");
    delivery.request_stop();
    release_tx.send(()).unwrap();
    assert!(delivery.close(Duration::from_secs(2)));
    assert!(!current_after_stop.load(Ordering::SeqCst), "request_stop must invalidate current()");
    assert!(!output_action_ran.load(Ordering::SeqCst), "output action must not execute after delivery stop");
    assert!(
        published
            .lock()
            .unwrap()
            .iter()
            .any(|p| p["item_id"] == "item_1" && p["state"] == "outcome" && p["outcome"] == "not_delivered" && p["reason"] == "revoked"),
        "stopped delivery must settle uncommitted final as revoked: {:?}",
        *published.lock().unwrap()
    );
    let lines = log.lock().unwrap().clone();
    assert!(lines.iter().any(|l| l.contains("realtime_queue_ms(")), "lines={lines:?}");

    // Part B: a server-side `transcription.failed` event produces a `discarded` caption update
    // without invoking `process`, while subsequent finals continue delivering normally.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else { return };
        let Ok(mut ws) = tungstenite::accept(stream) else { return };
        let mut ev = 0u32;
        let mut send = |ws: &mut tungstenite::WebSocket<std::net::TcpStream>, kind: &str, mut body: Value| {
            ev += 1;
            body["event_id"] = json!(format!("e_{ev}"));
            body["type"] = json!(kind);
            let _ = ws.send(tungstenite::Message::text(body.to_string()));
        };
        send(&mut ws, "session.created", json!({}));
        let mut sent = false;
        while let Ok(tungstenite::Message::Text(text)) = ws.read() {
            let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
            match v["type"].as_str() {
                Some("session.update") => {
                    let mut sess = v["session"].clone();
                    sess["audio"]["input"]["diarization"] = Value::Null;
                    send(&mut ws, "session.updated", json!({ "session": sess }));
                }
                Some("input_audio_buffer.append") if !sent => {
                    sent = true;
                    send(&mut ws, "input_audio_buffer.speech_started", json!({ "item_id": "failed_1" }));
                    send(&mut ws, "conversation.item.input_audio_transcription.failed", json!({ "item_id": "failed_1", "error": { "message": "x" } }));
                    send(&mut ws, "input_audio_buffer.speech_started", json!({ "item_id": "done_2" }));
                    send(&mut ws, "conversation.item.input_audio_transcription.completed", json!({ "item_id": "done_2", "transcript": "done", "stop": "complete", "languages": [{ "code": "ja" }] }));
                }
                _ => {}
            }
        }
    });

    let session2 = Session::new(
        Source::Mic,
        session_options(&base),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(FakeCapture::new()),
    );
    session2.start().unwrap();
    eventually_or(
        "session2 ready",
        || session2.state() == "ready",
        || format!("state={} error={:?}", session2.state(), session2.error()),
    );

    let published2 = Arc::new(Mutex::new(Vec::<Value>::new()));
    let processed2 = Arc::new(Mutex::new(Vec::<String>::new()));
    let pub2 = Arc::clone(&published2);
    let proc2 = Arc::clone(&processed2);
    let delivery2 = Delivery::new(
        session2,
        display(&published2),
        Arc::new(move |_| {
            let log = Arc::clone(&pub2);
            let procs = Arc::clone(&proc2);
            Admission {
                publish: Arc::new(move |v| {
                    log.lock().unwrap().push(v);
                    true
                }),
                process: Arc::new(move |u, _, _| {
                    procs.lock().unwrap().push(u.item_id().to_owned());
                    Ok(Some(json!({ "original": u.text(), "translations": [] })))
                }),
                admitted: Arc::new(|| true),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(|_| {}),
        Box::new(|| {}),
    );
    delivery2.start().unwrap();
    eventually_or(
        "done_2 delivered",
        || published2.lock().unwrap().iter().any(|p| p["item_id"] == "done_2" && p["state"] == "outcome"),
        || format!("published2={:?}", *published2.lock().unwrap()),
    );
    assert!(delivery2.close(Duration::from_secs(2)));
    let items2 = published2.lock().unwrap().clone();
    assert!(items2.iter().any(|p| p["item_id"] == "failed_1" && p["state"] == "discarded"), "items2={items2:?}");
    assert!(!items2.iter().any(|p| p["item_id"] == "failed_1" && p["state"] == "outcome"), "items2={items2:?}");
    assert_eq!(*processed2.lock().unwrap(), vec!["done_2".to_string()]);
}

#[test]
fn expired_partial_marks_item_terminal_and_drops_following_final() {
    // When a partial update expires at `Delivery::read`, `Delivery` records its `item_id` as
    // terminal even though the server-side `Events` state machine has not retired it yet. A fresh
    // `completed` (final) event arriving afterwards for that same `item_id` passes through
    // `Events::accept` and `Session::pop_update` and must be dropped by `Delivery::read`'s
    // terminal guard rather than being published or processed.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (send_late_final_tx, send_late_final_rx) = channel::<()>();
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else { return };
        let Ok(mut ws) = tungstenite::accept(stream) else { return };
        let mut ev = 0u32;
        let mut send = |ws: &mut tungstenite::WebSocket<std::net::TcpStream>, kind: &str, mut body: Value| {
            ev += 1;
            body["event_id"] = json!(format!("e_{ev}"));
            body["type"] = json!(kind);
            let _ = ws.send(tungstenite::Message::text(body.to_string()));
        };
        send(&mut ws, "session.created", json!({}));
        let mut stage = 0u8;
        while let Ok(tungstenite::Message::Text(text)) = ws.read() {
            let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
            match v["type"].as_str() {
                Some("session.update") => {
                    let mut sess = v["session"].clone();
                    sess["audio"]["input"]["diarization"] = Value::Null;
                    send(&mut ws, "session.updated", json!({ "session": sess }));
                }
                Some("input_audio_buffer.append") if stage == 0 => {
                    stage = 1;
                    send(&mut ws, "input_audio_buffer.speech_started", json!({ "item_id": "blocker_1" }));
                    send(&mut ws, "conversation.item.input_audio_transcription.delta", json!({ "item_id": "blocker_1", "delta": "hold" }));
                    send(&mut ws, "input_audio_buffer.speech_started", json!({ "item_id": "exp_1" }));
                    send(&mut ws, "conversation.item.input_audio_transcription.delta", json!({ "item_id": "exp_1", "delta": "par" }));
                    // Empty final queued right after `exp_1`'s delta: `Session::stream` runs
                    // `final_waited` (invoking the diagnostics clock) only after `exp_1` has
                    // already been stamped with `received` and pushed into the mailbox.
                    send(&mut ws, "input_audio_buffer.speech_started", json!({ "item_id": "probe_1" }));
                    send(
                        &mut ws,
                        "conversation.item.input_audio_transcription.completed",
                        json!({ "item_id": "probe_1", "transcript": "", "stop": "complete", "languages": [{ "code": "ja" }] }),
                    );
                }
                Some("input_audio_buffer.append") if stage == 1 && send_late_final_rx.try_recv().is_ok() => {
                    stage = 2;
                    send(
                        &mut ws,
                        "conversation.item.input_audio_transcription.completed",
                        json!({ "item_id": "exp_1", "transcript": "should be dropped", "stop": "complete", "languages": [{ "code": "ja" }] }),
                    );
                    send(&mut ws, "input_audio_buffer.speech_started", json!({ "item_id": "after_1" }));
                    send(
                        &mut ws,
                        "conversation.item.input_audio_transcription.completed",
                        json!({ "item_id": "after_1", "transcript": "after", "stop": "complete", "languages": [{ "code": "ja" }] }),
                    );
                }
                _ => {}
            }
        }
    });

    let (probe_seen_tx, probe_seen_rx) = channel::<()>();
    let mut options = session_options(&base);
    options.diagnostics = Some(astarot_transcription::diagnostics::Diagnostics::with_clock(
        Arc::new(move || {
            let _ = probe_seen_tx.send(());
            0.0
        }),
        Arc::new(|_| {}),
    ));
    let session = Session::new(
        Source::Mic,
        options,
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(FakeCapture::new()),
    );
    session.start().unwrap();
    eventually_or(
        "session ready",
        || session.state() == "ready",
        || format!("state={} error={:?}", session.state(), session.error()),
    );

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let processed = Arc::new(Mutex::new(Vec::<String>::new()));
    let hold_blocker = Arc::new(AtomicBool::new(true));
    let (read_blocked_tx, read_blocked_rx) = channel::<()>();
    let (release_read_tx, release_read_rx) = channel::<()>();
    let release_read_rx = Arc::new(Mutex::new(release_read_rx));
    let pub_log = Arc::clone(&published);
    let proc_log = Arc::clone(&processed);
    let hold_flag = Arc::clone(&hold_blocker);

    let delivery = Delivery::new(
        session,
        {
            let show = display(&published);
            Arc::new(move |row| {
                // Pause `Delivery::read` on `blocker_1` until the test confirms `exp_1` is in
                // `Session`'s mailbox and has aged past FINAL_WINDOW (2s).
                if row.payload()["item_id"] == "blocker_1" && hold_flag.swap(false, Ordering::SeqCst) {
                    let _ = read_blocked_tx.send(());
                    let _ = release_read_rx.lock().unwrap().recv();
                }
                show(row);
            })
        },
        Arc::new(move |_| {
            let log = Arc::clone(&pub_log);
            let procs = Arc::clone(&proc_log);
            Admission {
                publish: Arc::new(move |value| {
                    log.lock().unwrap().push(value);
                    true
                }),
                process: Arc::new(move |u, _, _| {
                    procs.lock().unwrap().push(u.item_id().to_owned());
                    Ok(Some(json!({ "original": u.text(), "translations": ["ok"] })))
                }),
                admitted: Arc::new(|| true),
                quiet: false,
                held: false,
            }
        }),
        Arc::new(|_| {}),
        Box::new(|| {}),
    );
    delivery.start().unwrap();

    read_blocked_rx.recv_timeout(Duration::from_secs(5)).expect("Delivery::read paused on blocker_1");
    probe_seen_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("Session queued exp_1 and moved on to probe_1");
    // `exp_1.received` was already stamped before `probe_1` ran, so sleeping 2.05s from here
    // guarantees `exp_1` has exceeded FINAL_WINDOW (2s) before `Delivery::read` pops it.
    std::thread::sleep(Duration::from_millis(2050));
    release_read_tx.send(()).unwrap();

    eventually_within(
        "expired partial for exp_1 discarded at read",
        Duration::from_secs(6),
        || published.lock().unwrap().iter().any(|p| p["item_id"] == "exp_1" && p["state"] == "discarded"),
        || format!("published={:?}", *published.lock().unwrap()),
    );

    // Now emit a fresh `completed` for `exp_1` followed by sentinel `after_1`.
    send_late_final_tx.send(()).unwrap();
    eventually_within(
        "sentinel after_1 delivered after exp_1 final",
        Duration::from_secs(6),
        || published.lock().unwrap().iter().any(|p| p["item_id"] == "after_1" && p["state"] == "outcome" && p["outcome"] == "delivered"),
        || format!("published={:?}", *published.lock().unwrap()),
    );
    assert!(delivery.close(Duration::from_secs(2)));

    let items = published.lock().unwrap().clone();
    let exp_events: Vec<&Value> = items.iter().filter(|p| p["item_id"] == "exp_1").collect();
    assert_eq!(exp_events.len(), 1, "exp_1 must only publish its expired discard: {exp_events:?}");
    assert_eq!(exp_events[0]["state"], "discarded");
    assert_eq!(*processed.lock().unwrap(), vec!["after_1".to_string()]);
}

/// A session that is never started and a delivery over it that admits nothing: what a realtime
/// start places as a source's owner before it starts them. `stopped` is set when the delivery
/// tells that it stopped.
fn placed_delivery(stopped: &Arc<AtomicBool>) -> (Session, Delivery) {
    let session = Session::new(
        Source::Mic,
        session_options("http://127.0.0.1:9"),
        endpoint("alsa.mic", "Audio/Source"),
        Arc::new(FakeCapture::new()),
    );
    let flag = Arc::clone(stopped);
    let delivery = Delivery::new(
        session.clone(),
        Arc::new(|_| {}),
        Arc::new(|_| Admission {
            publish: Arc::new(|_| true),
            process: Arc::new(|_, _, _| Ok(None)),
            admitted: Arc::new(|| true),
            quiet: false,
            held: false,
        }),
        Arc::new(|_| {}),
        Box::new(move || flag.store(true, Ordering::SeqCst)),
    );
    (session, delivery)
}

// RR-05 (#1999): the core places a session and its delivery as the source's owner, lets go of
// its lock, then starts them. A stop that lands in between stops both first; the session then
// refuses to start, and the delivery is never started. The next start of the source waits for
// that owner to end. Its close waited for two threads that never ran, so every later start gave
// up after the wait, until the app restarted.
#[test]
fn a_delivery_stopped_before_it_started_has_nothing_to_wait_for_and_starts_nothing() {
    let stopped = Arc::new(AtomicBool::new(false));
    let (session, delivery) = placed_delivery(&stopped);
    // The stop: what invalidating the source does to its owner.
    delivery.request_stop();
    assert_eq!(session.start(), Err(Code::RealtimeSessionSingleUse));
    // Nothing started, so no time at all is enough for both to end.
    assert!(delivery.close(Duration::ZERO), "the delivery waits for threads it never started");
    assert!(session.close(Duration::ZERO));
    // A start that comes after the stop starts nothing that a close would have to wait for.
    assert_eq!(delivery.start(), Err(Code::RealtimeSessionSingleUse));
    assert!(delivery.close(Duration::ZERO), "a start after the stop left threads running");
    assert!(!stopped.load(Ordering::SeqCst), "a delivery that never ran told that it stopped");
}

// A delivery is used once, as its session is: a second start would read the session's updates on
// two threads, and its close would not know how many to wait for.
#[test]
fn a_delivery_starts_its_threads_once() {
    let stopped = Arc::new(AtomicBool::new(false));
    let (_session, delivery) = placed_delivery(&stopped);
    delivery.start().unwrap();
    assert_eq!(delivery.start(), Err(Code::RealtimeSessionSingleUse));
    assert!(delivery.close(Duration::from_secs(2)));
    assert!(stopped.load(Ordering::SeqCst), "the delivery's end was not told");
}

#[test]
fn deferred_final_publish_waits_for_settle_and_forwards_caption_fields() {
    let asr = FakeAsr::start();
    *asr.behaviour.text.lock().unwrap() = "raw final".into();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.hear(Source::Mic, &[speech(300)]);
    let session = start_session(&asr, &capture, None);

    let published = Arc::new(Mutex::new(Vec::<Value>::new()));
    let pub_log = Arc::clone(&published);
    let publish: Publish = Arc::new(move |value| {
        pub_log.lock().unwrap().push(value);
        true
    });
    let process: Process = Arc::new(move |update, _current, output| {
        assert!(output(&mut || true));
        Ok(Some(json!({
            "original": { "message": update.text(), "transliteration": [] },
            "translations": [],
            "caption_text": "[CAP] raw final",
            "caption_original": { "message": "[CAP] raw final", "transliteration": [] },
            "desktop_caption": true,
        })))
    });
    let delivery = Delivery::new(
        session.clone(),
        display(&Arc::new(Mutex::new(Vec::new()))),
        Arc::new(move |_| Admission {
            publish: Arc::clone(&publish),
            process: Arc::clone(&process),
            admitted: Arc::new(|| true),
            quiet: false,
            held: false,
        }),
        Arc::new(|_| {}),
        Box::new(|| {}),
    )
    .with_defer_final_publish(|_| true);
    delivery.start().unwrap();
    asr.behaviour.realtime_announce.fetch_add(1, Ordering::SeqCst);
    eventually_within(
        "deferred final settled",
        Duration::from_secs(5),
        || published.lock().unwrap().iter().any(|v| v["state"] == "outcome"),
        || format!("published={:?}", published.lock().unwrap()),
    );
    let rows = published.lock().unwrap().clone();
    assert!(
        !rows.iter().any(|v| v["state"] == "final"),
        "deferred final must not publish untransformed final row before settle: {rows:?}"
    );
    let translated = rows
        .iter()
        .find(|v| v["state"] == "translated")
        .expect("translated row published on settle");
    assert_eq!(translated["caption_text"], json!("[CAP] raw final"));
    assert_eq!(translated["caption_original"]["message"], json!("[CAP] raw final"));
    assert_eq!(translated["desktop_caption"], json!(true));
    assert!(delivery.close(Duration::from_secs(2)));
    assert!(session.close(Duration::from_secs(2)));
}
