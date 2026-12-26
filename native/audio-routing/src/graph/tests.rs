use crate::code::Code;
use serde_json::json;

use super::*;

fn node(id: u64, name: &str, media: &str, serial: Value, extra: Value) -> Value {
    let mut props = json!({"node.name": name, "media.class": media, "object.serial": serial});
    if let (Some(props), Some(extra)) = (props.as_object_mut(), extra.as_object()) {
        props.extend(extra.clone());
    }
    json!({"type": NODE, "id": id, "info": {"props": props, "params": {"Props": [{"mute": true}]}}})
}

fn graph() -> Graph {
    vec![
        json!({"type": CORE, "info": {"cookie": 42}}),
        node(10, "external.source", "Audio/Source", json!(110), json!({})),
        node(11, VC_SINK, "Audio/Sink", json!(111), json!({"astarot.managed.route": "v1"})),
    ]
}

#[test]
fn selection_rejects_unsafe_or_ambiguous_source() {
    let ok = select_source(&graph(), "external.source").unwrap();
    assert_eq!(ok, Endpoint { cookie: 42, serial: 110, name: "external.source".into(), media_class: "Audio/Source".into() });
    for fault in ["absent", "duplicate", "class", "feedback", "cookie", "serial", "marked", "legacy_feedback", "legacy_marked"] {
        if fault.starts_with("legacy") && !audio_route::READS_LEGACY_NAMES {
            continue;
        }
        let mut data = graph();
        let mut name = "external.source".to_owned();
        match fault {
            "absent" => {
                data.remove(1);
            }
            "duplicate" => data.push(data[1].clone()),
            "class" => data[1]["info"]["props"]["media.class"] = json!("Audio/Sink"),
            "feedback" => {
                name = MANAGED_SOURCE.into();
                data[1]["info"]["props"]["node.name"] = json!(name);
            }
            "cookie" => data[0]["info"]["cookie"] = json!(true),
            "serial" => data[1]["info"]["props"]["object.serial"] = json!("110"),
            // A route or a bridge of 0.6.0 and earlier feeds a virtual microphone too (ADR-014, 2.11).
            "legacy_feedback" => {
                name = "vrct.managed.source".into();
                data[1]["info"]["props"]["node.name"] = json!(name);
            }
            "legacy_marked" => data[1]["info"]["props"]["vrct.source.bridge"] = json!("v1"),
            _ => data[1]["info"]["props"]["astarot.source.bridge"] = json!("v1"),
        }
        assert!(select_source(&data, &name).is_err(), "{fault}");
    }
    if !audio_route::READS_LEGACY_NAMES {
        let mut legacy_named = graph();
        legacy_named[1]["info"]["props"]["node.name"] = json!("vrct.managed.source");
        assert!(select_source(&legacy_named, "vrct.managed.source").is_ok());
        let mut legacy_marked = graph();
        legacy_marked[1]["info"]["props"]["vrct.source.bridge"] = json!("v1");
        assert!(select_source(&legacy_marked, "external.source").is_ok());
    }
}

#[test]
fn ipc_identity_keeps_64_bit_serials_and_refuses_lookalikes() {
    let source = Endpoint { cookie: u32::MAX, serial: u64::MAX, name: "mic".into(), media_class: "Audio/Source".into() };
    let id = SourceId::from(&source).to_json();
    assert_eq!(id["serial"], json!("18446744073709551615"));
    assert_eq!(parse_source(&id).unwrap(), source);
    let bad = [
        json!({"cookie": "1", "serial": "2", "name": "mic"}),
        json!({"cookie": "01", "serial": "2", "name": "mic", "media_class": "Audio/Source"}),
        json!({"cookie": "4294967296", "serial": "2", "name": "mic", "media_class": "Audio/Source"}),
        json!({"cookie": 1, "serial": "2", "name": "mic", "media_class": "Audio/Source"}),
        json!({"cookie": "1", "serial": "2", "name": "astarot.managed.source", "media_class": "Audio/Source"}),
        json!({"cookie": "1", "serial": "2", "name": "astarot.source-bridge.tag.playback", "media_class": "Audio/Source"}),
        json!({"cookie": "1", "serial": "2", "name": "mic", "media_class": "Audio/Sink"}),
        json!({"cookie": "1", "serial": "2", "name": "", "media_class": "Audio/Source"}),
    ];
    for value in bad {
        assert_eq!(parse_source(&value).unwrap_err(), Error::new(Code::SourceBridgeSourceInvalid), "{value}");
    }
}

