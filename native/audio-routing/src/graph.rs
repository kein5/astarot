//! Reading a PipeWire graph: endpoints, defaults, the managed route and its links.
//!
//! A graph is a list of objects in the shape `pw-dump` prints. The native observer in
//! `pipewire::observer` builds the same shape from registry events, so the checks
//! here are the Python checks of [`source_bridge.py`], [`pipewire_gate.py`],
//! [`devices_pipewire.py`] and `device_manager._linuxMicDevices`, applied to the same
//! data. Every check that Python makes with `type(x) is int` refuses booleans and
//! strings here too.
//!
//! [`source_bridge.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/source_bridge.py
//! [`pipewire_gate.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/pipewire_gate.py
//! [`devices_pipewire.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/devices_pipewire.py

use serde_json::Value;

use astarot_app_identity::audio_route;

use crate::error::{Error, Result};
use crate::code::Code;
use crate::identity::Device;

pub type Graph = Vec<Value>;

pub(crate) const PORT: &str = "PipeWire:Interface:Port";
pub const NODE: &str = "PipeWire:Interface:Node";
pub const DEVICE: &str = "PipeWire:Interface:Device";
pub const CORE: &str = "PipeWire:Interface:Core";
pub const LINK: &str = "PipeWire:Interface:Link";
pub const CLIENT: &str = "PipeWire:Interface:Client";
pub const METADATA: &str = "PipeWire:Interface:Metadata";

/// The managed virtual microphone VRChat records from. The route's names begin with
/// [`audio_route::NODE_PREFIX`] (ADR-014, 2.8); the tests hold these to it.
pub const MANAGED_SOURCE: &str = "astarot.managed.source";
pub const TTS_SINK: &str = "astarot.managed.tts";
pub const VC_SINK: &str = "astarot.managed.vc";
pub const MIX_SINK: &str = "astarot.managed.mix";
/// The property (`v1`) on every node of the managed route.
pub const ROUTE_PROPERTY: &str = audio_route::ROUTE_PROPERTY.current();
/// The property (`v1`) on the source bridge's two streams.
pub const BRIDGE_PROPERTY: &str = audio_route::BRIDGE_PROPERTY.current();
/// The device page host of PipeWire inputs.
pub const PIPEWIRE_MIC_HOST: &str = "PipeWire";

pub fn kind(item: &Value) -> Option<&str> {
    item.get("type").and_then(Value::as_str)
}

/// `info.props` of an object, if it has them.
pub fn props(item: &Value) -> Option<&serde_json::Map<String, Value>> {
    item.get("info")?.get("props")?.as_object()
}

fn prop<'a>(item: &'a Value, key: &str) -> Option<&'a Value> {
    props(item)?.get(key)
}

fn prop_str<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    prop(item, key)?.as_str()
}

/// A Python `int` (not `bool`) in range.
fn as_int(value: &Value) -> Option<u64> {
    if value.is_boolean() {
        return None;
    }
    value.as_u64()
}

pub fn nodes(graph: &[Value]) -> impl Iterator<Item = &Value> {
    graph.iter().filter(|item| kind(item) == Some(NODE))
}

pub fn node_name(item: &Value) -> Option<&str> {
    prop_str(item, "node.name")
}

/// Whether `name` starts with a prefix of the endpoints that feed the virtual microphone,
/// under either spelling during 0.6.x (ADR-014, 2.11).
pub fn is_virtual_name(name: &str) -> bool {
    audio_route::is_route_name(name)
}

/// Whether `name` is one of the app's own nodes or streams (the route's, the source bridge's
/// or a capture for recognition), under either spelling during 0.6.x. Recognition never
/// records one.
pub fn is_own_name(name: &str) -> bool {
    audio_route::is_own_name(name)
}

/// Whether `props` carry the marker of the route or of the source bridge, under either
/// spelling during 0.6.x.
pub fn has_route_marker(props: &serde_json::Map<String, Value>) -> bool {
    audio_route::markers().any(|marker| props.contains_key(marker))
}

/// The name of one of the source bridge's streams (`capture` or `playback`).
pub fn bridge_stream(tag: &str, suffix: &str) -> String {
    format!("{}{tag}.{suffix}", audio_route::BRIDGE_PREFIX.current())
}

