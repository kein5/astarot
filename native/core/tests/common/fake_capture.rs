//! Shared in-memory capture from `astarot-test-fakes`, with the core's `TranscriptionCapture`
//! factory helper.

use std::ops::Deref;
use std::sync::Arc;

use astarot_transcription::capture::CapturePlatform;

#[allow(unused_imports)]
pub use astarot_test_fakes::transcription_capture::{Sound, quiet, speech};

#[derive(Clone, Default)]
pub struct FakeCapture(astarot_test_fakes::transcription_capture::FakeCapture);

impl FakeCapture {
    pub fn new() -> Self {
        Self(astarot_test_fakes::transcription_capture::FakeCapture::new())
    }

    /// The services' factory.
    pub fn factory(&self) -> astarot_core::controller::TranscriptionCapture {
        let fake = self.0.clone();
        Arc::new(move |_| Arc::new(fake.clone()) as Arc<dyn CapturePlatform>)
    }
}

impl Deref for FakeCapture {
    type Target = astarot_test_fakes::transcription_capture::FakeCapture;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Apply a microphone level trigger wired to a fixed phrase and the test chatbox.
pub fn apply_mic_level_workflow(ui: &super::Ui) {
    use astarot_core::controller::messages::plan::{
        free_graph::{PHRASE_SOURCE_KIND, TRIGGER_AUDIO_LEVEL_KIND}, node_values::NodeValue,
    };
    let core = ui.backend.core();
    let mut project = core.default_project().duplicate("Level".into());
    let graph = &mut project.graph;
    let trigger = graph.add_node(TRIGGER_AUDIO_LEVEL_KIND, [200, 200]).unwrap();
    let level = graph.nodes.iter_mut().find(|n| n.id == trigger).unwrap();
    assert!(level.set_own(&NodeValue::AudioThresholdDb(-40)));
    assert!(level.set_own(&NodeValue::AudioCooldownMs(5000)));
    let phrase = graph.add_node(PHRASE_SOURCE_KIND, [400, 200]).unwrap();
    graph.nodes.iter_mut().find(|n| n.id == phrase).unwrap().set_own(&NodeValue::PhraseText("level".into()));
    graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap().confirm_consent();
    graph.set_node_enabled("out.chatbox", true).unwrap();
    graph.connect_ports("in.mic", "audio", &trigger, "audio").unwrap();
    graph.connect_ports(&trigger, "event", &phrase, "event").unwrap();
    graph.connect_ports(&phrase, "text", "out.chatbox", "text").unwrap();
    project.sync_runtime_from_graph();
    let saved = core.save_project(project).unwrap();
    assert!(core.select_project(saved, core.revoke_delivery()));
}