fn with_default(mut data: Graph, entries: Value) -> Graph {
    data.push(json!({"type": METADATA, "props": {"metadata.name": "default"}, "metadata": entries}));
    data
}

#[test]
fn microphone_list_skips_virtual_inputs_and_follows_the_real_default() {
    let mut data = graph();
    data.push(node(12, "usb.mic", "Audio/Source", json!(112), json!({"node.description": "Headset"})));
    data.push(node(13, "usb.mic2", "Audio/Source", json!(113), json!({"node.description": "Headset"})));
    data.push(node(14, MANAGED_SOURCE, "Audio/Source", json!(114), json!({"astarot.managed.route": "v1"})));
    let data = with_default(
        data,
        json!([{"subject": 0, "key": "default.audio.source", "value": {"name": MANAGED_SOURCE}}, {"subject": 0, "key": "default.configured.audio.source", "value": "{\"name\": \"usb.mic2\"}"}]),
    );
    let (devices, default) = microphone_devices(&data);
    let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["external.source", "Headset (usb.mic)", "Headset (usb.mic2)"]);
    assert_eq!(default.unwrap().node_name.as_deref(), Some("usb.mic2"));
    let (_, first) = microphone_devices(&graph());
    assert_eq!(first.unwrap().node_name.as_deref(), Some("external.source"));
    assert_eq!(microphone_devices(&[]), (vec![], None));
}

#[test]
fn default_output_reads_subject_zero_and_falls_back_to_configured() {
    let data = with_default(
        graph(),
        json!([{"subject": 5, "key": "default.audio.sink", "value": {"name": "other"}}, {"subject": 0, "key": "default.configured.audio.sink", "value": "{\"name\":\"speakers\"}"}]),
    );
    assert_eq!(default_output(&data).unwrap(), "speakers");
    assert_eq!(current_sink(&data), None, "a configured preference cannot authorize playback");
    assert_eq!(default_output(&graph()).unwrap_err(), Error::new(Code::OutputMissing));
}

#[test]
fn outputs_are_sinks_by_node_name() {
    let mut data = graph();
    data.push(node(15, "alsa.out", "Audio/Sink", json!(115), json!({"node.description": "Speakers"})));
    let outputs = enumerate_outputs(&data).unwrap();
    assert_eq!(outputs, [OutputOption { id: VC_SINK.into(), label: VC_SINK.into() }, OutputOption { id: "alsa.out".into(), label: "Speakers".into() }]);
}

fn managed() -> Graph {
    let mut data = vec![json!({"type": CORE, "info": {"cookie": 7}})];
    for (i, (name, media)) in REQUIRED.iter().enumerate() {
        data.push(node(20 + i as u64, name, media, json!(200 + i as u64), json!({"astarot.managed.route": "v1"})));
    }
    data
}

#[test]
fn managed_route_requires_every_endpoint_exactly_once() {
    assert_eq!(parse_managed(&managed(), false).unwrap(), GateState { identity: (7, 200), muted: true });
    assert_eq!(parse_managed(&managed(), true).unwrap(), GateState { identity: (7, 202), muted: true });
    assert!(managed_ready(&managed()));
    let faults: [fn(&mut Graph); 6] = [
        |g| {
            g.remove(2);
        },
        |g| g.push(g[1].clone()),
        |g| g[1]["info"]["props"]["astarot.managed.route"] = json!("v2"),
        |g| g[1]["info"]["params"]["Props"] = json!([{"mute": true}, {"mute": false}]),
        |g| g[1]["info"]["params"]["Props"] = json!([{"mute": 1}]),
        |g| g.push(json!({"type": CORE, "info": {"cookie": 8}})),
    ];
    for fault in faults {
        let mut data = managed();
        fault(&mut data);
        assert_eq!(parse_managed(&data, false).unwrap_err(), Error::new(Code::ManagedEndpointMissingOrInvalid));
    }
}

