//! Contract edge-case tests for VOICEVOX `ready` events, packet framing, and AudioQuery
//! preparation.

use astarot_voicevox::protocol::{codes, read_packet, Event, ProtocolError, Ready, Scales, Style, Synthesis, Voice, HEADER_LIMIT, MAX_PCM_BYTES, MAX_THREADS, PROTOCOL, RATE};
use astarot_voicevox::synthesis::prepare_query;
use serde_json::{json, Value};

const MAGIC: &[u8; 4] = b"VVX1";
const EOF: ProtocolError = ProtocolError("voicevox_worker_eof");
const INVALID: ProtocolError = ProtocolError("voicevox_packet_invalid");

fn raw_packet(header: &[u8], pcm: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(8 + header.len() + pcm.len());
    packet.extend_from_slice(MAGIC);
    packet.extend_from_slice(&(header.len() as u32).to_le_bytes());
    packet.extend_from_slice(header);
    packet.extend_from_slice(pcm);
    packet
}

fn parse_event(header: Value, pcm: Vec<u8>) -> Result<Event, ProtocolError> {
    let map = header.as_object().expect("header must be a JSON object").clone();
    Event::parse(&map, pcm)
}

fn ready_header() -> Value {
    json!({
        "type": "ready",
        "protocol": PROTOCOL,
        "version": "0.17.1",
        "gpu": false,
        "threads": 8,
        "synthesis": "parts",
        "rate": RATE,
        "voices": [
            {
                "speaker_uuid": "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9",
                "name": "ずんだもん",
                "styles": [{ "id": 3, "name": "ノーマル" }]
            }
        ]
    })
}

