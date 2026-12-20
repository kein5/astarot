//! Which row a saved device choice means, and what to open when it means none.
//!
//! Port of the selection rules of [`src-python/controller.py`] (`_selectedAudioDevice`,
//! `_audioTarget` and the host lookup of `_publishAudioDeviceLocked`), plus the move of
//! choices saved under Windows hosts that are no longer listed (see [`migrate_mic`]).
//! The functions are pure: the caller passes the snapshot and the saved values.
//!
//! [`src-python/controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

use crate::identity::{capture_key, device_id, resolve_device, Device, NO_HOST};
use crate::naming::same_output;
use crate::snapshot::DeviceSnapshot;

/// A microphone or the speaker loopback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Mic,
    Speaker,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Mic => "mic",
            Source::Speaker => "speaker",
        }
    }
}

/// What the settings hold for one source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    /// `SELECTED_MIC_HOST`; ignored for the speaker.
    pub host: String,
    /// `SELECTED_MIC_DEVICE` or `SELECTED_SPEAKER_DEVICE`.
    pub name: String,
    /// `SELECTED_MIC_DEVICE_ID` or `SELECTED_SPEAKER_DEVICE_ID`.
    pub id: String,
    /// `AUTO_MIC_SELECT` or `AUTO_SPEAKER_SELECT`.
    pub auto: bool,
}

/// Every row of a source, with the host a microphone row is listed under.
pub fn rows(snapshot: &DeviceSnapshot, source: Source) -> Vec<(Option<&str>, &Device)> {
    match source {
        Source::Mic => snapshot.mic_devices.iter().flat_map(|(host, devices)| devices.iter().map(move |d| (Some(host.as_str()), d))).collect(),
        Source::Speaker => snapshot.speaker_devices.iter().map(|d| (None, d)).collect(),
    }
}

/// The rows the choice is made among: the microphones of the saved host, or every speaker.
pub fn candidates(snapshot: &DeviceSnapshot, source: Source, host: &str) -> Vec<Device> {
    rows(snapshot, source).into_iter().filter(|(h, _)| source == Source::Speaker || *h == Some(host)).map(|(_, d)| d.clone()).collect()
}

/// Extracts the stable PipeWire `node.name` from either the canonical stable ID
/// (`pipewire:<node.name>`) or an ephemeral 0.10.0-beta.1 ID
/// (`<source>:PipeWire:<cookie>:<serial>:<node.name>`).
pub fn pipewire_node_name(source: Source, id: &str) -> Option<&str> {
    if let Some(node) = id.strip_prefix("pipewire:") {
        return (!node.is_empty()).then_some(node);
    }
    let prefix = match source {
        Source::Mic => "mic:PipeWire:",
        Source::Speaker => "speaker:PipeWire:",
    };
    let rest = id.strip_prefix(prefix)?;
    let (cookie, rest) = rest.split_once(':')?;
    let (serial, node) = rest.split_once(':')?;
    cookie.parse::<u32>().ok()?;
    serial.parse::<u64>().ok()?;
    (!node.is_empty()).then_some(node)
}

/// Canonical persistent PipeWire ID (`pipewire:<node.name>`) for `id`, if `id` is a
/// PipeWire identity (stable or ephemeral) for `source`.
pub fn stable_pipewire_id(source: Source, id: &str) -> Option<String> {
    pipewire_node_name(source, id).map(|node| format!("pipewire:{node}"))
}

/// Whether two device IDs refer to the same persistent selection for `source`.
pub fn same_device_id(source: Source, a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    match (pipewire_node_name(source, a), pipewire_node_name(source, b)) {
        (Some(na), Some(nb)) => na == nb,
        _ => false,
    }
}

impl Saved {
    /// Retain a disconnected manual monitor until the user picks another or enables Auto.
    pub fn pinned_monitor(&self) -> bool {
        !self.auto && pipewire_node_name(Source::Speaker, &self.id).is_some()
    }
}