/// The name of the stream realtime recognition captures `source` (`mic` or `speaker`) through.
pub fn asr_capture_stream(source: &str) -> String {
    format!("{}{source}", audio_route::ASR_CAPTURE_PREFIX.current())
}

/// The one node named `name`.
pub fn node<'a>(graph: &'a [Value], name: &str) -> Result<&'a Value> {
    let mut matches = nodes(graph).filter(|item| node_name(item) == Some(name));
    match (matches.next(), matches.next()) {
        (Some(item), None) => Ok(item),
        _ => Err(Error::new(Code::SourceBridgeEndpointMissingOrAmbiguous)),
    }
}

/// A node bound to one server instance: the core cookie and the node's serial.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub cookie: u32,
    pub serial: u64,
    pub name: String,
    pub media_class: String,
}

/// The endpoint of the node named `name`, which must have `media_class`.
pub fn endpoint(graph: &[Value], name: &str, media_class: &str) -> Result<Endpoint> {
    let cores: Vec<&Value> = graph.iter().filter(|item| kind(item) == Some(CORE)).filter_map(|item| item.get("info")?.get("cookie")).collect();
    let item = node(graph, name)?;
    let invalid = || Error::new(Code::SourceBridgeEndpointInvalid);
    let cookie = match cores.as_slice() {
        [cookie] => as_int(cookie).filter(|&c| c <= u64::from(u32::MAX)).ok_or_else(invalid)? as u32,
        _ => return Err(invalid()),
    };
    let serial = prop(item, "object.serial").and_then(as_int).ok_or_else(invalid)?;
    if prop_str(item, "media.class") != Some(media_class) {
        return Err(invalid());
    }
    Ok(Endpoint { cookie, serial, name: name.to_owned(), media_class: media_class.to_owned() })
}

/// The input named `name`, refusing app-owned nodes, feedback routes, null-sinks,
/// virtual devices, and virtual nodes masquerading as hardware microphones.
pub fn select_source(graph: &[Value], name: &str) -> Result<Endpoint> {
    let source = endpoint(graph, name, "Audio/Source")?;
    let item = node(graph, name)?;
    if is_disallowed_source(graph, name, item) {
        return Err(Error::new(Code::SourceBridgeFeedbackSource));
    }
    Ok(source)
}

/// The managed VC input the bridge plays into.
pub fn vc_sink(graph: &[Value]) -> Result<Endpoint> {
    let sink = endpoint(graph, VC_SINK, "Audio/Sink")?;
    if prop_str(node(graph, VC_SINK)?, ROUTE_PROPERTY) != Some("v1") {
        return Err(Error::new(Code::SourceBridgeSinkInvalid));
    }
    Ok(sink)
}

/// An endpoint as it crosses the IPC boundary: numbers as decimal text, so that
/// 64-bit serials survive JavaScript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceId {
    pub cookie: String,
    pub serial: String,
    pub name: String,
    pub media_class: String,
}

impl From<&Endpoint> for SourceId {
    fn from(endpoint: &Endpoint) -> Self {
        Self { cookie: endpoint.cookie.to_string(), serial: endpoint.serial.to_string(), name: endpoint.name.clone(), media_class: endpoint.media_class.clone() }
    }
}

impl SourceId {
    /// The four fields as a JSON object.
    pub fn to_json(&self) -> Value {
        serde_json::json!({"cookie": self.cookie, "serial": self.serial, "name": self.name, "media_class": self.media_class})
    }
}

fn decimal(text: &Value, bits: u32) -> Option<u64> {
    let text = text.as_str()?;
    if !(1..=20).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) || (text.len() > 1 && text.starts_with('0')) {
        return None;
    }
    let value: u128 = text.parse().ok()?;
    (value < 1u128 << bits).then_some(value as u64)
}

/// Validate an IPC source identity.
pub fn parse_source(value: &Value) -> Result<Endpoint> {
    let invalid = || Error::new(Code::SourceBridgeSourceInvalid);
    let object = value.as_object().ok_or_else(invalid)?;
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    if keys != ["cookie", "media_class", "name", "serial"] {
        return Err(invalid());
    }
    let cookie = decimal(&object["cookie"], 32).ok_or_else(invalid)? as u32;
    let serial = decimal(&object["serial"], 64).ok_or_else(invalid)?;
    let name = object["name"].as_str().ok_or_else(invalid)?;
    if name.is_empty() || name.contains('\0') || is_virtual_name(name) || object["media_class"].as_str() != Some("Audio/Source") {
        return Err(invalid());
    }
    Ok(Endpoint { cookie, serial, name: name.to_owned(), media_class: "Audio/Source".to_owned() })
}

