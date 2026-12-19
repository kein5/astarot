//! Monitor selection on an isolated server. Null sinks stand in for the two
//! playback streams only. They must never appear in the physical device list.
#![cfg(all(target_os = "linux", feature = "pipewire"))]

mod private_graph;

use astarot_audio_routing::graph;
use astarot_audio_routing::pipewire::{capture::PipeWireCapture, read_graph_data};
use astarot_audio_routing::windows_route::{Capture, CaptureCallbacks};
use private_graph::{PrivateGraph, tone_to, wait};
use std::sync::{Arc, Mutex, atomic::Ordering};

#[test]
#[ignore = "starts a private PipeWire and WirePlumber with two synthetic outputs"]
fn only_the_selected_sink_is_heard() {
    let _graph = PrivateGraph::start("spktest");
    for name in ["test.usb", "test.other"] {
        let args = format!("{{ factory.name=support.null-audio-sink node.name={name} media.class=Audio/Sink audio.position=[ FL FR ] object.linger=true }}");
        assert!(std::process::Command::new("pw-cli").args(["create-node", "adapter", &args]).status().unwrap().success());
    }
    wait("both test sinks", || {
        let data = private_graph::dump();
        ["test.usb", "test.other"].iter().all(|name| graph::endpoint(&data, name, "Audio/Sink").is_ok())
    });
    let data = read_graph_data(true, None).unwrap();
    assert!(graph::speaker_devices(&data).0.is_empty());
    let usb = graph::endpoint(&data, "test.usb", "Audio/Sink").unwrap();
    let other = graph::endpoint(&data, "test.other", "Audio/Sink").unwrap();
    let tones = [tone_to(&usb, 440.0), tone_to(&other, 880.0)];
    let samples = Arc::new(Mutex::new(Vec::new()));
    let feeding = samples.clone();
    let mut capture = PipeWireCapture::new(usb, "test.monitor", CaptureCallbacks {
        on_audio: Box::new(move |bytes| {
            let mut buffer = feeding.lock().unwrap();
            if buffer.len() < 96000 {
                buffer.extend(bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)));
            }
            true
        }),
        on_error: Box::new(|code| eprintln!("capture error {code}")),
    });
    capture.start().unwrap();
    wait("two seconds of samples", || samples.lock().unwrap().len() >= 96000);
    capture.stop();
    for tone in tones {
        tone.store(true, Ordering::SeqCst);
    }
    let buffer = samples.lock().unwrap();
    let amplitude = |hz: f64| {
        let (mut x, mut y) = (0.0, 0.0);
        for (i, &sample) in buffer[48000..96000].iter().enumerate() {
            let angle = std::f64::consts::TAU * hz * i as f64 / 48000.0;
            x += angle.cos() * f64::from(sample);
            y += angle.sin() * f64::from(sample);
        }
        x.hypot(y) / 24000.0
    };
    assert!(amplitude(440.0) > 400.0, "the selected output must be audible");
    assert!(amplitude(880.0) < 40.0, "the other output must be absent");
}
