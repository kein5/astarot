//! Linux capture for realtime recognition (decision 2 of #733): one PipeWire node through the
//! capture stream of `astarot-audio-routing` (`pipewire::capture::PipeWireCapture`), the same
//! capture the voice conversion uses. Python started the `vrct-asr-capture` helper for it
//! ([`capture_pipewire.py`]); the checks of the endpoint before it starts are that helper's, and
//! so are the failure codes (`asr_capture_*`).
//!
//! Without the `pipewire` feature nothing is listed and nothing opens.
//!
//! [`capture_pipewire.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_pipewire.py

use crate::capture::{Capture, CaptureError, Code, OnAudio, OnError, RunningAudioApp, Source, SpeakerApp, media_class};
use crate::endpoint_choice;
use astarot_audio_routing::graph::Endpoint;

#[cfg(feature = "pipewire")]
fn read_graph() -> Result<std::sync::Arc<astarot_audio_routing::graph::Graph>, Code> {
    astarot_audio_routing::pipewire::read_graph_data(true, None).map_err(|_| Code::RealtimeGraphUnavailable)
}

#[cfg(not(feature = "pipewire"))]
fn read_graph() -> Result<std::sync::Arc<astarot_audio_routing::graph::Graph>, Code> {
    Err(Code::RealtimeGraphUnavailable)
}

/// `enumerate_endpoints`: explicit microphone sources or speaker sinks.
pub fn endpoints(source: Source) -> Result<Vec<(Endpoint, String)>, CaptureError> {
    let graph = read_graph()?;
    let mut rows = Vec::new();
    for item in astarot_audio_routing::graph::nodes(&graph) {
        let Some(name) = astarot_audio_routing::graph::node_name(item) else { continue };
        let Ok(endpoint) = endpoint_choice::select(&graph, name, source) else { continue };
        let label = astarot_audio_routing::graph::props(item)
            .and_then(|p| p.get("node.description"))
            .and_then(|v| v.as_str())
            .filter(|l| !l.is_empty())
            .unwrap_or(name)
            .to_string();
        rows.push((endpoint, label));
    }
    Ok(rows)
}

/// `default_endpoint`: the session's default, or its configured one when the default is VRCT's
/// (the choice is [`endpoint_choice::default_endpoint`]).
pub fn default_endpoint(source: Source) -> Result<Endpoint, CaptureError> {
    let graph = read_graph().map_err(|_| Code::RealtimeDefaultEndpointMissing)?;
    endpoint_choice::default_endpoint(&graph, source)
}

/// Opens `endpoint` for `source` once the graph confirms it is still the node it was chosen as,
/// and waits for its first audio ([`crate::capture::start_until_audio`]). A microphone is read
/// from its source node, a speaker from its sink's monitor.
pub fn open(endpoint: &Endpoint, source: Source, on_audio: OnAudio, on_error: OnError) -> Result<Box<dyn Capture>, CaptureError> {
    if endpoint.media_class != media_class(source) || endpoint_choice::refused_name(&endpoint.name) {
        return Err(Code::AsrCaptureEndpointInvalid.into());
    }
    let graph = read_graph().map_err(|_| Code::AsrCaptureEndpointChanged)?;
    if endpoint_choice::select(&graph, &endpoint.name, source).ok().as_ref() != Some(endpoint) {
        return Err(Code::AsrCaptureEndpointChanged.into());
    }
    #[cfg(feature = "pipewire")]
    {
        // The stream's name is one `endpoint_choice` never offers as an endpoint.
        let (endpoint, name) = (endpoint.clone(), astarot_audio_routing::graph::asr_capture_stream(source.as_str()));
        crate::capture::start_until_audio(
            move |callbacks| Box::new(astarot_audio_routing::pipewire::capture::PipeWireCapture::new(endpoint, &name, callbacks)),
            on_audio,
            on_error,
            crate::capture::FIRST_AUDIO_WAIT,
        )
    }
    #[cfg(not(feature = "pipewire"))]
    {
        let _ = (on_audio, on_error);
        Err(Code::AsrCaptureStreamCreateFailed.into())
    }
}

/// Lists applications currently playing audio through PipeWire (`Stream/Output/Audio`).
pub fn audio_apps() -> Result<Vec<RunningAudioApp>, CaptureError> {
    #[cfg(feature = "pipewire")]
    {
        Ok(astarot_audio_routing::pipewire::app_capture::list_audio_apps()?)
    }
    #[cfg(not(feature = "pipewire"))]
    {
        Err(Code::RealtimeGraphUnavailable.into())
    }
}

#[cfg(feature = "pipewire")]
struct AppStarted {
    inner: astarot_audio_routing::pipewire::app_capture::PipeWireAppCapture,
    status: astarot_audio_routing::app_capture::AppCaptureStatus,
}

#[cfg(feature = "pipewire")]
impl Capture for AppStarted {
    fn request_stop(&self) {
        use astarot_audio_routing::windows_route::Capture as _;
        self.inner.request_stop();
    }

    fn stop(&mut self) -> bool {
        use astarot_audio_routing::windows_route::Capture as _;
        self.inner.stop();
        self.inner.released()
    }

    fn waiting_for_app(&self) -> bool {
        self.status.waiting_for_app()
    }
}

/// Opens per-application PipeWire playback stream capture for `app`.
pub fn open_app(app: &SpeakerApp, on_audio: OnAudio, on_error: OnError) -> Result<Box<dyn Capture>, CaptureError> {
    if !app.is_valid() {
        return Err(Code::AsrCaptureEndpointInvalid.into());
    }
    #[cfg(feature = "pipewire")]
    {
        use astarot_audio_routing::windows_route::{Capture as _, CaptureCallbacks};
        let (mut on_audio, mut on_error) = (on_audio, on_error);
        let name = astarot_audio_routing::graph::asr_capture_stream(Source::Speaker.as_str());
        let callbacks = CaptureCallbacks {
            on_audio: Box::new(move |bytes: &[u8]| on_audio(&crate::pcm::samples(bytes), crate::capture::FRAME_RATE, 1, None)),
            on_error: Box::new(move |code: &str| on_error(&CaptureError::told(code))),
        };
        let mut capture = astarot_audio_routing::pipewire::app_capture::PipeWireAppCapture::new(app.clone(), &name, true, callbacks);
        let status = capture.status();
        capture.start()?;
        Ok(Box::new(AppStarted { inner: capture, status }))
    }
    #[cfg(not(feature = "pipewire"))]
    {
        let _ = (on_audio, on_error);
        Err(Code::AsrCaptureStreamCreateFailed.into())
    }
}