/// One selectable input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub id: SourceId,
    pub label: String,
}

/// Every input that may be forwarded or converted: real, unambiguous, not virtual.
pub fn sources(graph: &[Value]) -> Vec<Source> {
    let mut result = Vec::new();
    for item in nodes(graph) {
        let Some(name) = node_name(item) else { continue };
        if prop_str(item, "media.class") != Some("Audio/Source") {
            continue;
        }
        let Ok(source) = select_source(graph, name) else { continue };
        let id = SourceId::from(&source);
        if parse_source(&id.to_json()).is_err() {
            continue;
        }
        let label = prop_str(item, "node.description").filter(|d| !d.is_empty()).unwrap_or(name);
        result.push(Source { id, label: label.to_owned() });
    }
    result
}

/// Device page names; a description shared by several inputs gets its node name.
pub fn microphone_names(sources: &[Source]) -> Vec<String> {
    sources.iter().map(|item| if sources.iter().filter(|other| other.label == item.label).count() == 1 { item.label.clone() } else { format!("{} ({})", item.label, item.id.name) }).collect()
}

/// Session-wide `default` metadata entries whose value names a node, by key.
fn default_names(graph: &[Value]) -> Vec<(String, String)> {
    let mut result = Vec::new();
    for item in graph {
        if kind(item) != Some(METADATA) || item.get("props").and_then(|p| p.get("metadata.name")).and_then(Value::as_str) != Some("default") {
            continue;
        }
        for entry in item.get("metadata").and_then(Value::as_array).into_iter().flatten() {
            if entry.get("subject").and_then(as_int) != Some(0) {
                continue;
            }
            let Some(key) = entry.get("key").and_then(Value::as_str) else { continue };
            let parsed;
            let value = match entry.get("value") {
                Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
                    Ok(value) => {
                        parsed = value;
                        &parsed
                    }
                    Err(_) => continue,
                },
                Some(value) => value,
                None => continue,
            };
            if let Some(name) = value.get("name").and_then(Value::as_str) {
                result.push((key.to_owned(), name.to_owned()));
            }
        }
    }
    result
}

fn default_for(entries: &[(String, String)], key: &str) -> Option<String> {
    // Later entries overwrite earlier ones, as in a Python dict.
    entries.iter().rev().find(|(k, _)| k == key).map(|(_, name)| name.clone())
}

/// The device page list on Linux: inputs, and the one to show as default.
///
/// PipeWire's default may be the managed virtual microphone itself, so the
/// configured default and then the first real input are the fallbacks.
pub fn microphone_devices(graph: &[Value]) -> (Vec<Device>, Option<Device>) {
    let found = sources(graph);
    let devices: Vec<Device> =
        found.iter().zip(microphone_names(&found)).enumerate().map(|(index, (item, name))| Device {
            index: index as i64, name, node_name: Some(item.id.name.clone()),
            object_serial: item.id.serial.parse().ok(),
            endpoint_id: Some(format!("{}:{}:{}", item.id.cookie, item.id.serial, item.id.name)),
            ..Device::default()
        }).collect();
    let defaults = default_names(graph);
    for key in ["default.audio.source", "default.configured.audio.source"] {
        let wanted = default_for(&defaults, key);
        if let Some(device) = devices.iter().find(|d| wanted.is_some() && d.node_name == wanted) {
            return (devices.clone(), Some(device.clone()));
        }
    }
    let first = devices.first().cloned();
    (devices, first)
}

/// Consent needs one effective default. A configured preference may be offline.
pub fn current_sink(graph: &[Value]) -> Option<String> {
    let mut defaults = default_names(graph).into_iter().filter(|(key, _)| key == "default.audio.sink");
    let (_, name) = defaults.next()?;
    (defaults.next().is_none() && !name.is_empty()).then_some(name)
}