fn bridged(fault: &str) -> Graph {
    let mut data = graph();
    for (id, suffix, media, serial) in [(20, "capture", "Stream/Input/Audio", 120), (21, "playback", "Stream/Output/Audio", 121)] {
        data.push(node(id, &format!("astarot.source-bridge.tag.{suffix}"), media, json!(serial), json!({"astarot.source.bridge": "v1", "client.id": 30})));
    }
    for (a, b) in [(10, 20), (21, 11)] {
        data.push(json!({"type": LINK, "info": {"output-node-id": a, "input-node-id": b, "state": "active"}}));
    }
    match fault {
        "missing_link" => {
            data.pop();
        }
        "wrong_link" => data[6]["info"]["input-node-id"] = json!(99),
        "extra_link" => data.push(json!({"type": LINK, "info": {"output-node-id": 99, "input-node-id": 20, "state": "active"}})),
        "owner" => data[4]["info"]["props"]["client.id"] = json!(999),
        "state" => data[5]["info"]["state"] = json!("error"),
        _ => {}
    }
    data.push(json!({"id": 30, "type": CLIENT, "info": {"props": {"pipewire.sec.pid": 1234}}}));
    data
}

#[test]
fn bridge_links_need_complete_owned_links() {
    let source = select_source(&graph(), "external.source").unwrap();
    let sink = vc_sink(&graph()).unwrap();
    let playback = bridge_links(&bridged(""), &source, &sink, "tag", 1234, true).unwrap();
    assert_eq!(playback.serial, 121);
    assert_eq!(bridge_links(&bridged(""), &source, &sink, "tag", 1234, false).unwrap_err(), Error::new(Code::SourceBridgeMuteUnconfirmed));
    assert_eq!(bridge_links(&bridged(""), &source, &sink, "tag", 99, true).unwrap_err(), Error::new(Code::SourceBridgeStreamOwnerInvalid));
    for (fault, code) in [
        ("missing_link", "source_bridge_links_missing"),
        ("wrong_link", "source_bridge_links_invalid"),
        ("extra_link", "source_bridge_links_invalid"),
        ("owner", "source_bridge_stream_owner_invalid"),
        ("state", "source_bridge_links_invalid"),
    ] {
        assert_eq!(bridge_links(&bridged(fault), &source, &sink, "tag", 1234, true).unwrap_err().code(), code, "{fault}");
    }
    let mut replaced = bridged("");
    replaced[1]["info"]["props"]["object.serial"] = json!(999);
    assert_eq!(bridge_links(&replaced, &source, &sink, "tag", 1234, true).unwrap_err(), Error::new(Code::SourceBridgeEndpointChanged));
}

#[test]
fn the_route_names_begin_with_its_prefix() {
    let prefix = audio_route::NODE_PREFIX.current();
    assert_eq!(prefix, "astarot.managed.");
    for name in [MANAGED_SOURCE, TTS_SINK, VC_SINK, MIX_SINK] {
        assert!(name.starts_with(prefix), "{name}");
        assert!(is_virtual_name(name), "{name}");
    }
    assert_eq!(ROUTE_PROPERTY, "astarot.managed.route");
    assert_eq!(BRIDGE_PROPERTY, "astarot.source.bridge");
    assert_eq!(bridge_stream("0123", "playback"), "astarot.source-bridge.0123.playback");
    // A route of 0.6.0 and earlier is not this route: its marker does not count.
    let mut data = managed();
    for item in data.iter_mut().skip(1) {
        let props = item["info"]["props"].as_object_mut().unwrap();
        props.remove("astarot.managed.route");
        props.insert("vrct.managed.route".into(), json!("v1"));
    }
    assert!(!managed_ready(&data));
}

