//! Live multi-stream audio mixer bus for `core.audio_mixer`, `core.audio_gain`, and
//! `core.audio_delay` (Issue #3010 follow-up).
//!
//! - Zero external crate dependencies; reuses [`apply_gain_db`], [`AudioDelayLine`], and
//!   [`mix_pcm_f32`] from [`crate::controller::messages::utility`].
//! - Only activates when the active workflow contains enabled audio utility nodes on a path to
//!   a sink (`core.output` or `core.speaker_output`). Existing workflows without audio utility
//!   nodes take the unchanged fast path with zero overhead.
//! - Enforces the ADR-022 / ADR-039 receiver-side isolation boundary at runtime: private sources
//!   (`core.speaker`, `core.ocr`, `core.screen_region`, private plugins) can never feed a public
//!   sink (`core.output`).
//! - Immediately clears all channel ring buffers and delay lines on `Stop all`
//!   (`Core::revoke_delivery`) and workflow switches.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

use astarot_tts::error::SpeechError;
use astarot_tts::events::AudioFrame;
use astarot_tts::playback::Frames;

use crate::controller::messages::plan::free_graph::{
    AUDIO_DELAY_KIND, AUDIO_GAIN_KIND, AUDIO_MIXER_KIND, FreeGraph, GraphNode,
    is_private_source_node, is_public_sink_kind,
};
use crate::controller::messages::plan::runtimes;
use crate::controller::messages::utility::{AudioDelayLine, apply_gain_db, mix_pcm_f32};

/// Default bus sample rate when no output stream has negotiated one yet.
pub const DEFAULT_MIXER_SAMPLE_RATE: u32 = 48_000;
/// Maximum audio buffered per input channel before oldest samples are dropped (bounds latency).
const MAX_CHANNEL_BUFFER_MS: usize = 500;

/// Resolved DSP chain for one upstream audio branch feeding a mixer or sink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioBranchSpec {
    /// Logical bus channel name (`"speech"`, `"mic"`, `"talk_ai"`, `"speaker"`, or node id).
    pub channel: String,
    pub source_node_id: String,
    pub source_kind: String,
    pub pre_gain_db: i64,
    pub pre_delay_ms: u64,
}

/// Active live audio bus topology compiled from a [`FreeGraph`] for one sink kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioBusPlan {
    pub sink_kind: String,
    pub has_mixer: bool,
    pub branches: Vec<AudioBranchSpec>,
    pub post_gain_db: i64,
    pub post_delay_ms: u64,
}

impl AudioBusPlan {
    /// Returns the speech branch spec if TTS reaches this bus.
    pub fn speech_branch(&self) -> Option<&AudioBranchSpec> {
        self.branches.iter().find(|b| b.channel == "speech")
    }

    /// Returns whether `channel` is an authorized input on this bus.
    pub fn allows_channel(&self, channel: &str) -> bool {
        self.branches
            .iter()
            .any(|b| b.channel == channel || b.source_node_id == channel)
    }

    fn resolve_channel<'a>(&'a self, channel: &str) -> Option<&'a AudioBranchSpec> {
        self.branches
            .iter()
            .find(|b| b.channel == channel || b.source_node_id == channel)
    }
}

fn channel_name_for_kind(kind: &str, node_id: &str) -> String {
    if runtimes::is_speech(kind) {
        "speech".to_owned()
    } else if matches!(kind, "core.mic" | "core.rvc") {
        "mic".to_owned()
    } else if kind == "core.talk_ai" {
        "talk_ai".to_owned()
    } else if kind == "core.speaker" {
        "speaker".to_owned()
    } else {
        node_id.to_owned()
    }
}

fn is_audio_bus_source(node: &GraphNode) -> bool {
    matches!(node.kind.as_str(), "core.mic" | "core.speaker" | "core.talk_ai")
        || runtimes::is_speech(&node.kind)
}