/// The session's default sink name. For the monitor only: speech never uses a default.
pub fn default_output(graph: &[Value]) -> Result<String> {
    let defaults = default_names(graph);
    for key in ["default.audio.sink", "default.configured.audio.sink"] {
        if let Some(name) = default_for(&defaults, key).filter(|n| !n.is_empty()) {
            return Ok(name);
        }
    }
    Err(Error::new(Code::OutputMissing))
}

/// One output choice: the sink's node name and its description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputOption {
    pub id: String,
    pub label: String,
}

/// Every sink, by node name.
pub fn enumerate_outputs(graph: &[Value]) -> Result<Vec<OutputOption>> {
    outputs(graph).collect()
}

fn outputs(graph: &[Value]) -> impl Iterator<Item = Result<OutputOption>> {
    graph.iter().filter(|item| prop_str(item, "media.class") == Some("Audio/Sink")).map(|item| {
        let name = node_name(item).ok_or_else(|| Error::new(Code::PipewireUnavailable))?;
        let label = prop_str(item, "node.description").unwrap_or(name);
        Ok(OutputOption { id: name.to_owned(), label: label.to_owned() })
    })
}

/// Manual listening is limited to sinks we can identify as physical playback devices.
/// Reuse the output list, but never offer a managed route or guess the first sink.
pub fn speaker_devices(graph: &[Value]) -> (Vec<Device>, Option<Device>) {
    let outputs: Vec<_> = outputs(graph).flatten().collect();
    let mut devices = Vec::new();
    for output in &outputs {
        let Ok(item) = node(graph, &output.id) else { continue };
        if output.id.is_empty() || is_own_name(&output.id) || output.id.contains('\0') || output.id.len() > 512
            || prop(item, "vrct.asr.capture").is_some()
        {
            continue;
        }
        let bluetooth = prop_str(item, "device.api") == Some("bluez5");
        let endpoint = if bluetooth { bluetooth_monitor(graph, item, &output.id) } else { local_playback(graph, &output.id) };
        let Some(endpoint) = endpoint else { continue };
        // BlueZ node names can contain the device address. Use the serial to distinguish labels.
        let name = if output.label.is_empty() || output.label == crate::identity::NO_DEVICE || output.label == output.id {
            if bluetooth { format!("Bluetooth ({})", endpoint.serial) } else { output.id.clone() }
        } else if outputs.iter().filter(|other| other.label == output.label).count() > 1 {
            if bluetooth { format!("{} ({})", output.label, endpoint.serial) } else { format!("{} ({})", output.label, output.id) }
        } else {
            output.label.clone()
        };
        devices.push(Device {
            index: devices.len() as i64,
            name,
            host_api: Some(PIPEWIRE_MIC_HOST.to_owned()),
            node_name: Some(output.id.clone()),
            object_serial: Some(endpoint.serial),
            endpoint_id: Some(format!("{}:{}:{}", endpoint.cookie, endpoint.serial, endpoint.name)),
            is_loopback: Some(true),
            ..Device::default()
        });
    }
    // As in realtime capture, skip the managed mix when it is the session default.
    // A different virtual default must not send a meter to an unrelated physical sink.
    let default = default_output(graph).ok().and_then(|name| {
        let wanted = if is_own_name(&name) || node(graph, &name).is_ok_and(|item| props(item).is_some_and(has_route_marker)) {
            default_for(&default_names(graph), "default.configured.audio.sink")?
        } else {
            name
        };
        devices.iter().find(|d| d.node_name.as_ref() == Some(&wanted)).cloned()
    });
    (devices, default)
}

/// Rebuild the exact monitor selected in a device snapshot. A node name alone is insufficient.
pub fn speaker_endpoint(device: &Device) -> Option<Endpoint> {
    if device.is_loopback != Some(true) { return None; }
    node_endpoint(device)
}

/// Both sources and monitors are bound to one PipeWire server and node lifetime.
pub fn node_endpoint(device: &Device) -> Option<Endpoint> {
    let (cookie, rest) = device.endpoint_id.as_deref()?.split_once(':')?;
    let (serial, name) = rest.split_once(':')?;
    let serial = serial.parse().ok()?;
    if device.node_name.as_deref() != Some(name) || device.object_serial != Some(serial) {
        return None;
    }
    Some(Endpoint { cookie: cookie.parse().ok()?, serial, name: name.to_owned(), media_class: if device.is_loopback == Some(true) { "Audio/Sink" } else { "Audio/Source" }.into() })
}