fn playback_graph() -> Graph {
    let mut data = graph();
    data.push(node(12, "speaker", "Audio/Sink", json!(112), json!({
        "device.api":"alsa", "device.id":13, "api.alsa.pcm.card":0,
        "factory.name":"api.alsa.pcm.sink", "api.alsa.pcm.stream":"playback"
    })));
    data.push(json!({"type":DEVICE, "id":13, "info":{"props":{
        "media.class":"Audio/Device", "device.api":"alsa:pcm", "device.bus":"usb", "api.alsa.card":0
    }}}));
    data
}

#[test]
fn local_playback_requires_unique_hardware_and_rejects_virtual_nodes() {
    let mut data = playback_graph();
    assert_eq!(local_playback(&data, "speaker").unwrap().serial, 112);
    data[4]["info"]["props"]["device.bus"] = json!("bluetooth");
    assert!(local_playback(&data, "speaker").is_none());
    data[4]["info"]["props"]["device.bus"] = json!("pci");
    data[4]["info"]["props"]["device.api"] = json!("alsa");
    assert_eq!(local_playback(&data, "speaker").unwrap().serial, 112);
    for index in [3, 4] {
        for key in ["node.virtual", "node.loopback", "node.link-group", ROUTE_PROPERTY, BRIDGE_PROPERTY] {
            let mut changed = data.clone();
            changed[index]["info"]["props"][key] = json!(true);
            assert!(local_playback(&changed, "speaker").is_none(), "{index} {key}");
        }
        for key in data[index]["info"]["props"].as_object().unwrap().keys() {
            let mut changed = data.clone();
            changed[index]["info"]["props"].as_object_mut().unwrap().remove(key);
            assert!(local_playback(&changed, "speaker").is_none(), "{index} {key}");
        }
        let mut duplicate = data.clone();
        let mut other = data[index].clone();
        if index == 3 {
            other["id"] = json!(14);
            other["info"]["props"]["object.serial"] = json!(114);
        }
        duplicate.push(other);
        assert!(local_playback(&duplicate, "speaker").is_none());
    }
}

#[test]
fn a_node_bus_cannot_replace_or_contradict_the_device() {
    let mut data = playback_graph();
    data[3]["info"]["props"]["device.bus"] = json!("usb");
    assert!(local_playback(&data, "speaker").is_some());
    for (index, key, value) in [
        (3, "device.id", json!("13")), (3, "device.id", json!(11)),
        (3, "device.api", json!("other")), (3, "device.bus", json!("virtual")),
        (3, "factory.name", json!("support.null-audio-sink")),
        (3, "api.alsa.pcm.stream", json!("capture")), (3, "media.class", json!("Audio/Source")),
        (4, "api.alsa.card", json!(1)), (4, "device.api", json!("bluez5")),
        (4, "device.bus", json!("pci")), (4, "device.bus", Value::Null),
        (4, "media.class", json!("Audio/Sink")),
    ] {
        let mut changed = data.clone();
        changed[index]["info"]["props"][key] = value;
        assert!(local_playback(&changed, "speaker").is_none(), "{index} {key}");
    }
    data[4]["type"] = json!(NODE);
    assert!(local_playback(&data, "speaker").is_none());
    data.pop();
    assert!(local_playback(&data, "speaker").is_none());
}