impl FreeGraph {
    /// Compiles a live [`AudioBusPlan`] for `sink_kind` (`"core.output"` or
    /// `"core.speaker_output"`).
    ///
    /// Returns `None` when no enabled `core.audio_mixer`, `core.audio_gain`, or `core.audio_delay`
    /// node sits on an enabled path to `sink_kind` so ordinary workflows incur zero overhead.
    pub fn live_audio_bus_plan(&self, sink_kind: &str) -> Option<AudioBusPlan> {
        let sinks: Vec<&GraphNode> = self
            .nodes
            .iter()
            .filter(|n| n.kind == sink_kind && self.node_is_enabled_in_graph(&n.id))
            .collect();
        if sinks.is_empty() {
            return None;
        }
        let public_sink = is_public_sink_kind(sink_kind);

        // Collect all enabled nodes on paths from any enabled audio source to `sink_kind`.
        let mut sources: Vec<&GraphNode> = self
            .nodes
            .iter()
            .filter(|n| {
                is_audio_bus_source(n)
                    && self.node_is_enabled_in_graph(&n.id)
                    && (!public_sink || !is_private_source_node(n))
                    && sinks
                        .iter()
                        .any(|s| self.has_enabled_path_in_graph(&n.id, &s.id))
            })
            .collect();
        // Deterministic ordering by node ID.
        sources.sort_by(|a, b| a.id.cmp(&b.id));
        if sources.is_empty() {
            return None;
        }

        let all_on_path = self.nodes_between_ids(
            &sources.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            &sinks.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        );
        let mixers: Vec<&str> = self
            .nodes
            .iter()
            .filter(|n| n.kind == AUDIO_MIXER_KIND && all_on_path.contains(&n.id))
            .map(|n| n.id.as_str())
            .collect();
        let has_any_dsp = self.nodes.iter().any(|n| {
            matches!(
                n.kind.as_str(),
                AUDIO_MIXER_KIND | AUDIO_GAIN_KIND | AUDIO_DELAY_KIND
            ) && all_on_path.contains(&n.id)
        });
        if !has_any_dsp {
            return None;
        }

        let sink_ids: Vec<&str> = sinks.iter().map(|n| n.id.as_str()).collect();
        let has_mixer = !mixers.is_empty();
        let (post_gain_db, post_delay_ms) = if has_mixer {
            let post_nodes = self.nodes_between_ids(&mixers, &sink_ids);
            (
                self.sum_gain_db(&post_nodes),
                self.sum_delay_ms(&post_nodes),
            )
        } else {
            (0, 0)
        };

        let mut branches = Vec::new();
        let mut seen_channels = BTreeSet::new();
        for src in sources {
            let targets: &[&str] = if has_mixer { &mixers } else { &sink_ids };
            let branch_nodes = self.nodes_between_ids(&[src.id.as_str()], targets);
            // If a source connects directly to sink bypassing mixer, also include direct branch.
            let direct_nodes = if branch_nodes.is_empty() && has_mixer {
                self.nodes_between_ids(&[src.id.as_str()], &sink_ids)
            } else {
                branch_nodes
            };
            if direct_nodes.is_empty() {
                continue;
            }
            let channel = channel_name_for_kind(&src.kind, &src.id);
            if !seen_channels.insert(channel.clone()) {
                continue;
            }
            branches.push(AudioBranchSpec {
                channel,
                source_node_id: src.id.clone(),
                source_kind: src.kind.clone(),
                pre_gain_db: self.sum_gain_db(&direct_nodes),
                pre_delay_ms: self.sum_delay_ms(&direct_nodes),
            });
        }
        if branches.is_empty() {
            return None;
        }
        Some(AudioBusPlan {
            sink_kind: sink_kind.to_owned(),
            has_mixer,
            branches,
            post_gain_db,
            post_delay_ms,
        })
    }

    fn nodes_between_ids(&self, from_ids: &[&str], to_ids: &[&str]) -> BTreeSet<String> {
        let mut forward = BTreeSet::new();
        let mut fq = VecDeque::new();
        for &id in from_ids {
            if self.node_is_enabled_in_graph(id) && forward.insert(id.to_owned()) {
                fq.push_back(id.to_owned());
            }
        }
        while let Some(cur) = fq.pop_front() {
            for e in &self.edges {
                if !e.is_enabled() || e.from[0] != cur {
                    continue;
                }
                let next = &e.to[0];
                if self.node_is_enabled_in_graph(next) && forward.insert(next.clone()) {
                    fq.push_back(next.clone());
                }
            }
        }
        let mut backward = BTreeSet::new();
        let mut bq = VecDeque::new();
        for &id in to_ids {
            if forward.contains(id) && backward.insert(id.to_owned()) {
                bq.push_back(id.to_owned());
            }
        }
        while let Some(cur) = bq.pop_front() {
            for e in &self.edges {
                if !e.is_enabled() || e.to[0] != cur {
                    continue;
                }
                let prev = &e.from[0];
                if forward.contains(prev) && backward.insert(prev.clone()) {
                    bq.push_back(prev.clone());
                }
            }
        }
        forward.intersection(&backward).cloned().collect()
    }