#[test]
fn ready_event_enforces_envelope_flags_bounds_and_all_nested_entries() {
    // Valid boundary: threads=1, gpu=false, synthesis=parts, empty voices.
    let mut min_ready = ready_header();
    min_ready["threads"] = json!(1);
    min_ready["voices"] = json!([]);
    assert_eq!(parse_event(min_ready, Vec::new()).unwrap(), Event::Ready(Ready { version: "0.17.1".into(), gpu: false, threads: 1, synthesis: Synthesis::Parts, voices: Vec::new() }));

    // Valid multi-voice and multi-style Ready with gpu=true, threads=MAX_THREADS, synthesis=whole.
    let mixed_case_uuid = "01234567-89ab-CDEF-0123-456789abcdef";
    let second_uuid = "00000000-0000-0000-0000-000000000000";
    let mut full_ready = ready_header();
    full_ready["gpu"] = json!(true);
    full_ready["threads"] = json!(MAX_THREADS);
    full_ready["synthesis"] = json!("whole");
    full_ready["voices"] = json!([
        {
            "speaker_uuid": mixed_case_uuid,
            "name": "B",
            "styles": [
                { "id": 0, "name": "x" },
                { "id": u32::MAX, "name": "y" }
            ]
        },
        {
            "speaker_uuid": second_uuid,
            "name": "空",
            "styles": []
        }
    ]);
    assert_eq!(
        parse_event(full_ready, Vec::new()).unwrap(),
        Event::Ready(Ready {
            version: "0.17.1".into(),
            gpu: true,
            threads: MAX_THREADS,
            synthesis: Synthesis::Whole,
            voices: vec![
                Voice { speaker_uuid: mixed_case_uuid.into(), name: "B".into(), styles: vec![Style { id: 0, name: "x".into() }, Style { id: u32::MAX, name: "y".into() },] },
                Voice { speaker_uuid: second_uuid.into(), name: "空".into(), styles: Vec::new() },
            ],
        })
    );

    // Non-empty PCM is rejected for ready events even when all header fields are valid.
    assert_eq!(parse_event(ready_header(), vec![1, 0]), Err(INVALID));

    // Scalar field validation: gpu type, rate, threads upper bound, protocol version, synthesis.
    let mut bad_gpu = ready_header();
    bad_gpu["gpu"] = json!(1);
    assert_eq!(parse_event(bad_gpu, Vec::new()), Err(INVALID));

    let mut bad_rate = ready_header();
    bad_rate["rate"] = json!(48_000);
    assert_eq!(parse_event(bad_rate, Vec::new()), Err(INVALID));

    let mut too_many_threads = ready_header();
    too_many_threads["threads"] = json!(MAX_THREADS + 1);
    assert_eq!(parse_event(too_many_threads, Vec::new()), Err(INVALID));

    let mut bad_protocol = ready_header();
    bad_protocol["protocol"] = json!(PROTOCOL + 1);
    assert_eq!(parse_event(bad_protocol, Vec::new()), Err(INVALID));

    let mut bad_synthesis = ready_header();
    bad_synthesis["synthesis"] = json!("other");
    assert_eq!(parse_event(bad_synthesis, Vec::new()), Err(INVALID));

    // Nested validation must inspect every voice and every style, not only the first entry.
    let mut bad_second_voice = ready_header();
    bad_second_voice["voices"] = json!([
        {
            "speaker_uuid": "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9",
            "name": "ずんだもん",
            "styles": [{ "id": 3, "name": "ノーマル" }]
        },
        { "speaker_uuid": "x", "name": "B", "styles": [] }
    ]);
    assert_eq!(parse_event(bad_second_voice, Vec::new()), Err(INVALID));

    let mut bad_second_style_id = ready_header();
    bad_second_style_id["voices"] = json!([
        {
            "speaker_uuid": "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9",
            "name": "ずんだもん",
            "styles": [{ "id": 3, "name": "ノーマル" }]
        },
        {
            "speaker_uuid": second_uuid,
            "name": "B",
            "styles": [
                { "id": 1, "name": "x" },
                { "id": u64::from(u32::MAX) + 1, "name": "y" }
            ]
        }
    ]);
    assert_eq!(parse_event(bad_second_style_id, Vec::new()), Err(INVALID));

    let mut bad_second_style_name = ready_header();
    bad_second_style_name["voices"] = json!([
        {
            "speaker_uuid": "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9",
            "name": "ずんだもん",
            "styles": [{ "id": 3, "name": "ノーマル" }]
        },
        {
            "speaker_uuid": second_uuid,
            "name": "B",
            "styles": [
                { "id": 1, "name": "x" },
                { "id": 2, "name": "" }
            ]
        }
    ]);
    assert_eq!(parse_event(bad_second_style_name, Vec::new()), Err(INVALID));
}