#[test]
fn speaker_rows_require_physical_playback_and_bind_the_server_and_node() {
    let mut data = playback_graph();
    data.retain(|item| prop_str(item, "media.class") != Some("Audio/Source"));
    assert!(microphone_devices(&data).0.is_empty());
    assert!(speaker_devices(&data).1.is_none(), "no implicit first output");
    let mut data = with_default(data, json!([{"subject":0,"key":"default.audio.sink","value":{"name":"speaker"}}]));
    let (rows, default) = speaker_devices(&data);
    assert_eq!(rows.len(), 1, "the managed sink is never offered");
    assert_eq!(default.as_ref(), rows.first());
    assert_eq!(speaker_endpoint(&rows[0]), Some(endpoint(&data, "speaker", "Audio/Sink").unwrap()));
    let managed = with_default(playback_graph(), json!([
        {"subject":0, "key":"default.audio.sink", "value":{"name":VC_SINK}},
        {"subject":0, "key":"default.configured.audio.sink", "value":{"name":"speaker"}}
    ]));
    assert_eq!(speaker_devices(&managed).1, default);
    let original = &rows[0].endpoint_id;
    data[0]["info"]["cookie"] = json!(43);
    assert_ne!(&speaker_devices(&data).0[0].endpoint_id, original);
    data[0]["info"]["cookie"] = json!(42);
    let sink = data.iter_mut().find(|item| node_name(item) == Some("speaker")).unwrap();
    sink["info"]["props"]["object.serial"] = json!(113);
    assert_ne!(&speaker_devices(&data).0[0].endpoint_id, original);
    for key in ["node.virtual", "node.loopback", ROUTE_PROPERTY, "vrct.asr.capture"] {
        let mut unsafe_graph = data.clone();
        let sink = unsafe_graph.iter_mut().find(|item| node_name(item) == Some("speaker")).unwrap();
        sink["info"]["props"][key] = json!(true);
        assert_eq!(speaker_devices(&unsafe_graph), (vec![], None), "{key}");
    }
}

#[test]
fn bluetooth_requires_a_connected_matching_parent_and_its_own_monitor() {
    let mut data = graph();
    data.push(node(12, "bluez_output.test.1", "Audio/Sink", json!(112), json!({
        "device.api":"bluez5", "device.id":13, "factory.name":"api.bluez5.a2dp.sink",
        "api.bluez5.profile":"a2dp-sink", "api.bluez5.address":"02:00:00:00:00:01", "node.description":"Headset"
    })));
    data.push(json!({"id":13, "type":DEVICE, "info":{"props":{
        "media.class":"Audio/Device", "device.api":"bluez5", "device.bus":"bluetooth",
        "api.bluez5.connection":"connected", "api.bluez5.address":"02:00:00:00:00:01"
    }}}));
    data.push(json!({"id":14, "type":PORT, "info":{"props":{"node.id":12, "port.direction":"out", "port.monitor":true}}}));
    let name = "bluez_output.test.1";
    let mut data = with_default(data, json!([{"subject":0,"key":"default.audio.sink","value":{"name":name}}]));
    let (rows, default) = speaker_devices(&data);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "Headset");
    assert_eq!(default.as_ref(), rows.first());
    assert_eq!(speaker_endpoint(&rows[0]), Some(endpoint(&data, name, "Audio/Sink").unwrap()));
    assert!(local_playback(&data, name).is_none(), "listening must not grant sharing");
    for (index, key, value) in [
        (3, "device.api", json!("alsa")), (3, "factory.name", json!("support.null-audio-sink")),
        (3, "api.bluez5.profile", json!("headset-head-unit")), (3, "device.bus", json!("usb")),
        (3, "device.id", json!("13")), (3, "node.loopback", json!(true)), (3, "node.link-group", json!("loop")),
        (3, ROUTE_PROPERTY, json!("v1")), (4, "node.virtual", json!(true)), (4, "media.class", json!("Audio/Sink")),
        (4, "device.api", json!("alsa")), (4, "device.bus", json!("pci")),
        (4, "api.bluez5.address", json!("02:00:00:00:00:02")), (4, "api.bluez5.connection", json!("disconnected")),
        (5, "node.id", json!(11)), (5, "port.direction", json!("in")), (5, "port.monitor", json!(false)),
    ] {
        let mut changed = data.clone();
        changed[index]["info"]["props"][key] = value;
        assert_eq!(speaker_devices(&changed), (vec![], None), "{index} {key}");
    }
    for index in [3, 4, 5] {
        let mut missing = data.clone();
        missing.remove(index);
        assert_eq!(speaker_devices(&missing), (vec![], None));
    }
    let mut unnamed = data.clone();
    unnamed[3]["info"]["props"].as_object_mut().unwrap().remove("node.description");
    assert_eq!(speaker_devices(&unnamed).0[0].name, "Bluetooth (112)");
    let mut duplicate = data.clone();
    duplicate.push(data[4].clone());
    assert_eq!(speaker_devices(&duplicate), (vec![], None));
    for index in [3, 4] {
        data[index]["info"]["props"]["api.bluez5.address"] = json!("bad");
    }
    assert_eq!(speaker_devices(&data), (vec![], None));
}

