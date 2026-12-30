use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

fn sentence(text: &str) -> Sentence<'_> {
    Sentence {
        deck: "Study",
        note_type: "Sentence",
        sentence_field: "文",
        meaning_field: "意味",
        sentence: text,
        meaning: "A & B",
    }
}

// A script of HTTP exchanges on a private ephemeral port. Closing the listener after
// the last reply also prevents a test from ever reaching a running Anki instance.
fn run(server: impl FnOnce(&TcpListener) + Send, test: impl FnOnce(&Client<'_>)) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let cancel = Cancel::new();
    let mut client = Client::new(Some("test-token"), &cancel).unwrap();
    client.port = listener.local_addr().unwrap().port();
    thread::scope(|scope| {
        scope.spawn(move || server(&listener));
        test(&client);
    });
}

fn exchange(listener: &TcpListener, method: &str, reply: impl FnOnce(Value) -> Option<Value>) {
    let deadline = Instant::now() + TIMEOUT;
    let mut tcp = loop {
        match listener.accept() {
            Ok((tcp, _)) => break tcp,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(1))
            }
            Err(e) => panic!("missing {method}: {e}"),
        }
    };
    tcp.set_nonblocking(false).unwrap();
    tcp.set_read_timeout(Some(TIMEOUT)).unwrap();
    let mut reader = BufReader::new(&tcp);
    let mut header = String::new();
    while !header.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut header).unwrap() > 0);
    }
    assert!(header.starts_with("POST /api/v1 HTTP/1.1\r\n"));
    assert!(header.contains("Authorization: Bearer test-token\r\n"));
    let len = header.lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap();
    let mut data = vec![0; len.parse().unwrap()];
    reader.read_exact(&mut data).unwrap();
    let request: Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(request["method"], method);
    assert_eq!(request["jsonrpc"], "2.0");
    assert!(!request.to_string().contains("test-token"));
    if method != "collection.get" {
        assert_eq!(request["params"]["session"], "s1");
    }
    if let Some(value) = reply(request["params"].clone()) {
        let data = value.to_string();
        write!(tcp, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", data.len(), data).unwrap();
    }
}

fn ok(result: Value) -> Option<Value> {
    Some(json!({"jsonrpc":"2.0", "id":1, "result":result}))
}

fn collection() -> Collection {
    Collection { profile: "Learner".into(), session: "s1".into() }
}

fn validated(listener: &TcpListener) -> Value {
    let mut note = Value::Null;
    exchange(listener, "notes.validate", |params| {
        note = params["note"].clone();
        ok(json!({"valid":true, "issues":[], "duplicateNoteIds":[]}))
    });
    note
}

#[test]
fn creates_only_the_checked_note_in_the_selected_session() {
    run(
        |listener| {
            exchange(listener, "collection.get", |_| ok(json!({"profile":"Learner","session":"s1"})));
            let mut checked = validated(listener);
            assert_eq!(checked["fields"]["文"], "&lt;b&gt;&#91;sound:x&#93;<br>日本語");
            assert_eq!(checked["fields"]["意味"], "A &amp; B");
            assert_eq!(checked["deck"]["name"], "Study");
            assert_eq!(checked["noteType"]["name"], "Sentence");
            assert_eq!(checked["duplicates"], json!({"allow":false,"scope":"collection"}));
            checked["session"] = json!("s1");
            exchange(listener, "notes.create", |params| {
                assert_eq!(params, checked);
                ok(json!({"noteId":"23","cardIds":["26"]}))
            });
        },
        |client| {
            let current = client.collection().unwrap();
            assert_eq!(current.profile, "Learner");
            let review = client.validate(&current, sentence("<b>[sound:x]\r\n日本語")).unwrap();
            assert!(matches!(client.add(review), Outcome::Added(23)));
        },
    );
}

#[test]
fn validation_fails_closed_for_duplicates_and_incomplete_or_wrong_replies() {
    run(
        |listener| {
            exchange(listener, "notes.validate", |_| ok(json!({"valid":false,"duplicateNoteIds":["27"]})));
            exchange(listener, "notes.validate", |_| ok(json!({"valid":true})));
            exchange(listener, "notes.validate", |_| Some(json!({"jsonrpc":"2.0","id":2,"result":{}})));
            exchange(listener, "notes.validate", |_| ok(json!({"valid":false,"duplicateNoteIds":[]})));
        },
        |client| {
            for expected in [Error::Duplicate, Error::InvalidReply, Error::InvalidReply, Error::Rejected] {
                assert_eq!(client.validate(&collection(), sentence("한국어")).err(), Some(expected));
            }
        },
    );
}