    fn sum_gain_db(&self, subset: &BTreeSet<String>) -> i64 {
        self.nodes
            .iter()
            .filter(|n| n.kind == AUDIO_GAIN_KIND && subset.contains(&n.id))
            .map(GraphNode::audio_gain_db)
            .sum::<i64>()
            .clamp(-24, 24)
    }

    fn sum_delay_ms(&self, subset: &BTreeSet<String>) -> u64 {
        self.nodes
            .iter()
            .filter(|n| n.kind == AUDIO_DELAY_KIND && subset.contains(&n.id))
            .map(GraphNode::audio_delay_ms)
            .sum::<u64>()
            .min(2000)
    }
}

/// Stateful streaming linear resampler for mono f32 PCM.
///
/// Maintains fractional phase continuity across arbitrary block boundaries without accumulating
/// sample-rate drift.
struct StreamingResampler {
    from_rate: u32,
    to_rate: u32,
    /// Fractional position in input samples relative to `last_sample` (`[0.0, 1.0)`).
    phase: f64,
    last_sample: f32,
    primed: bool,
}

impl StreamingResampler {
    fn new(from_rate: u32, to_rate: u32) -> Self {
        Self {
            from_rate: from_rate.max(1),
            to_rate: to_rate.max(1),
            phase: 0.0,
            last_sample: 0.0,
            primed: false,
        }
    }

    fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if self.from_rate == self.to_rate {
            self.last_sample = *input.last().unwrap_or(&0.0);
            self.primed = true;
            return input.to_vec();
        }
        let step = f64::from(self.from_rate) / f64::from(self.to_rate);
        let approx = ((input.len() as f64) / step).ceil() as usize + 2;
        let mut out = Vec::with_capacity(approx);

        let mut prev = if self.primed {
            self.last_sample
        } else {
            self.primed = true;
            input[0]
        };

        // Emit samples at positions `phase` in `[0, input.len())`, interpolating between
        // index `i - 1` (`prev` when `i == 0`) and `input[i]`.
        let mut pos = self.phase;
        let len_f = input.len() as f64;
        while pos < len_f {
            let idx = pos.floor() as usize;
            let frac = (pos - idx as f64) as f32;
            let s0 = if idx == 0 { prev } else { input[idx - 1] };
            let s1 = input[idx];
            out.push(s0 + (s1 - s0) * frac);
            pos += step;
        }
        self.phase = pos - len_f;
        prev = *input.last().unwrap_or(&prev);
        self.last_sample = prev;
        out
    }
}

/// Converts packed little-endian signed 16-bit PCM to mono `f32` in `[-1.0, 1.0]`.
pub fn i16_le_to_mono_f32(pcm: &[u8], channels: u16) -> Vec<f32> {
    let ch = usize::from(channels.max(1));
    let frame_bytes = ch * 2;
    let frames = pcm.len() / frame_bytes;
    let mut out = Vec::with_capacity(frames);
    let inv_ch = 1.0 / (ch as f32);
    for frame in pcm.chunks_exact(frame_bytes) {
        let mut sum = 0.0_f32;
        for sample in frame.chunks_exact(2) {
            let s = i16::from_le_bytes([sample[0], sample[1]]);
            sum += f32::from(s) / 32768.0;
        }
        out.push((sum * inv_ch).clamp(-1.0, 1.0));
    }
    out
}

/// Packs mono `f32` PCM (`[-1.0, 1.0]`) to little-endian signed 16-bit PCM duplicated across
/// `channels`.
pub fn mono_f32_to_i16_le(samples: &[f32], channels: u16) -> Vec<u8> {
    let ch = usize::from(channels.max(1));
    let mut out = Vec::with_capacity(samples.len() * ch * 2);
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let scaled = (clamped * 32767.0).round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
        let bytes = scaled.to_le_bytes();
        for _ in 0..ch {
            out.extend_from_slice(&bytes);
        }
    }
    out
}