fn routed_or_virtual(item: &Value) -> bool {
    prop(item, "node.virtual").is_some_and(|v| v != false)
        || prop(item, "node.loopback").is_some_and(|v| v != false)
        || prop(item, "node.link-group").is_some()
        || props(item).is_some_and(has_route_marker)
}

fn is_own_node(item: &Value) -> bool {
    node_name(item).is_some_and(|name| is_virtual_name(name) || is_own_name(name))
        || props(item).is_some_and(has_route_marker)
        || prop(item, "vrct.asr.capture").is_some()
}

fn is_hardware_source_identity(name: &str, item: &Value) -> bool {
    name.starts_with("alsa_input.")
        || name.starts_with("bluez_input.")
        || matches!(prop_str(item, "device.api"), Some("alsa" | "alsa:pcm" | "bluez5"))
}

/// Whether `item` shares a `node.link-group` with, or receives audio forward through
/// `PipeWire:Interface:Link` / `node.link-group` hops from, any of the app's own nodes.
fn reaches_from_own_node(graph: &[Value], item: &Value) -> bool {
    let mut tainted_groups: std::collections::HashSet<&str> = nodes(graph)
        .filter(|n| is_own_node(n))
        .filter_map(|n| prop_str(n, "node.link-group").filter(|g| !g.is_empty()))
        .collect();
    let Some(target_id) = item.get("id").and_then(as_int) else {
        return prop_str(item, "node.link-group").is_some_and(|g| tainted_groups.contains(g));
    };
    let mut tainted: std::collections::HashSet<u64> = nodes(graph)
        .filter(|n| is_own_node(n))
        .filter_map(|n| n.get("id").and_then(as_int))
        .collect();
    loop {
        let before = (tainted.len(), tainted_groups.len());
        for n in nodes(graph) {
            let id = n.get("id").and_then(as_int);
            let group = prop_str(n, "node.link-group").filter(|g| !g.is_empty());
            if let (Some(id), Some(group)) = (id, group) {
                if tainted.contains(&id) {
                    tainted_groups.insert(group);
                } else if tainted_groups.contains(group) {
                    tainted.insert(id);
                }
            }
        }
        for link in graph.iter().filter(|entry| kind(entry) == Some(LINK)) {
            let Some(info) = link.get("info") else { continue };
            let (Some(out_id), Some(in_id)) = (
                info.get("output-node-id").and_then(as_int),
                info.get("input-node-id").and_then(as_int),
            ) else {
                continue;
            };
            if tainted.contains(&out_id) {
                tainted.insert(in_id);
            }
        }
        if (tainted.len(), tainted_groups.len()) == before {
            break;
        }
    }
    tainted.contains(&target_id)
        || prop_str(item, "node.link-group").is_some_and(|g| tainted_groups.contains(g))
}

fn is_disallowed_source(graph: &[Value], name: &str, item: &Value) -> bool {
    if is_virtual_name(name) || is_own_name(name) || is_own_node(item) {
        return true;
    }
    if prop_str(item, "factory.name") == Some("support.null-audio-sink")
        || prop(item, "node.loopback").is_some_and(|v| v != false)
        || prop_str(item, "device.bus") == Some("virtual")
        || has_virtual_parent(graph, item)
    {
        return true;
    }
    if prop(item, "node.link-group").is_some_and(|v| v.as_str().is_none_or(str::is_empty)) {
        return true;
    }
    // Virtual/loopback nodes may never masquerade as ALSA or BlueZ hardware microphones.
    // Non-hardware PipeWire software sources (filter-chains, noise suppressors, private-graph
    // test loopbacks) remain selectable unless they carry ASTAROT's own audio.
    if is_hardware_source_identity(name, item) && routed_or_virtual(item) {
        return true;
    }
    reaches_from_own_node(graph, item)
}

fn has_virtual_parent(graph: &[Value], item: &Value) -> bool {
    let Some(id) = prop(item, "device.id").and_then(as_int) else {
        return false;
    };
    graph.iter().any(|obj| {
        obj.get("id").and_then(as_int) == Some(id)
            && kind(obj) == Some(DEVICE)
            && (routed_or_virtual(obj) || prop_str(obj, "device.bus") == Some("virtual"))
    })
}