#[test]
fn lost_reply_is_reconciled_by_exact_tag_without_another_write() {
    run(
        |listener| {
            let checked = validated(listener);
            let tag = checked["tags"][0].as_str().unwrap();
            assert!(tag.starts_with("astarot_"));
            exchange(listener, "notes.create", |_| None);
            for (ids, found) in [
                (json!([]), None),
                (json!(["3", "4"]), None),
                (json!(["3"]), Some(format!("{tag}::child"))),
                (json!(["3"]), Some(tag.to_owned())),
            ] {
                exchange(listener, "notes.search", |p| {
                    assert_eq!(p["query"], format!("tag:{tag}"));
                    ok(json!({"ids":ids,"nextCursor":null}))
                });
                if let Some(found) = found {
                    exchange(listener, "notes.get", |p| {
                        assert_eq!(p["id"], "3");
                        ok(json!({"id":"3","tags":[found]}))
                    });
                }
            }
        },
        |client| {
            let review = client.validate(&collection(), sentence("简体中文")).unwrap();
            let Outcome::Unknown(receipt) = client.add(review) else { panic!("lost response") };
            assert_eq!(client.reconcile(&receipt), Ok(None));
            assert_eq!(client.reconcile(&receipt), Ok(None));
            assert_eq!(client.reconcile(&receipt), Ok(None));
            assert_eq!(client.reconcile(&receipt), Ok(Some(3)));
        },
    );
}

#[test]
fn session_change_and_cancellation_never_report_success() {
    run(
        |listener| {
            validated(listener);
            exchange(listener, "notes.create", |_| {
                Some(json!({
                    "jsonrpc":"2.0", "id":1, "error":{"code":1005,"message":"private"}
                }))
            });
            validated(listener);
        },
        |client| {
            let review = client.validate(&collection(), sentence("繁體中文")).unwrap();
            assert!(matches!(client.add(review), Outcome::Rejected(Error::CollectionChanged)));
            let review = client.validate(&collection(), sentence("English")).unwrap();
            client.cancel.cancel();
            assert!(matches!(client.add(review), Outcome::Rejected(Error::NotSent)));
        },
    );
}

#[test]
fn unsafe_headers_fields_and_invalid_ids_are_rejected() {
    let cancel = Cancel::new();
    for key in ["", "x\r\nInjected: header", "a b"] {
        assert!(matches!(Client::new(Some(key), &cancel), Err(Error::Authentication)));
    }
    cancel.cancel();
    let client = Client::new(None, &cancel).unwrap();
    for note in [sentence("  "), Sentence { meaning_field: "文", ..sentence("a") }] {
        assert_eq!(client.validate(&collection(), note).err(), Some(Error::InvalidInput));
    }
    for invalid in [json!(1), json!("01"), json!("0"), json!("-1"), json!("9223372036854775808")] {
        assert_eq!(entity_id(&invalid), None);
    }
}

#[test]
fn malformed_success_is_not_a_reason_to_write_again() {
    run(
        |listener| {
            validated(listener);
            exchange(listener, "notes.create", |_| ok(json!({"noteId":"23"})));
        },
        |client| {
            let review = client.validate(&collection(), sentence("sample")).unwrap();
            assert!(matches!(client.add(review), Outcome::Unknown(_)));
        },
    );
}

// Keep the peer open without draining its receive buffer. Bound the test even if
// a regression blocks the writer in the OS: dropping the peer releases that write.
fn stalled_upload(cancel_upload: bool) -> std::io::ErrorKind {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let cancel = Cancel::new();
    let mut client = Client::new(None, &cancel).unwrap();
    client.port = listener.local_addr().unwrap().port();
    let mut socket = client.connect().unwrap();
    let (peer, _) = listener.accept().unwrap();
    socket2::SockRef::from(socket.tcp()).set_send_buffer_size(8192).unwrap();
    socket2::SockRef::from(&peer).set_recv_buffer_size(8192).unwrap();
    assert!(socket.deadline().is_some());
    let (full, ready) = std::sync::mpsc::channel();
    let (done, result) = std::sync::mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(move || {
            // A single large write can succeed even with small buffers on Windows.
            // Disable waiting during setup so we can observe actual backpressure.
            let block = [b'x'; 16 * 1024];
            socket.set_deadline(None);
            loop {
                match socket.write(&block) {
                    Ok(n) => assert_ne!(n, 0),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) => panic!("filling the send buffer: {e}"),
                }
            }
            let wait = if cancel_upload { TIMEOUT } else { Duration::from_millis(250) };
            socket.set_deadline(Some(Instant::now() + wait));
            full.send(()).unwrap();
            // More space may become available as in-flight bytes are acknowledged.
            loop {
                if let Err(error) = socket.write_all(&block) {
                    let _ = done.send(error.kind());
                    break;
                }
            }
        });
        ready.recv_timeout(TIMEOUT).expect("the send buffer never filled");
        if cancel_upload {
            cancel.cancel();
        }
        let outcome = result.recv_timeout(Duration::from_secs(3));
        drop(peer);
        outcome.expect("the upload did not stop while the peer was connected")
    })
}

#[test]
fn a_stalled_upload_observes_the_deadline() {
    assert_eq!(stalled_upload(false), std::io::ErrorKind::TimedOut);
}

#[test]
fn a_stalled_upload_observes_cancellation() {
    assert_eq!(stalled_upload(true), std::io::ErrorKind::ConnectionAborted);
}