#[test]
fn read_packet_validates_magic_bounds_truncation_and_byte_consumption() {
    // Bad magic must be refused even when the header JSON and pcm_bytes are completely valid.
    for pos in 0..4 {
        let mut bad_magic = raw_packet(br#"{"pcm_bytes":0}"#, &[]);
        bad_magic[pos] ^= 1;
        assert_eq!(read_packet(&mut bad_magic.as_slice()), Err(INVALID), "magic byte {pos}");
    }

    // Header length below 2 or above HEADER_LIMIT is rejected before reading header bytes.
    for length in [1u32, (HEADER_LIMIT + 1) as u32] {
        let mut packet = MAGIC.to_vec();
        packet.extend_from_slice(&length.to_le_bytes());
        packet.push(b'x');
        let mut cursor = packet.as_slice();
        assert_eq!(read_packet(&mut cursor), Err(INVALID), "header length {length}");
        assert_eq!(cursor.len(), 1, "invalid header length must not consume payload bytes");
    }

    // Concatenated packets consume exact byte counts and leave the second packet intact.
    let first = raw_packet(br#"{"pcm_bytes":2}"#, b"ab");
    let second = raw_packet(br#"{"pcm_bytes":0,"type":"quit"}"#, &[]);
    let mut joined = Vec::new();
    joined.extend_from_slice(&first);
    joined.extend_from_slice(&second);
    let mut cursor = joined.as_slice();
    let (h1, pcm1) = read_packet(&mut cursor).unwrap();
    assert_eq!(h1["pcm_bytes"], json!(2));
    assert_eq!(pcm1, b"ab");
    assert_eq!(cursor.len(), second.len());
    let (h2, pcm2) = read_packet(&mut cursor).unwrap();
    assert_eq!(h2["type"], json!("quit"));
    assert!(pcm2.is_empty());
    assert!(cursor.is_empty());

    // Truncated header body and truncated PCM body both report EOF, not INVALID.
    let mut truncated_header = MAGIC.to_vec();
    truncated_header.extend_from_slice(&15u32.to_le_bytes());
    truncated_header.extend_from_slice(br#"{"#);
    assert_eq!(read_packet(&mut truncated_header.as_slice()), Err(EOF));

    let truncated_pcm = raw_packet(br#"{"pcm_bytes":2}"#, b"a");
    assert_eq!(read_packet(&mut truncated_pcm.as_slice()), Err(EOF));

    // Invalid pcm_bytes declarations (odd, over MAX_PCM_BYTES, non-integer, missing) return INVALID
    // without consuming the trailing bytes.
    let over_limit = format!(r#"{{"pcm_bytes":{}}}"#, MAX_PCM_BYTES + 2);
    for (label, header, tail) in [
        ("odd pcm_bytes", br#"{"pcm_bytes":1}"#.as_slice(), b"abc".as_slice()),
        ("over MAX_PCM_BYTES", over_limit.as_bytes(), b"abc".as_slice()),
        ("string pcm_bytes", br#"{"pcm_bytes":"2"}"#.as_slice(), b"abc".as_slice()),
        ("missing pcm_bytes", br#"{}"#.as_slice(), b"abc".as_slice()),
    ] {
        let packet = raw_packet(header, tail);
        let mut cursor = packet.as_slice();
        assert_eq!(read_packet(&mut cursor), Err(INVALID), "{label}");
        assert_eq!(cursor, tail, "{label}: must not consume trailing bytes");
    }
}

#[test]
fn prepare_query_applies_only_changed_scales_and_preserves_nested_fields() {
    // Default scales do not add scale keys to an empty object, and do not overwrite existing ones.
    let empty_prepared: Value = serde_json::from_str(&prepare_query("{}", &Scales::default()).unwrap()).unwrap();
    assert_eq!(empty_prepared, json!({ "outputSamplingRate": RATE, "outputStereo": false }));

    let existing = r#"{"speedScale":0.75,"volumeScale":0.5,"pitchScale":0.1,"intonationScale":2.0}"#;
    let unchanged: Value = serde_json::from_str(&prepare_query(existing, &Scales::default()).unwrap()).unwrap();
    assert_eq!(
        unchanged,
        json!({
            "speedScale": 0.75,
            "volumeScale": 0.5,
            "pitchScale": 0.1,
            "intonationScale": 2.0,
            "outputSamplingRate": RATE,
            "outputStereo": false
        })
    );

    // Changed volume, pitch, and intonation scales are written while nested unknown fields stay.
    let with_extra = r#"{"extra":{"nested":[1,true,"あ"]}}"#;
    let changed: Value = serde_json::from_str(&prepare_query(with_extra, &Scales { speed: 1.0, volume: 0.5, pitch: -0.125, intonation: 1.25 }).unwrap()).unwrap();
    assert_eq!(
        changed,
        json!({
            "extra": { "nested": [1, true, "あ"] },
            "volumeScale": 0.5,
            "pitchScale": -0.125,
            "intonationScale": 1.25,
            "outputSamplingRate": RATE,
            "outputStereo": false
        })
    );

    // Malformed JSON and non-object JSON fail with SYNTHESIS_FAILED.
    assert_eq!(prepare_query("{", &Scales::default()), Err(codes::SYNTHESIS_FAILED));
    assert_eq!(prepare_query("null", &Scales::default()), Err(codes::SYNTHESIS_FAILED));
}