#[test]
fn select_source_and_microphone_devices_reject_virtual_and_ambiguous_nodes() {
    let solocast = "alsa_input.usb-Kingston_HyperX_SoloCast-00.analog-stereo";
    let base = || {
        vec![
            json!({"type": CORE, "info": {"cookie": 3648287801u64}}),
            node(
                96,
                solocast,
                "Audio/Source",
                json!(70),
                json!({
                    "node.description": "HyperX SoloCast Analog Stereo",
                    "device.api": "alsa",
                    "device.id": 100,
                    "factory.name": "api.alsa.pcm.source",
                    "device.bus": "usb",
                    "node.virtual": false,
                }),
            ),
            json!({"id": 100, "type": DEVICE, "info": {"props": {
                "media.class": "Audio/Device", "device.api": "alsa", "device.bus": "usb"
            }}}),
        ]
    };

    // Real physical microphone is accepted even when serial changes (70 -> 478).
    let (rows, default) = microphone_devices(&base());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].node_name.as_deref(), Some(solocast));
    assert_eq!(rows[0].endpoint_id.as_deref(), Some("3648287801:70:alsa_input.usb-Kingston_HyperX_SoloCast-00.analog-stereo"));
    assert_eq!(default.as_ref().and_then(|d| d.node_name.as_deref()), Some(solocast));

    // Virtual / loopback / null-sink / virtual-bus / app-owned microphones are refused.
    for (key, value) in [
        ("node.virtual", json!(true)),
        ("node.loopback", json!(true)),
        ("node.link-group", json!("loopback-6142-29")),
        ("factory.name", json!("support.null-audio-sink")),
        ("device.bus", json!("virtual")),
        ("vrct.asr.capture", json!("v1")),
    ] {
        let mut data = base();
        data[1]["info"]["props"][key] = value;
        assert!(select_source(&data, solocast).is_err(), "{key}");
        assert!(microphone_devices(&data).0.is_empty(), "{key}");
    }

    // Virtual parent Audio/Device also disqualifies the node.
    for (key, value) in [("node.virtual", json!(true)), ("device.bus", json!("virtual"))] {
        let mut data = base();
        data[2]["info"]["props"][key] = value;
        assert!(select_source(&data, solocast).is_err(), "parent {key}");
        assert!(microphone_devices(&data).0.is_empty(), "parent {key}");
    }

    // Two nodes sharing the same node.name are ambiguous and neither is offered.
    let mut duplicate = base();
    let mut second = duplicate[1].clone();
    second["id"] = json!(97);
    second["info"]["props"]["object.serial"] = json!(478);
    duplicate.push(second);
    assert_eq!(select_source(&duplicate, solocast).unwrap_err(), Error::new(Code::SourceBridgeEndpointMissingOrAmbiguous));
    assert!(microphone_devices(&duplicate).0.is_empty());

    // BlueZ hardware identity spoofed with virtual/loopback props is refused too.
    let bluez = "bluez_input.E4_DC_43_13_CA_B0.1";
    for (key, value) in [("node.virtual", json!(true)), ("node.link-group", json!("loopback-2"))] {
        let data = vec![
            json!({"type": CORE, "info": {"cookie": 42}}),
            node(101, bluez, "Audio/Source", json!(201), json!({ key: value })),
        ];
        assert_eq!(select_source(&data, bluez).unwrap_err(), Error::new(Code::SourceBridgeFeedbackSource), "bluez {key}");
    }
}