/// The row the saved choice names, if exactly one does (`_selectedAudioDevice`).
pub fn selected(snapshot: &DeviceSnapshot, source: Source, saved: &Saved) -> Option<Device> {
    let devices = candidates(snapshot, source, &saved.host);
    let canonical = stable_pipewire_id(source, &saved.id);
    let lookup = canonical.as_deref().unwrap_or(saved.id.as_str());
    resolve_device(&devices, lookup, Some(&saved.name))
        .filter(|row| source != Source::Speaker || row.node_name.is_none() || !saved.id.is_empty())
        .cloned()
}

/// What to open (`_audioTarget`): the saved choice unless Auto Select follows the OS
/// default, then the default, then the first row. A manual microphone never falls back. `None` also when
/// an old name-only choice matches two rows and Auto Select is off (no guessing which).
pub fn target(snapshot: &DeviceSnapshot, source: Source, saved: &Saved, follow_default: bool) -> Option<Device> {
    if let Some(chosen) = selected(snapshot, source, saved).filter(|_| !(saved.auto && follow_default)) {
        return Some(chosen);
    }
    if source == Source::Mic && !saved.auto {
        return None;
    }
    if source == Source::Speaker {
        if saved.pinned_monitor() {
            return None;
        }
        if snapshot.speaker_devices.iter().any(|d| d.node_name.is_some()) {
            return (!snapshot.default_speaker_device.is_no_device()).then(|| snapshot.default_speaker_device.clone());
        }
    }
    let available: Vec<Device> = rows(snapshot, source).into_iter().map(|(_, d)| d).filter(|d| !d.is_no_device()).cloned().collect();
    if !saved.auto && saved.id.is_empty() && available.iter().filter(|d| d.name == saved.name).count() > 1 {
        return None;
    }
    let default = match source {
        Source::Mic => &snapshot.default_mic_device.device,
        Source::Speaker => &snapshot.default_speaker_device,
    };
    resolve_device(&available, device_id(Some(default)), Some(&default.name)).cloned().or_else(|| available.first().cloned())
}

/// The host a microphone row is listed under (`NoHost` for none).
pub fn host_of(snapshot: &DeviceSnapshot, device: Option<&Device>) -> String {
    let Some(device) = device else { return NO_HOST.to_owned() };
    let key = capture_key(Some(device));
    rows(snapshot, Source::Mic).into_iter().find(|(_, row)| capture_key(Some(row)) == key).and_then(|(host, _)| host.map(str::to_owned)).unwrap_or_else(|| NO_HOST.to_owned())
}

/// Whether an empty choice must keep the saved name: no identity was saved and two rows
/// carry the name, so it is not known which one was meant.
pub fn ambiguous(snapshot: &DeviceSnapshot, source: Source, device: Option<&Device>, saved: &Saved) -> bool {
    device.is_none() && saved.id.is_empty() && rows(snapshot, source).into_iter().filter(|(_, d)| d.name == saved.name).count() > 1
}

/// The native endpoint inside an identity `<source>:<host>:<native>`.
fn native_part<'a>(id: &'a str, source: Source, host: &str) -> Option<&'a str> {
    let rest = id.strip_prefix(source.as_str())?.strip_prefix(':')?;
    if let Some(native) = rest.strip_prefix(host).and_then(|r| r.strip_prefix(':')) {
        return Some(native).filter(|n| !n.is_empty());
    }
    rest.split_once(':').map(|(_, native)| native).filter(|n| !n.is_empty())
}

