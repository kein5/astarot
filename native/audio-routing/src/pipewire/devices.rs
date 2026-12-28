//! The device lists of the device manager on Linux.
//!
//! Microphones and physical speaker monitors come from the same graph snapshot.

use std::sync::Arc;

use crate::graph::{microphone_devices, PIPEWIRE_MIC_HOST};
use crate::manager::{DeviceBackend, Topology};
use crate::snapshot::{DefaultMic, Host, RawLists};
use crate::tracker::{Flow, MeterFactory, MeterSource};

pub struct PipeWireBackend;

struct NoMeters;

impl MeterFactory for NoMeters {
    fn available(&self) -> bool {
        false
    }
    fn open(&self, _: Flow) -> Option<Box<dyn MeterSource>> {
        None
    }
}

impl DeviceBackend for PipeWireBackend {
    fn enumerate(&self) -> RawLists {
        // An unreadable graph lists nothing, as a missing pw-dump did.
        let Ok(graph) = crate::pipewire::read_graph_data(true, None) else { return RawLists::none() };
        let mut lists = match microphone_devices(&graph) {
            (devices, Some(default)) if !devices.is_empty() => RawLists {
                mic_devices: vec![(PIPEWIRE_MIC_HOST.to_owned(), devices)],
                default_mic_device: DefaultMic { host: Host { index: 0, name: PIPEWIRE_MIC_HOST.to_owned() }, device: default },
                ..RawLists::none()
            },
            _ => RawLists::none(),
        };
        let (speakers, default) = crate::graph::speaker_devices(&graph);
        lists.speaker_devices = speakers;
        if let Some(default) = default {
            lists.default_speaker_device = default;
        }
        lists
    }

    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn std::any::Any>> {
        None
    }

    fn meters(&self) -> Arc<dyn MeterFactory> {
        Arc::new(NoMeters)
    }
}
