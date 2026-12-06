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