#[test]
fn external_software_source_is_allowed_unless_fed_by_own_route() {
    let base_software = || {
        vec![
            json!({"type": CORE, "info": {"cookie": 42}}),
            node(
                10,
                MANAGED_SOURCE,
                "Audio/Source",
                json!(110),
                json!({"astarot.managed.route": "v1", "node.virtual": true, "node.link-group": "loopback-managed"}),
            ),
            node(
                11,
                MIX_SINK,
                "Audio/Sink",
                json!(111),
                json!({"astarot.managed.route": "v1", "node.virtual": true, "node.link-group": "loopback-managed"}),
            ),
            node(
                20,
                "external.mic.sink",
                "Audio/Sink",
                json!(120),
                json!({"node.virtual": true, "node.link-group": "loopback-external"}),
            ),
            node(
                21,
                "external.mic.source",
                "Audio/Source",
                json!(121),
                json!({"node.virtual": true, "node.passive": true, "node.link-group": "loopback-external"}),
            ),
        ]
    };

    // An independent PipeWire software/loopback microphone (e.g. filter-chain or private-graph
    // test mic) is selectable, while the managed virtual microphone itself stays refused.
    assert_eq!(select_source(&base_software(), "external.mic.source").unwrap().serial, 121);
    assert_eq!(select_source(&base_software(), MANAGED_SOURCE).unwrap_err(), Error::new(Code::SourceBridgeFeedbackSource));

    // Forwarding external.mic.source INTO ASTAROT's bridge capture is forward flow, not feedback.
    let mut forwarded = base_software();
    forwarded.push(node(
        30,
        "astarot.source-bridge.tag.capture",
        "Stream/Input/Audio",
        json!(130),
        json!({"astarot.source.bridge": "v1", "node.link-group": "loopback-bridge"}),
    ));
    forwarded.push(json!({"type": LINK, "info": {"output-node-id": 21, "input-node-id": 30, "state": "active"}}));
    assert_eq!(select_source(&forwarded, "external.mic.source").unwrap().serial, 121);

    // Direct feedback: ASTAROT's managed source linked into external.mic.sink taints external.mic.source.
    let mut direct_feedback = base_software();
    direct_feedback.push(json!({"type": LINK, "info": {"output-node-id": 10, "input-node-id": 20, "state": "active"}}));
    assert_eq!(
        select_source(&direct_feedback, "external.mic.source").unwrap_err(),
        Error::new(Code::SourceBridgeFeedbackSource)
    );
    assert!(microphone_devices(&direct_feedback).0.is_empty());

    // Multi-hop feedback through an intermediate loopback is also refused.
    let mut two_hop = base_software();
    two_hop.push(node(40, "mid.sink", "Audio/Sink", json!(140), json!({"node.virtual": true, "node.link-group": "loopback-mid"})));
    two_hop.push(node(41, "mid.source", "Audio/Source", json!(141), json!({"node.virtual": true, "node.link-group": "loopback-mid"})));
    two_hop.push(json!({"type": LINK, "info": {"output-node-id": 10, "input-node-id": 40, "state": "active"}}));
    two_hop.push(json!({"type": LINK, "info": {"output-node-id": 41, "input-node-id": 20, "state": "active"}}));
    assert_eq!(select_source(&two_hop, "external.mic.source").unwrap_err(), Error::new(Code::SourceBridgeFeedbackSource));

    // A node sharing the managed route's link-group is refused even without the route name or marker.
    let mut shared_group = base_software();
    shared_group[4]["info"]["props"]["node.link-group"] = json!("loopback-managed");
    assert_eq!(select_source(&shared_group, "external.mic.source").unwrap_err(), Error::new(Code::SourceBridgeFeedbackSource));

    // Null-sink, node.loopback=true, device.bus=virtual, and malformed link-group stay refused on
    // non-hardware names too.
    for (key, value) in [
        ("factory.name", json!("support.null-audio-sink")),
        ("node.loopback", json!(true)),
        ("device.bus", json!("virtual")),
        ("node.link-group", json!(true)),
        ("node.link-group", json!("")),
    ] {
        let mut bad = base_software();
        bad[4]["info"]["props"][key] = value;
        assert_eq!(select_source(&bad, "external.mic.source").unwrap_err(), Error::new(Code::SourceBridgeFeedbackSource), "{key}");
    }
}