/// PipeWire puts the bus on the Device. A bus copied to a node cannot stand
/// in for a missing parent, or override conflicting evidence on either side.
pub fn local_playback(graph: &[Value], name: &str) -> Option<Endpoint> {
    let item = node(graph, name).ok()?;
    if prop_str(item, "device.api") != Some("alsa")
        || prop_str(item, "factory.name") != Some("api.alsa.pcm.sink")
        || prop_str(item, "api.alsa.pcm.stream") != Some("playback")
    {
        return None;
    }
    let parent = playback_parent(graph, item)?;
    if !matches!(prop_str(parent, "device.api"), Some("alsa" | "alsa:pcm")) {
        return None;
    }
    let bus = prop_str(parent, "device.bus")?;
    let card = as_int(prop(parent, "api.alsa.card")?)?;
    if !matches!(bus, "pci" | "usb")
        || prop(item, "device.bus").is_some_and(|value| value != bus)
        || as_int(prop(item, "api.alsa.pcm.card")?)? != card
    {
        return None;
    }
    endpoint(graph, name, "Audio/Sink").ok()
}

fn playback_parent<'a>(graph: &'a [Value], item: &Value) -> Option<&'a Value> {
    if routed_or_virtual(item) {
        return None;
    }
    let id = u32::try_from(as_int(prop(item, "device.id")?)?).ok()?;
    let mut matches = graph.iter().filter(|obj| obj.get("id").and_then(as_int) == Some(u64::from(id)));
    let parent = matches.next()?;
    if matches.next().is_some() || kind(parent) != Some(DEVICE)
        || prop_str(parent, "media.class") != Some("Audio/Device")
        || routed_or_virtual(parent)
    {
        return None;
    }
    Some(parent)
}

/// Listening only. Sharing still requires local_playback, even for a connected headset.
fn bluetooth_monitor(graph: &[Value], item: &Value, name: &str) -> Option<Endpoint> {
    if prop_str(item, "factory.name") != Some("api.bluez5.a2dp.sink")
        || prop_str(item, "api.bluez5.profile") != Some("a2dp-sink")
        || prop(item, "device.bus").is_some_and(|bus| bus != "bluetooth")
    {
        return None;
    }
    let parent = playback_parent(graph, item)?;
    let address = prop_str(item, "api.bluez5.address")?;
    if prop_str(parent, "device.api") != Some("bluez5")
        || prop_str(parent, "device.bus") != Some("bluetooth")
        || prop_str(parent, "api.bluez5.connection") != Some("connected")
        || prop_str(parent, "api.bluez5.address") != Some(address)
        || address.len() != 17
        || !address.split(':').all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    let id = as_int(item.get("id")?)?;
    let monitor = graph.iter().any(|port| {
        kind(port) == Some(PORT)
            && prop(port, "node.id").and_then(as_int) == Some(id)
            && prop_str(port, "port.direction") == Some("out")
            && prop(port, "port.monitor") == Some(&Value::Bool(true))
    });
    if !monitor {
        return None;
    }
    endpoint(graph, name, "Audio/Sink").ok()
}

/// The mute state of one managed node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateState {
    /// (core cookie, node serial)
    pub identity: (u64, u64),
    pub muted: bool,
}

const REQUIRED: [(&str, &str); 4] = [(MANAGED_SOURCE, "Audio/Source"), (TTS_SINK, "Audio/Sink"), (VC_SINK, "Audio/Sink"), (MIX_SINK, "Audio/Sink")];

/// The managed source (or with `direct`, the VC input) and its mute, when the whole
/// managed route is present exactly once.
pub fn parse_managed(graph: &[Value], direct: bool) -> Result<GateState> {
    parse_managed_inner(graph, direct).ok_or_else(|| Error::new(Code::ManagedEndpointMissingOrInvalid))
}