/// A microphone choice saved under a host that is not listed any more.
///
/// The Python backend listed every microphone under each PortAudio host (MME,
/// DirectSound, WASAPI, WDM-KS); this crate lists WASAPI only. A choice saved under
/// another host is moved to the one row that is the same device: the row with the same
/// native endpoint ID, or, when the saved identity carried none (a slot identity or no
/// identity), the one row with the same name (MME cuts names at 31 characters).
/// `None` when the saved host is listed, nothing is listed, or no single row matches.
pub fn migrate_mic(snapshot: &DeviceSnapshot, saved: &Saved) -> Option<(String, Device)> {
    if let Some(canonical) = stable_pipewire_id(Source::Mic, &saved.id).filter(|id| id != &saved.id) {
        let devices = snapshot.mics(&saved.host)?;
        return resolve_device(devices, &canonical, None).map(|device| (saved.host.clone(), device.clone()));
    }
    if saved.host.is_empty() || saved.host == NO_HOST || snapshot.mics(&saved.host).is_some() {
        return None;
    }
    let all: Vec<(Option<&str>, &Device)> = rows(snapshot, Source::Mic).into_iter().filter(|(_, d)| !d.is_no_device()).collect();
    if all.is_empty() {
        return None;
    }
    let matches: Vec<&(Option<&str>, &Device)> = match native_part(&saved.id, Source::Mic, &saved.host) {
        Some(native) => all.iter().filter(|(_, d)| d.endpoint_id.as_deref() == Some(native)).collect(),
        None if saved.id.is_empty() || saved.id.starts_with("pa:") => {
            if saved.name.is_empty() || saved.name == crate::identity::NO_DEVICE {
                return None;
            }
            all.iter().filter(|(_, d)| same_output(&saved.name, &d.name)).collect()
        }
        None => return None,
    };
    match matches.as_slice() {
        [(Some(host), device)] => Some(((*host).to_owned(), (*device).clone())),
        _ => None,
    }
}