struct ChannelState {
    resampler: StreamingResampler,
    gain_db: i64,
    delay_ms: u64,
    delay_line: AudioDelayLine,
    queue: VecDeque<f32>,
}

impl ChannelState {
    fn new(from_rate: u32, to_rate: u32, gain_db: i64, delay_ms: u64) -> Self {
        Self {
            resampler: StreamingResampler::new(from_rate, to_rate),
            gain_db,
            delay_ms,
            delay_line: AudioDelayLine::new(delay_ms, to_rate),
            queue: VecDeque::new(),
        }
    }

    fn reconfigure(&mut self, from_rate: u32, to_rate: u32, gain_db: i64, delay_ms: u64) {
        if self.resampler.from_rate != from_rate || self.resampler.to_rate != to_rate {
            self.resampler = StreamingResampler::new(from_rate, to_rate);
        }
        if self.delay_ms != delay_ms {
            self.delay_ms = delay_ms;
            self.delay_line = AudioDelayLine::new(delay_ms, to_rate);
        }
        self.gain_db = gain_db;
    }

    fn push_mono(&mut self, samples: &[f32], target_rate: u32) {
        let mut resampled = self.resampler.process(samples);
        if self.gain_db != 0 {
            apply_gain_db(&mut resampled, self.gain_db as f32);
        }
        if self.delay_ms > 0 {
            self.delay_line.process_in_place(&mut resampled);
        }
        let cap = ((target_rate as usize) * MAX_CHANNEL_BUFFER_MS / 1000).max(512);
        self.queue.extend(resampled);
        if self.queue.len() > cap {
            let excess = self.queue.len() - cap;
            self.queue.drain(..excess);
        }
    }
}

struct MixerBusInner {
    sample_rate: u32,
    channels: u16,
    plan: Option<AudioBusPlan>,
    inputs: BTreeMap<String, ChannelState>,
    post_delay_ms: u64,
    post_delay_line: AudioDelayLine,
}

impl Default for MixerBusInner {
    fn default() -> Self {
        Self {
            sample_rate: DEFAULT_MIXER_SAMPLE_RATE,
            channels: 1,
            plan: None,
            inputs: BTreeMap::new(),
            post_delay_ms: 0,
            post_delay_line: AudioDelayLine::new(0, DEFAULT_MIXER_SAMPLE_RATE),
        }
    }
}

/// Thread-safe live audio mixer bus owned by [`super::Voice`].
pub struct LiveAudioMixerBus {
    inner: Mutex<MixerBusInner>,
}

impl Default for LiveAudioMixerBus {
    fn default() -> Self {
        Self {
            inner: Mutex::new(MixerBusInner::default()),
        }
    }
}