fn parse_managed_inner(graph: &[Value], direct: bool) -> Option<GateState> {
    let mut cores = Vec::new();
    let mut found: Vec<(&str, &Value)> = Vec::new();
    for item in graph {
        let kind = item.get("type")?.as_str();
        if kind == Some(CORE) {
            cores.push(item.get("info")?.get("cookie")?);
            continue;
        }
        if kind != Some(NODE) {
            continue;
        }
        let item_props = item.get("info")?.get("props")?;
        let Some(name) = item_props.get("node.name").and_then(Value::as_str) else { continue };
        let Some(&(_, media)) = REQUIRED.iter().find(|(required, _)| *required == name) else { continue };
        if found.iter().any(|(seen, _)| *seen == name)
            || item_props.get("media.class").and_then(Value::as_str) != Some(media)
            || item_props.get(ROUTE_PROPERTY).and_then(Value::as_str) != Some("v1")
        {
            return None;
        }
        found.push((name, item.get("info")?));
    }
    if found.len() != REQUIRED.len() || cores.len() != 1 {
        return None;
    }
    let wanted = if direct { VC_SINK } else { MANAGED_SOURCE };
    let info = found.iter().find(|(name, _)| *name == wanted)?.1;
    let muted: Vec<&Value> = info.get("params")?.get("Props")?.as_array()?.iter().filter_map(|p| p.get("mute")).collect();
    let serial = as_int(info.get("props")?.get("object.serial")?)?;
    let cookie = as_int(cores[0])?;
    match muted.as_slice() {
        [Value::Bool(muted)] => Some(GateState { identity: (cookie, serial), muted: *muted }),
        _ => None,
    }
}

/// Whether the graph holds the whole managed route.
pub fn managed_ready(graph: &[Value]) -> bool {
    parse_managed(graph, false).is_ok() && parse_managed(graph, true).is_ok()
}

/// Check the bridge's two streams and their links; returns the playback endpoint.
///
/// Extra input or output links are refused, not just a missing pair. A stream
/// counts as the bridge's only when its client's server-authenticated PID is the
/// bridge process.
pub fn bridge_links(graph: &[Value], source: &Endpoint, sink: &Endpoint, tag: &str, pid: u32, muted: bool) -> Result<Endpoint> {
    if select_source(graph, &source.name)? != *source || vc_sink(graph)? != *sink {
        return Err(Error::new(Code::SourceBridgeEndpointChanged));
    }
    let mut streams = Vec::new();
    for (suffix, media) in [("capture", "Stream/Input/Audio"), ("playback", "Stream/Output/Audio")] {
        let name = bridge_stream(tag, suffix);
        let stream = endpoint(graph, &name, media)?;
        let item = node(graph, &name)?;
        let client_id = prop(item, "client.id");
        let clients: Vec<&Value> = graph.iter().filter(|c| kind(c) == Some(CLIENT) && c.get("id").is_some() && c.get("id") == client_id).collect();
        let owned = match clients.as_slice() {
            [client] => prop(client, "pipewire.sec.pid").and_then(as_int) == Some(u64::from(pid)),
            _ => false,
        };
        if prop_str(item, BRIDGE_PROPERTY) != Some("v1") || !owned {
            return Err(Error::new(Code::SourceBridgeStreamOwnerInvalid));
        }
        streams.push((item, stream));
    }
    let id = |item: &Value| item.get("id").cloned().unwrap_or(Value::Null);
    let (capture, playback) = (id(streams[0].0), id(streams[1].0));
    let expected = [(id(node(graph, &source.name)?), capture.clone()), (playback.clone(), id(node(graph, &sink.name)?))];
    let mut observed: Vec<(Value, Value)> = Vec::new();
    for item in graph.iter().filter(|item| kind(item) == Some(LINK)) {
        let info = item.get("info").ok_or_else(|| Error::new(Code::SourceBridgeLinksInvalid))?;
        let pair = (info.get("output-node-id").cloned().unwrap_or(Value::Null), info.get("input-node-id").cloned().unwrap_or(Value::Null));
        if pair.0 == capture || pair.1 == capture || pair.0 == playback || pair.1 == playback {
            let state = info.get("state").and_then(Value::as_str);
            if !expected.contains(&pair) || !matches!(state, Some("active" | "paused")) {
                return Err(Error::new(Code::SourceBridgeLinksInvalid));
            }
            if !observed.contains(&pair) {
                observed.push(pair);
            }
        }
    }
    if observed.len() != expected.len() {
        return Err(Error::new(Code::SourceBridgeLinksMissing));
    }
    let values: Vec<&Value> =
        streams[1].0.get("info").and_then(|i| i.get("params")).and_then(|p| p.get("Props")).and_then(Value::as_array).into_iter().flatten().filter_map(|p| p.get("mute")).collect();
    if values.len() != 1 || values[0] != &Value::Bool(muted) {
        return Err(Error::new(Code::SourceBridgeMuteUnconfirmed));
    }
    Ok(streams.remove(1).1)
}