/// A speaker identity saved under another host label (`speaker:<host>:<native>`) or a
/// 0.10.0-beta.1 ephemeral PipeWire ID that does not match as it is: the one row that
/// matches the same device.
pub fn migrate_speaker(snapshot: &DeviceSnapshot, saved: &Saved) -> Option<Device> {
    if saved.id.is_empty() || resolve_device(&snapshot.speaker_devices, &saved.id, None).is_some() {
        return None;
    }
    if let Some(canonical) = stable_pipewire_id(Source::Speaker, &saved.id).filter(|id| id != &saved.id) {
        return resolve_device(&snapshot.speaker_devices, &canonical, None).cloned();
    }
    let native = native_part(&saved.id, Source::Speaker, "")?;
    let matches: Vec<&Device> = snapshot.speaker_devices.iter().filter(|d| d.endpoint_id.as_deref() == Some(native)).collect();
    (matches.len() == 1).then(|| matches[0].clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::{DefaultMic, Host};

    fn row(name: &str, host: &str, source: &str, native: &str) -> Device {
        Device { name: name.into(), index: 0, endpoint_id: Some(native.into()), id: Some(format!("{source}:{host}:{native}")), ..Device::default() }
    }

    fn snapshot() -> DeviceSnapshot {
        let mics = vec![row("Mic A", "Windows WASAPI", "mic", "{a}"), row("CABLE Output (VB-Audio Virtual Cable)", "Windows WASAPI", "mic", "{c}")];
        let speakers = vec![row("Speakers [Loopback]", "2", "speaker", "{s}")];
        DeviceSnapshot {
            default_mic_device: DefaultMic { host: Host { index: 2, name: "Windows WASAPI".into() }, device: mics[1].clone() },
            mic_devices: vec![("Windows WASAPI".into(), mics)],
            default_speaker_device: speakers[0].clone(),
            speaker_devices: speakers,
        }
    }

    fn saved(host: &str, name: &str, id: &str, auto: bool) -> Saved {
        Saved { host: host.into(), name: name.into(), id: id.into(), auto }
    }

    #[test]
    fn the_saved_choice_wins_unless_auto_select_follows_the_default() {
        let s = snapshot();
        let choice = saved("Windows WASAPI", "Mic A", "mic:Windows WASAPI:{a}", false);
        assert_eq!(target(&s, Source::Mic, &choice, true).unwrap().name, "Mic A");
        let auto = Saved { auto: true, ..choice.clone() };
        assert_eq!(target(&s, Source::Mic, &auto, true).unwrap().name, "CABLE Output (VB-Audio Virtual Cable)");
        assert_eq!(target(&s, Source::Mic, &auto, false).unwrap().name, "Mic A");
        let gone = saved("Windows WASAPI", "Gone", "mic:Windows WASAPI:{gone}", false);
        assert_eq!(target(&s, Source::Mic, &gone, true), None);
        assert_eq!(target(&s, Source::Mic, &gone, false), None);
        assert_eq!(target(&s, Source::Mic, &Saved { auto: true, ..gone }, true).unwrap().name, "CABLE Output (VB-Audio Virtual Cable)");
    }

    #[test]
    fn mme_choices_move_to_the_same_wasapi_device() {
        let s = snapshot();
        let by_id = migrate_mic(&s, &saved("MME", "Mic A", "mic:MME:{a}", false)).unwrap();
        assert_eq!((by_id.0.as_str(), by_id.1.name.as_str()), ("Windows WASAPI", "Mic A"));
        let cut: String = "CABLE Output (VB-Audio Virtual Cable)".chars().take(31).collect();
        let by_name = migrate_mic(&s, &saved("MME", &cut, "", false)).unwrap();
        assert_eq!(by_name.1.id.as_deref(), Some("mic:Windows WASAPI:{c}"));
        let slot = migrate_mic(&s, &saved("Windows DirectSound", "Mic A", "pa:x:0:mic:Windows DirectSound:3", false)).unwrap();
        assert_eq!(slot.1.name, "Mic A");
        assert_eq!(migrate_mic(&s, &saved("MME", "Mic A", "mic:MME:{other}", false)), None, "a native ID that is gone is not guessed by name");
        assert_eq!(migrate_mic(&s, &saved("Windows WASAPI", "Mic A", "", false)), None, "a listed host is not moved");
        assert_eq!(migrate_mic(&s, &saved("NoHost", "NoDevice", "", false)), None);
    }

    #[test]
    fn speaker_ids_under_another_host_label_move_by_native_id() {
        let s = snapshot();
        assert_eq!(migrate_speaker(&s, &saved("", "Speakers [Loopback]", "speaker:2:{s}", true)), None, "already matches");
        assert_eq!(migrate_speaker(&s, &saved("", "Speakers [Loopback]", "speaker:11:{s}", true)).unwrap().id.as_deref(), Some("speaker:2:{s}"));
        assert_eq!(migrate_speaker(&s, &saved("", "Speakers [Loopback]", "speaker:11:{x}", true)), None);
    }

    #[test]
    fn an_ambiguous_old_name_is_not_guessed() {
        let mut s = snapshot();
        s.mic_devices[0].1.push(row("Mic A", "Windows WASAPI", "mic", "{a2}"));
        let old = saved("Windows WASAPI", "Mic A", "", false);
        assert_eq!(target(&s, Source::Mic, &old, true), None);
        assert!(ambiguous(&s, Source::Mic, None, &old));
        assert_eq!(host_of(&s, Some(&s.mic_devices[0].1[1])), "Windows WASAPI");
        assert_eq!(host_of(&s, None), "NoHost");
    }

    #[test]
    fn pipewire_two_layer_selection_and_legacy_formats() {
        let mic_node = "alsa_input.usb-Kingston_HyperX_SoloCast-00.analog-stereo";
        let spk_node = "bluez_output.E4_DC_43_13_CA_B0.1";
        let mic = Device {
            name: "HyperX SoloCast Analog Stereo".into(),
            node_name: Some(mic_node.into()),
            object_serial: Some(478),
            endpoint_id: Some(format!("3648287801:478:{mic_node}")),
            id: Some(format!("pipewire:{mic_node}")),
            ..Device::default()
        };
        let other_mic = Device {
            name: "HyperX SoloCast Analog Stereo".into(),
            node_name: Some("alsa_input.other".into()),
            object_serial: Some(900),
            endpoint_id: Some("3648287801:900:alsa_input.other".into()),
            id: Some("pipewire:alsa_input.other".into()),
            ..Device::default()
        };
        let spk = Device {
            name: "HUAWEI FreeBuds Neo".into(),
            host_api: Some("PipeWire".into()),
            node_name: Some(spk_node.into()),
            object_serial: Some(512),
            endpoint_id: Some(format!("9999999:512:{spk_node}")),
            id: Some(format!("pipewire:{spk_node}")),
            is_loopback: Some(true),
            ..Device::default()
        };
        let snap = DeviceSnapshot {
            mic_devices: vec![("PipeWire".into(), vec![mic.clone(), other_mic.clone()])],
            default_mic_device: DefaultMic { host: Host { index: 0, name: "PipeWire".into() }, device: other_mic.clone() },
            speaker_devices: vec![spk.clone()],
            default_speaker_device: spk.clone(),
        };

        // 0.9.x stable format and 0.10.0-beta.1 ephemeral format both resolve to the current node.
        for id in [format!("pipewire:{mic_node}"), format!("mic:PipeWire:3648287801:70:{mic_node}")] {
            let choice = saved("PipeWire", "HyperX SoloCast Analog Stereo", &id, false);
            assert_eq!(selected(&snap, Source::Mic, &choice), Some(mic.clone()), "{id}");
            assert_eq!(target(&snap, Source::Mic, &choice, true), Some(mic.clone()), "{id}");
        }
        for id in [format!("pipewire:{spk_node}"), format!("speaker:PipeWire:3648287801:447:{spk_node}")] {
            let choice = saved("", "HUAWEI FreeBuds Neo", &id, false);
            assert!(choice.pinned_monitor(), "{id}");
            assert_eq!(selected(&snap, Source::Speaker, &choice), Some(spk.clone()), "{id}");
            assert_eq!(target(&snap, Source::Speaker, &choice, true), Some(spk.clone()), "{id}");
        }

        // Cross-source ephemeral IDs never match.
        assert_eq!(
            selected(&snap, Source::Speaker, &saved("", "HUAWEI FreeBuds Neo", &format!("mic:PipeWire:3648287801:447:{spk_node}"), false)),
            None
        );
        assert_eq!(
            selected(&snap, Source::Mic, &saved("PipeWire", "HyperX SoloCast Analog Stereo", &format!("speaker:PipeWire:3648287801:70:{mic_node}"), false)),
            None
        );

        // Missing manual mic or speaker never falls back to default or same display name.
        for id in ["pipewire:alsa_input.gone", "mic:PipeWire:3648287801:70:alsa_input.gone"] {
            let gone = saved("PipeWire", "HyperX SoloCast Analog Stereo", id, false);
            assert_eq!(selected(&snap, Source::Mic, &gone), None, "{id}");
            assert_eq!(target(&snap, Source::Mic, &gone, true), None, "{id}");
            assert_eq!(migrate_mic(&snap, &gone), None, "{id}");
        }
        for id in ["pipewire:bluez_output.gone", "speaker:PipeWire:3648287801:447:bluez_output.gone"] {
            let gone = saved("", "HUAWEI FreeBuds Neo", id, false);
            assert!(gone.pinned_monitor(), "{id}");
            assert_eq!(selected(&snap, Source::Speaker, &gone), None, "{id}");
            assert_eq!(target(&snap, Source::Speaker, &gone, true), None, "{id}");
            assert_eq!(migrate_speaker(&snap, &gone), None, "{id}");
        }

        // Duplicate stable IDs in a snapshot are ambiguous and never resolved.
        let mut dup = snap.clone();
        dup.mic_devices[0].1.push(mic.clone());
        assert_eq!(selected(&dup, Source::Mic, &saved("PipeWire", "HyperX SoloCast Analog Stereo", &format!("pipewire:{mic_node}"), false)), None);
        dup.speaker_devices.push(spk.clone());
        assert_eq!(selected(&dup, Source::Speaker, &saved("", "HUAWEI FreeBuds Neo", &format!("pipewire:{spk_node}"), false)), None);
    }
}