impl LiveAudioMixerBus {
    /// Synchronizes the bus topology with `plan`, clearing stale channels on plan change.
    pub fn set_plan(&self, plan: Option<AudioBusPlan>) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.plan == plan {
            return;
        }
        inner.inputs.clear();
        let post_delay = plan.as_ref().map_or(0, |p| p.post_delay_ms);
        inner.post_delay_ms = post_delay;
        inner.post_delay_line = AudioDelayLine::new(post_delay, inner.sample_rate);
        inner.plan = plan;
    }

    /// Configures the bus target output sample rate and channel count.
    pub fn set_output_format(&self, sample_rate: u32, channels: u16) {
        let rate = sample_rate.max(8_000);
        let ch = channels.max(1);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.sample_rate == rate && inner.channels == ch {
            return;
        }
        inner.sample_rate = rate;
        inner.channels = ch;
        inner.inputs.clear();
        inner.post_delay_line = AudioDelayLine::new(inner.post_delay_ms, rate);
    }

    /// Immediately clears all queued audio and resets delay lines (`Stop all` / workflow switch).
    pub fn reset(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.inputs.clear();
        inner.post_delay_line = AudioDelayLine::new(inner.post_delay_ms, inner.sample_rate);
    }

    /// Returns the currently active plan, if any.
    pub fn active_plan(&self) -> Option<AudioBusPlan> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).plan.clone()
    }

    /// Pushes little-endian signed 16-bit PCM into `channel` (e.g. `"mic"`, `"speech"`,
    /// `"talk_ai"`). Returns `false` if no plan is active or `channel` is not authorized by the
    /// active graph topology (including rejected private-to-public routes).
    pub fn push_i16_le(&self, channel: &str, sample_rate: u32, channels: u16, pcm_bytes: &[u8]) -> bool {
        let mono = i16_le_to_mono_f32(pcm_bytes, channels);
        self.push_mono_f32(channel, sample_rate, &mono)
    }

    /// Pushes mono `f32` PCM (`[-1.0, 1.0]`) into `channel`, resampling to the bus output rate
    /// and applying that branch's `core.audio_gain` and `core.audio_delay`.
    pub fn push_mono_f32(&self, channel: &str, sample_rate: u32, samples: &[f32]) -> bool {
        if samples.is_empty() {
            return true;
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(spec) = inner
            .plan
            .as_ref()
            .and_then(|p| p.resolve_channel(channel))
            .cloned()
        else {
            return false;
        };
        let target_rate = inner.sample_rate;
        let state = inner
            .inputs
            .entry(spec.channel.clone())
            .or_insert_with(|| {
                ChannelState::new(
                    sample_rate,
                    target_rate,
                    spec.pre_gain_db,
                    spec.pre_delay_ms,
                )
            });
        state.reconfigure(sample_rate, target_rate, spec.pre_gain_db, spec.pre_delay_ms);
        state.push_mono(samples, target_rate);
        true
    }

    /// Drains up to `frames` mixed mono `f32` samples across all queued channels, applying
    /// soft-limited summing (`mix_pcm_f32`) and post-mixer gain/delay.
    pub fn drain_mixed_f32(&self, frames: usize) -> Vec<f32> {
        if frames == 0 {
            return Vec::new();
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(plan) = inner.plan.clone() else {
            return Vec::new();
        };
        let mut chunks: Vec<Vec<f32>> = Vec::new();
        for ch in inner.inputs.values_mut() {
            let take = ch.queue.len().min(frames);
            if take > 0 {
                chunks.push(ch.queue.drain(..take).collect());
            }
        }
        if chunks.is_empty() {
            return Vec::new();
        }
        let slices: Vec<&[f32]> = chunks.iter().map(Vec::as_slice).collect();
        let mut mixed = mix_pcm_f32(&slices);
        if plan.post_gain_db != 0 {
            apply_gain_db(&mut mixed, plan.post_gain_db as f32);
        }
        if plan.post_delay_ms > 0 {
            inner.post_delay_line.process_in_place(&mut mixed);
        }
        mixed
    }

    /// Drains up to `frames` mixed samples packed as little-endian signed 16-bit PCM.
    pub fn drain_mixed_i16_le(&self, frames: usize) -> Vec<u8> {
        let channels = self.inner.lock().unwrap_or_else(|e| e.into_inner()).channels;
        let mixed = self.drain_mixed_f32(frames);
        mono_f32_to_i16_le(&mixed, channels)
    }

    /// Processes one live TTS speech frame through the active bus: applies the speech branch's
    /// pre-gain/pre-delay, mixes any concurrent live auxiliary inputs (e.g. `"mic"`) resampled to
    /// the speech stream's format, and applies post-mixer gain/delay.
    pub fn process_speech_frame(&self, frame: AudioFrame) -> AudioFrame {
        let rate = frame.sample_rate();
        let channels = frame.channels();
        let mono_in = i16_le_to_mono_f32(frame.pcm(), channels);
        if mono_in.is_empty() {
            return frame;
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(plan) = inner.plan.clone() else {
            return frame;
        };
        let Some(speech_spec) = plan.speech_branch().cloned() else {
            return frame;
        };
        // Align bus output format to the live speech stream so no extra resampling occurs on TTS.
        if inner.sample_rate != rate || inner.channels != channels {
            inner.sample_rate = rate;
            inner.channels = channels;
            // Re-target post-delay line and any existing auxiliary resamplers cleanly.
            inner.post_delay_line = AudioDelayLine::new(plan.post_delay_ms, rate);
            for (name, ch) in &mut inner.inputs {
                if name != "speech" {
                    ch.resampler = StreamingResampler::new(ch.resampler.from_rate, rate);
                    ch.delay_line = AudioDelayLine::new(ch.delay_ms, rate);
                }
            }
            inner.inputs.remove("speech");
        }

        let target_len = mono_in.len();
        let speech_state = inner
            .inputs
            .entry("speech".to_owned())
            .or_insert_with(|| {
                ChannelState::new(rate, rate, speech_spec.pre_gain_db, speech_spec.pre_delay_ms)
            });
        speech_state.reconfigure(rate, rate, speech_spec.pre_gain_db, speech_spec.pre_delay_ms);
        speech_state.push_mono(&mono_in, rate);

        let mut chunks: Vec<Vec<f32>> = Vec::new();
        for (name, ch) in &mut inner.inputs {
            if name == "speech" {
                let take = ch.queue.len().min(target_len);
                chunks.push(ch.queue.drain(..take).collect());
            } else if plan.has_mixer && !ch.queue.is_empty() {
                let take = ch.queue.len().min(target_len);
                chunks.push(ch.queue.drain(..take).collect());
            }
        }
        let slices: Vec<&[f32]> = chunks.iter().map(Vec::as_slice).collect();
        let mut mixed = mix_pcm_f32(&slices);
        if plan.post_gain_db != 0 {
            apply_gain_db(&mut mixed, plan.post_gain_db as f32);
        }
        if plan.post_delay_ms > 0 {
            inner.post_delay_line.process_in_place(&mut mixed);
        }
        let out_bytes = mono_f32_to_i16_le(&mixed, channels);
        AudioFrame::new(out_bytes, rate, channels).unwrap_or(frame)
    }
}

/// Wraps a TTS [`Frames`] stream to apply the active [`LiveAudioMixerBus`] per frame.
pub(crate) struct MixedSpeechFrames {
    frames: Frames,
    bus: Arc<LiveAudioMixerBus>,
}

impl MixedSpeechFrames {
    pub(crate) fn new(frames: Frames, bus: Arc<LiveAudioMixerBus>) -> Self {
        Self { frames, bus }
    }
}

impl Iterator for MixedSpeechFrames {
    type Item = Result<AudioFrame, SpeechError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.frames
            .next()
            .map(|res| res.map(|frame| self.bus.process_speech_frame(frame)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::messages::plan::free_graph::{
        AUDIO_DELAY_KIND, AUDIO_GAIN_KIND, AUDIO_MIXER_KIND, FreeGraph,
    };
    use crate::controller::messages::plan::node_values::NodeValue;

    fn sine_f32(rate: u32, freq: f32, frames: usize, amp: f32) -> Vec<f32> {
        (0..frames)
            .map(|i| ((i as f32) * 2.0 * std::f32::consts::PI * freq / (rate as f32)).sin() * amp)
            .collect()
    }

    #[test]
    fn resamples_multiple_sample_rates_and_mixes_with_gain_delay_and_soft_limiting() {
        let mut graph = FreeGraph::default();
        let mic = graph.add_node("core.mic", [0, 0]).unwrap();
        let tts = graph.add_node("core.tts.speechcpp", [0, 120]).unwrap();
        let mic_gain = graph.add_node(AUDIO_GAIN_KIND, [180, 0]).unwrap();
        graph
            .nodes
            .iter_mut()
            .find(|n| n.id == mic_gain)
            .unwrap()
            .set_own(&NodeValue::AudioGainDb(6));
        let tts_delay = graph.add_node(AUDIO_DELAY_KIND, [180, 120]).unwrap();
        graph
            .nodes
            .iter_mut()
            .find(|n| n.id == tts_delay)
            .unwrap()
            .set_own(&NodeValue::AudioDelayMs(1));
        let mixer = graph.add_node(AUDIO_MIXER_KIND, [360, 60]).unwrap();
        let out = graph.add_node("core.output", [540, 60]).unwrap();

        graph.connect_ports(&mic, "audio", &mic_gain, "audio").unwrap();
        graph.connect_ports(&mic_gain, "audio", &mixer, "audio").unwrap();
        graph.connect_ports(&tts, "audio", &tts_delay, "audio").unwrap();
        graph.connect_ports(&tts_delay, "audio", &mixer, "audio").unwrap();
        graph.connect_ports(&mixer, "audio", &out, "audio").unwrap();

        let plan = graph.live_audio_bus_plan("core.output").unwrap();
        assert!(plan.has_mixer);
        assert_eq!(plan.branches.len(), 2);
        assert_eq!(plan.resolve_channel("mic").unwrap().pre_gain_db, 6);
        assert_eq!(plan.resolve_channel("speech").unwrap().pre_delay_ms, 1);

        let bus = LiveAudioMixerBus::default();
        bus.set_output_format(48_000, 1);
        bus.set_plan(Some(plan));

        // Push 16 kHz mic (10 ms = 160 samples -> 480 samples at 48 kHz) and 24 kHz TTS (240 -> 480).
        let mic_16k = vec![0.4_f32; 160];
        let tts_24k = sine_f32(24_000, 440.0, 240, 0.5);
        assert!(bus.push_mono_f32("mic", 16_000, &mic_16k));
        assert!(bus.push_mono_f32("speech", 24_000, &tts_24k));

        // Unknown / private channel is rejected.
        assert!(!bus.push_mono_f32("speaker", 48_000, &[0.5; 64]));

        let mixed = bus.drain_mixed_f32(480);
        assert_eq!(mixed.len(), 480);
        // First 48 samples (1 ms) have TTS delayed to 0, so only mic (+6dB ~ 0.8) contributes.
        assert!(mixed[10] > 0.7 && mixed[10] < 0.9, "got {}", mixed[10]);
        // All mixed samples remain strictly bounded in [-1.0, 1.0] via soft limiting.
        assert!(mixed.iter().all(|s| (-1.0..=1.0).contains(s)));

        // Reset clears buffered audio immediately (Stop all).
        assert!(bus.push_mono_f32("mic", 48_000, &[0.3; 100]));
        bus.reset();
        assert!(bus.drain_mixed_f32(100).is_empty());
    }

    #[test]
    fn process_speech_frame_mixes_auxiliary_mic_and_applies_post_gain() {
        let mut graph = FreeGraph::default();
        let mic = graph.add_node("core.mic", [0, 0]).unwrap();
        let tts = graph.add_node("core.tts.speechcpp", [0, 120]).unwrap();
        let mixer = graph.add_node(AUDIO_MIXER_KIND, [200, 60]).unwrap();
        let post_gain = graph.add_node(AUDIO_GAIN_KIND, [360, 60]).unwrap();
        graph
            .nodes
            .iter_mut()
            .find(|n| n.id == post_gain)
            .unwrap()
            .set_own(&NodeValue::AudioGainDb(-6));
        let out = graph.add_node("core.output", [520, 60]).unwrap();

        graph.connect_ports(&mic, "audio", &mixer, "audio").unwrap();
        graph.connect_ports(&tts, "audio", &mixer, "audio").unwrap();
        graph.connect_ports(&mixer, "audio", &post_gain, "audio").unwrap();
        graph.connect_ports(&post_gain, "audio", &out, "audio").unwrap();

        let plan = graph.live_audio_bus_plan("core.output").unwrap();
        assert_eq!(plan.post_gain_db, -6);

        let bus = LiveAudioMixerBus::default();
        bus.set_output_format(24_000, 1);
        bus.set_plan(Some(plan));

        // Feed 16 kHz mic audio and mix with 24 kHz TTS speech frame.
        assert!(bus.push_mono_f32("mic", 16_000, &vec![0.4_f32; 160]));
        let tts_bytes = mono_f32_to_i16_le(&vec![0.4_f32; 240], 1);
        let frame = AudioFrame::new(tts_bytes, 24_000, 1).unwrap();
        let out_frame = bus.process_speech_frame(frame);
        let out_samples = i16_le_to_mono_f32(out_frame.pcm(), 1);
        assert_eq!(out_samples.len(), 240);
        // (0.4 + 0.4) * -6dB (~0.501) ~= 0.40
        assert!((out_samples[20] - 0.40).abs() < 0.05, "got {}", out_samples[20]);
    }

    #[test]
    fn plain_workflow_without_audio_utilities_returns_no_bus_plan() {
        let mut graph = FreeGraph::default();
        let tts = graph.add_node("core.tts.speechcpp", [0, 0]).unwrap();
        let out = graph.add_node("core.output", [200, 0]).unwrap();
        graph.connect_ports(&tts, "audio", &out, "audio").unwrap();
        assert!(graph.live_audio_bus_plan("core.output").is_none());
    }
}