/// One PipeWire application playback stream (`Stream/Output/Audio`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppStream {
    pub endpoint: Endpoint,
    pub executable: String,
    pub label: String,
    pub pid: Option<u32>,
    pub running: bool,
}

fn core_cookie(graph: &[Value]) -> Option<u32> {
    let cores: Vec<&Value> = graph
        .iter()
        .filter(|item| kind(item) == Some(CORE))
        .filter_map(|item| item.get("info")?.get("cookie"))
        .collect();
    match cores.as_slice() {
        [cookie] => as_int(cookie).filter(|&c| c <= u64::from(u32::MAX)).map(|c| c as u32),
        _ => None,
    }
}

fn client_pid(graph: &[Value], item: &Value) -> Option<u32> {
    let direct = prop(item, "application.process.id")
        .and_then(as_int)
        .and_then(|v| u32::try_from(v).ok());
    if direct.is_some() {
        return direct;
    }
    let client_id = prop(item, "client.id")?;
    let client = graph
        .iter()
        .find(|c| kind(c) == Some(CLIENT) && c.get("id") == Some(client_id))?;
    prop(client, "pipewire.sec.pid")
        .and_then(as_int)
        .and_then(|v| u32::try_from(v).ok())
}

/// Lists non-ASTAROT application playback streams (`Stream/Output/Audio`) in a PipeWire graph.
pub fn app_streams(graph: &[Value], own_pid: u32) -> Vec<AppStream> {
    let Some(cookie) = core_cookie(graph) else {
        return Vec::new();
    };
    let mut streams = Vec::new();
    for item in nodes(graph) {
        let Some(item_props) = props(item) else { continue };
        if item_props.get("media.class").and_then(Value::as_str) != Some("Stream/Output/Audio") {
            continue;
        }
        let Some(name) = item_props.get("node.name").and_then(Value::as_str) else { continue };
        if is_own_name(name) || has_route_marker(item_props) {
            continue;
        }
        let pid = client_pid(graph, item);
        if pid.is_some_and(|p| p == own_pid) {
            continue;
        }
        let Some(serial) = item_props.get("object.serial").and_then(as_int) else { continue };
        let raw_exec = item_props
            .get("application.process.binary")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| item_props.get("application.name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
            .unwrap_or(name);
        let Some(executable) = crate::app_capture::normalize_executable(raw_exec) else { continue };
        let label = item_props
            .get("application.name")
            .and_then(Value::as_str)
            .and_then(crate::app_capture::sanitize_label)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| executable.clone());
        let running = item
            .get("info")
            .and_then(|info| info.get("state"))
            .and_then(Value::as_str)
            == Some("running");
        streams.push(AppStream {
            endpoint: Endpoint {
                cookie,
                serial,
                name: name.to_owned(),
                media_class: "Stream/Output/Audio".to_owned(),
            },
            executable,
            label,
            pid,
            running,
        });
    }
    streams
}

/// Deduplicated applications currently producing PipeWire playback streams.
pub fn running_audio_apps(graph: &[Value], own_pid: u32) -> Vec<crate::app_capture::RunningAudioApp> {
    let raw = app_streams(graph, own_pid)
        .into_iter()
        .map(|stream| crate::app_capture::RunningAudioApp {
            executable: stream.executable,
            label: stream.label,
            active_streams: 1,
        })
        .collect();
    crate::app_capture::deduplicate_apps(raw, false)
}

/// Selects the best PipeWire playback stream matching `executable`, preferring an actively
/// `running` stream and breaking ties by lowest `object.serial`.
pub fn select_app_stream(graph: &[Value], executable: &str, own_pid: u32) -> Option<AppStream> {
    let mut matches: Vec<AppStream> = app_streams(graph, own_pid)
        .into_iter()
        .filter(|stream| crate::app_capture::matches_executable(executable, &stream.executable, false))
        .collect();
    matches.sort_by_key(|stream| (!stream.running, stream.endpoint.serial));
    matches.into_iter().next()
}

#[cfg(test)]
mod tests;