#[test]
fn microphone_default_ignores_metadata_for_individual_nodes() {
    let mut data = graph();
    data.push(node(12, "usb.mic", "Audio/Source", json!(112), json!({})));
    for key in ["default.audio.source", "default.configured.audio.source"] {
        let input = with_default(
            data.clone(),
            json!([
                {"subject": 0, "key": key, "value": {"name": "usb.mic"}},
                {"subject": 10, "key": key, "value": {"name": "external.source"}}
            ]),
        );
        let (_, default) = microphone_devices(&input);
        assert_eq!(default.unwrap().node_name.as_deref(), Some("usb.mic"), "{key}");
    }
}

#[test]
fn app_streams_excludes_own_nodes_and_prefers_running_stream() {
    let graph = vec![
        json!({ "type": CORE, "info": { "cookie": 77 } }),
        json!({ "id": 1, "type": CLIENT, "info": { "props": { "pipewire.sec.pid": 4242 } } }),
        // Own stream by PID
        json!({
            "id": 10,
            "type": NODE,
            "info": {
                "state": "running",
                "props": {
                    "node.name": "astarot-tts",
                    "media.class": "Stream/Output/Audio",
                    "object.serial": 100,
                    "client.id": 1,
                    "application.name": "ASTAROT",
                    "application.process.binary": "astarot"
                }
            }
        }),
        // Own stream by route marker
        json!({
            "id": 11,
            "type": NODE,
            "info": {
                "state": "running",
                "props": {
                    "node.name": "astarot.managed.tts.output",
                    "media.class": "Stream/Output/Audio",
                    "object.serial": 101,
                    "application.process.binary": "pw-loopback"
                }
            }
        }),
        // Firefox idle stream (lower serial)
        json!({
            "id": 20,
            "type": NODE,
            "info": {
                "state": "idle",
                "props": {
                    "node.name": "Firefox",
                    "media.class": "Stream/Output/Audio",
                    "object.serial": 200,
                    "application.name": "Firefox",
                    "application.process.binary": "firefox",
                    "application.process.id": 9001
                }
            }
        }),
        // Firefox running stream (higher serial)
        json!({
            "id": 21,
            "type": NODE,
            "info": {
                "state": "running",
                "props": {
                    "node.name": "Firefox",
                    "media.class": "Stream/Output/Audio",
                    "object.serial": 205,
                    "application.name": "Firefox",
                    "application.process.binary": "firefox",
                    "application.process.id": 9001
                }
            }
        }),
        // VRChat under Wine/Proton
        json!({
            "id": 22,
            "type": NODE,
            "info": {
                "state": "running",
                "props": {
                    "node.name": "VRChat",
                    "media.class": "Stream/Output/Audio",
                    "object.serial": 300,
                    "application.name": "VRChat",
                    "application.process.binary": "VRChat.exe",
                    "application.process.id": 9002
                }
            }
        }),
        // Non-playback node ignored
        json!({
            "id": 23,
            "type": NODE,
            "info": {
                "state": "running",
                "props": {
                    "node.name": "alsa_output.headphones",
                    "media.class": "Audio/Sink",
                    "object.serial": 400
                }
            }
        }),
    ];

    let apps = running_audio_apps(&graph, 4242);
    assert_eq!(
        apps,
        vec![
            crate::app_capture::RunningAudioApp { executable: "firefox".into(), label: "Firefox".into(), active_streams: 2 },
            crate::app_capture::RunningAudioApp { executable: "VRChat.exe".into(), label: "VRChat".into(), active_streams: 1 },
        ]
    );

    let chosen = select_app_stream(&graph, "firefox", 4242).expect("selects running Firefox stream");
    assert_eq!(chosen.endpoint.serial, 205);
    assert!(chosen.running);
    assert_eq!(select_app_stream(&graph, "discord", 4242), None);
}
