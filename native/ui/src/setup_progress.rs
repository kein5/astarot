//! Page-independent setup progress model and state monitor.
//!
//! Decouples onboarding progress evaluation from any specific page or dialog rendering so the
//! same types and functions drive the first-run dialog today and can be reused directly by a
//! sidebar resident progress card later.
//!
//! Readiness for all six features comes exclusively from the core's `/get/data/feature_readiness`
//! payload (no UI-side duplicate readiness rules). Microphone, VRChat OSC presence, and captions
//! progress are composed from existing state sources without mixing VRChat detection into the
//! core's 100 ms `feature_readiness` watch loop.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_core::controller::messages::plan::{free_graph::WorkflowTemplate, runtimes};
use astarot_core::dispatch::CoreCommand;
use serde_json::Value;

use crate::core_link::{CoreLink, RequestSlot};
use crate::feature_switches::{Block, Feature};
use crate::first_run::Found;
use crate::settings_frame::PageId;
use crate::settings_frame::usage::{Environment, Purpose, picked_purposes};
use crate::vrchat_page::{PRESENCE_EVERY, Presence};

/// Core endpoint that reports readiness for the six feature switches.
pub const FEATURE_READINESS_ENDPOINT: &str = "/get/data/feature_readiness";

/// The reason the setup gives in place of the core's while [`SetupInputs::recognition_coming`]. The
/// core does not know that a download is applied, and the engine chosen, when it ends.
pub(crate) const ASR_DOWNLOADING: &str = "asr_downloading";

/// Whether the core asks for something a download of the recognition models brings.
pub(crate) fn asks_for_recognition(block: &Block) -> bool {
    matches!(block.reason.as_str(), "asr_engine" | "asr_models")
}

/// What the user's selected uses ask onboarding to prepare (`setupFocus`).
/// Everything, or uses not known yet, includes every feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Focus {
    /// Speech recognition of the user's own voice, and of what the user hears. Each can lack
    /// something the other has: Listening may have a recognition model of its own.
    pub mic_input: bool,
    pub listening: bool,
    pub translation: bool,
    pub speech: bool,
    pub rvc: bool,
    pub ocr: bool,
    pub virtual_mic: bool,
    /// The checklist's VRChat and captions steps.
    pub vrchat: bool,
    pub captions: bool,
}

impl Focus {
    pub fn recognition(&self) -> bool {
        self.mic_input || self.listening
    }
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            mic_input: true,
            listening: true,
            translation: true,
            speech: true,
            rvc: true,
            ocr: true,
            virtual_mic: true,
            vrchat: true,
            captions: true,
        }
    }
}

/// Derives [`Focus`] from the saved `USAGE_PRESETS`.
pub fn focus_of(picked: Option<&[Purpose]>) -> Focus {
    let Some(picked) = picked.filter(|picked| !picked.contains(&Purpose::All)) else {
        return Focus::default();
    };
    let has = |purpose: Purpose| picked.contains(&purpose);
    // A step that only leads to its page is asked for where the settings menu has that page.
    let has_page = |page: PageId| picked.iter().any(|purpose| purpose.pages().contains(&page));
    // The main switches of each use (`usagePresets.ts`): translation sends, hears and
    // translates; nonverbal speaks by text, hears and reads; the voice changer changes the
    // voice; accessibility hears and reads.
    let send = has(Purpose::Translation);
    let receive = has(Purpose::Translation) || has(Purpose::Nonverbal) || has(Purpose::Accessibility);
    let speech = has(Purpose::Nonverbal);
    let rvc = has(Purpose::VoiceChanger);
    Focus {
        mic_input: send,
        listening: receive,
        translation: has(Purpose::Translation),
        speech,
        rvc,
        ocr: has(Purpose::Nonverbal) || has(Purpose::Accessibility),
        virtual_mic: speech || rvc,
        vrchat: has_page(PageId::Vrchat),
        captions: has_page(PageId::Vr),
    }
}

/// The four onboarding checklist steps, in user task order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupStepId {
    Models,
    Device,
    Vrchat,
    Captions,
}

impl SetupStepId {
    pub const ALL: [SetupStepId; 4] = [
        SetupStepId::Models,
        SetupStepId::Device,
        SetupStepId::Vrchat,
        SetupStepId::Captions,
    ];
}

/// Unified status for a checklist step or feature readiness entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    /// Prerequisite is satisfied.
    Ready,
    /// Waiting for initial core readiness, VRChat probe, or an active download.
    Waiting,
    /// User configuration or model setup is still needed.
    NeedsSetup,
    /// State check failed or the core could not be reached.
    Failed,
}

/// Core `/get/data/feature_readiness` payload state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ReadinessSource {
    /// Core has not answered `/get/data/feature_readiness` yet.
    #[default]
    Waiting,
    /// Readiness could not be fetched (request failed or core stopped).
    Failed,
    /// Authoritative `/get/data/feature_readiness` JSON object from the core.
    Loaded(Value),
}

impl ReadinessSource {
    /// Returns the core's [`Block`] for `feature`, if it is currently blocked.
    pub fn block(&self, feature: Feature) -> Option<Block> {
        let ReadinessSource::Loaded(value) = self else {
            return None;
        };
        Block::parse(&value[feature.id()])
    }

    /// Returns `Some(true)` if the core reports `feature` ready, `Some(false)` if blocked,
    /// or `None` while waiting / failed / missing from the payload.
    pub fn is_ready(&self, feature: Feature) -> Option<bool> {
        let ReadinessSource::Loaded(value) = self else {
            return None;
        };
        value[feature.id()]["ready"].as_bool()
    }

    /// Returns the core's block for speech recognition (`transcription_send`), if any.
    pub fn recognition_block(&self) -> Option<Block> {
        self.block(Feature::MicInput)
    }
}

/// Action a UI surface (dialog today, sidebar card later) can dispatch for a setup step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupAction {
    OpenPage(PageId),
    OpenVirtualMicGuide,
    OpenControlPanel,
}

/// Readiness of one feature required by the user's selected uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureProgress {
    pub feature: Feature,
    pub status: StepStatus,
    pub block: Option<Block>,
    pub target: PageId,
}

/// The speaker Listening would hear.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Speaker {
    /// The core has not listed the devices, or the choice of speaker does not matter.
    #[default]
    Unknown,
    Missing,
    Named(String),
}

/// Structured state detail for each checklist step, free of UI widgets or formatting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepDetail {
    Models {
        ready: usize,
        total: usize,
    },
    Device {
        mic: Option<String>,
        mic_required: bool,
        speaker: Speaker,
        virtual_mic: Option<bool>,
        virtual_mic_required: bool,
    },
    Vrchat {
        presence: Presence,
    },
    Captions {
        desktop: Option<bool>,
        vr_small: bool,
        vr_large: bool,
        environment: Environment,
    },
}

/// Evaluated state and destination for one checklist step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupStep {
    pub id: SetupStepId,
    /// Whether the chosen uses, or the applied workflow, ask for this step. One they do not ask
    /// for is neither shown nor counted.
    pub needed: bool,
    pub status: StepStatus,
    pub primary_action: SetupAction,
    pub secondary_action: Option<SetupAction>,
    pub detail: StepDetail,
}

/// Pure inputs composed from existing state sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupInputs {
    pub readiness: ReadinessSource,
    /// The downloads the user agreed to bring all that local speech recognition lacks for
    /// `[Mic input, Listening]`.
    pub recognition_coming: [bool; 2],
    /// No engine of speech recognition can be chosen yet. The core then asks for the engine, but
    /// the way there is a model: getting one chooses the engine too.
    pub no_engine_usable: bool,
    pub focus: Focus,
    pub environment: Environment,
    /// The Device page's microphone, or the one a node of the applied workflow holds.
    pub mic: Option<String>,
    /// Speech recognition hears a microphone of its own in place of `mic`.
    pub own_mic: bool,
    pub speaker: Speaker,
    pub virtual_mic: Option<bool>,
    pub vrchat: Presence,
    pub vr_small_captions: bool,
    pub vr_large_captions: bool,
    pub desktop_captions: Option<bool>,
}

impl Default for SetupInputs {
    fn default() -> Self {
        Self {
            readiness: ReadinessSource::Waiting,
            recognition_coming: [false; 2],
            no_engine_usable: false,
            focus: Focus::default(),
            environment: Environment::Both,
            mic: None,
            own_mic: false,
            speaker: Speaker::Unknown,
            virtual_mic: None,
            vrchat: Presence::Checking,
            vr_small_captions: false,
            vr_large_captions: false,
            desktop_captions: None,
        }
    }
}

/// Evaluated setup progress consumed by the first-run dialog and future Plan C sidebar card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupProgress {
    pub original_captions: bool,
    /// No readiness result yet. A loaded model download can also have Waiting status.
    pub awaiting_readiness: bool,
    pub readiness_status: StepStatus,
    pub steps: [SetupStep; 4],
    pub features: Vec<FeatureProgress>,
    pub completed: usize,
    pub total: usize,
}

impl SetupProgress {
    /// Looks up a step by id.
    pub fn step(&self, id: SetupStepId) -> &SetupStep {
        &self.steps[id as usize]
    }

    /// The place of a needed step among those needed, from 1. A step that is not needed takes no
    /// number from the ones after it.
    pub fn number_of(&self, id: SetupStepId) -> usize {
        self.steps.iter().filter(|step| step.needed && (step.id as usize) < id as usize).count() + 1
    }

    /// Returns the first step that is not [`StepStatus::Ready`], in user task order.
    pub fn next_step(&self) -> Option<&SetupStep> {
        self.steps.iter().find(|step| step.needed && step.status != StepStatus::Ready)
    }

    /// Whether a step that is needed still waits for the user.
    pub fn is_missing(&self, id: SetupStepId) -> bool {
        let step = self.step(id);
        step.needed && step.status == StepStatus::NeedsSetup
    }

    /// Returns `true` when all required checklist steps are [`StepStatus::Ready`].
    pub fn all_ready(&self) -> bool {
        self.completed == self.total
    }

    /// The feature to prepare next: one that waits for the user comes before one that is only on
    /// its way, such as a model being downloaded.
    pub fn next_feature(&self) -> Option<&FeatureProgress> {
        next_feature(&self.features)
    }

    /// Looks up one evaluated feature entry.
    pub fn feature(&self, feature: Feature) -> Option<&FeatureProgress> {
        self.features.iter().find(|item| item.feature == feature)
    }
}

/// Pure evaluation of onboarding progress from composed existing state sources.
pub fn evaluate(inputs: &SetupInputs) -> SetupProgress {
    let needed = needed_features(inputs.focus);
    let mut features: Vec<FeatureProgress> = Vec::with_capacity(needed.len());
    for feature in needed {
        let (status, block, target) = match &inputs.readiness {
            ReadinessSource::Waiting => (StepStatus::Waiting, None, feature.page()),
            ReadinessSource::Failed => (StepStatus::Failed, None, feature.page()),
            ReadinessSource::Loaded(value) => {
                let entry = &value[feature.id()];
                if let Some(mut block) = Block::parse(entry) {
                    if inputs.no_engine_usable && block.reason == "asr_engine" {
                        block.reason = "asr_models".to_owned();
                    }
                    if inputs.recognition_coming[usize::from(feature == Feature::Listening)] && asks_for_recognition(&block) {
                        block.reason = ASR_DOWNLOADING.to_owned();
                    }
                    let status = if matches!(block.reason.as_str(), "translation_downloading" | ASR_DOWNLOADING) {
                        StepStatus::Waiting
                    } else {
                        StepStatus::NeedsSetup
                    };
                    let target = block.page(feature);
                    (status, Some(block), target)
                } else if entry["ready"] == true {
                    (StepStatus::Ready, None, feature.page())
                } else {
                    (StepStatus::Waiting, None, feature.page())
                }
            }
        };
        let item = FeatureProgress { feature, status, block, target };
        match features.last_mut() {
            // Mic input and Listening share the row of speech recognition. The first that needs the
            // user speaks for it, or else the first that is not ready.
            Some(row) if row.feature == Feature::MicInput && feature == Feature::Listening => {
                let speaks = match row.status {
                    StepStatus::Ready => item.status != StepStatus::Ready,
                    StepStatus::Waiting => item.status == StepStatus::NeedsSetup,
                    StepStatus::NeedsSetup | StepStatus::Failed => false,
                };
                if speaks {
                    *row = item;
                }
            }
            _ => features.push(item),
        }
    }

    let ready_features = features.iter().filter(|item| item.status == StepStatus::Ready).count();
    let next = next_feature(&features);
    let models_status = next.map_or(StepStatus::Ready, |item| item.status);
    let models_target = next.map_or(PageId::Transcription, |item| item.target);
    let models_step = SetupStep {
        id: SetupStepId::Models,
        needed: true,
        status: models_status,
        primary_action: SetupAction::OpenPage(models_target),
        secondary_action: None,
        detail: StepDetail::Models { ready: ready_features, total: features.len() },
    };

    // Speech recognition's own microphone is not looked for here. The voice changer hears `mic`
    // in any case.
    let mic_is_heard = inputs.focus.rvc || !inputs.own_mic;
    let mic_required = mic_is_heard && (inputs.focus.mic_input || inputs.focus.rvc);
    let mic = inputs.mic.clone().filter(|_| mic_is_heard);
    let mic_missing = mic_required && mic.is_none();
    let speaker = if inputs.focus.listening { inputs.speaker.clone() } else { Speaker::Unknown };
    let virtual_mic_missing = inputs.focus.virtual_mic && inputs.virtual_mic == Some(false);
    let device_status = if mic_missing || speaker == Speaker::Missing || virtual_mic_missing {
        StepStatus::NeedsSetup
    } else {
        StepStatus::Ready
    };
    let device_step = SetupStep {
        id: SetupStepId::Device,
        needed: true,
        status: device_status,
        primary_action: SetupAction::OpenPage(PageId::Device),
        secondary_action: virtual_mic_missing.then_some(SetupAction::OpenVirtualMicGuide),
        detail: StepDetail::Device {
            mic,
            mic_required,
            speaker,
            virtual_mic: inputs.virtual_mic,
            virtual_mic_required: inputs.focus.virtual_mic,
        },
    };

    let vrchat_status = match inputs.vrchat {
        Presence::Found | Presence::CheckOff => StepStatus::Ready,
        Presence::Checking => StepStatus::Waiting,
        Presence::SendingOff | Presence::OscQueryOff | Presence::NotFound | Presence::Unknown => StepStatus::NeedsSetup,
    };
    let vrchat_step = SetupStep {
        id: SetupStepId::Vrchat,
        needed: inputs.focus.vrchat,
        status: vrchat_status,
        primary_action: SetupAction::OpenPage(PageId::Vrchat),
        secondary_action: None,
        detail: StepDetail::Vrchat { presence: inputs.vrchat },
    };

    let vr_on = inputs.vr_small_captions || inputs.vr_large_captions;
    let desktop_on = inputs.desktop_captions == Some(true);
    let captions_on = match inputs.environment {
        Environment::Vr => vr_on,
        Environment::Desktop => desktop_on || vr_on,
        Environment::Both => vr_on || desktop_on,
    };
    let captions_status = if captions_on { StepStatus::Ready } else { StepStatus::NeedsSetup };
    let captions_step = SetupStep {
        id: SetupStepId::Captions,
        needed: inputs.focus.captions,
        status: captions_status,
        primary_action: SetupAction::OpenPage(PageId::Vr),
        secondary_action: Some(SetupAction::OpenControlPanel),
        detail: StepDetail::Captions {
            desktop: inputs.desktop_captions,
            vr_small: inputs.vr_small_captions,
            vr_large: inputs.vr_large_captions,
            environment: inputs.environment,
        },
    };

    let steps = [models_step, device_step, vrchat_step, captions_step];
    let needed = || steps.iter().filter(|step| step.needed);
    let total = needed().count();
    let completed = needed().filter(|step| step.status == StepStatus::Ready).count();
    let readiness_status = match inputs.readiness {
        ReadinessSource::Waiting => StepStatus::Waiting,
        ReadinessSource::Failed => StepStatus::Failed,
        ReadinessSource::Loaded(_) => models_status,
    };

    SetupProgress {
        original_captions: false,
        awaiting_readiness: matches!(inputs.readiness, ReadinessSource::Waiting),
        readiness_status,
        steps,
        features,
        completed,
        total,
    }
}

/// [`SetupProgress::next_feature`].
fn next_feature(features: &[FeatureProgress]) -> Option<&FeatureProgress> {
    [StepStatus::Failed, StepStatus::NeedsSetup, StepStatus::Waiting]
        .into_iter()
        .find_map(|status| features.iter().find(|item| item.status == status))
}

/// The direct mic → ASR → caption path works without translation. In Captions only,
/// the bundled translator starts on but does not add a setup requirement.
pub(crate) fn for_workflow(mut inputs: SetupInputs, active: Option<&astarot_core::controller::messages::plan::Project>) -> SetupProgress {
    let Some(project) = active else { return evaluate(&inputs) };
    let graph = &project.graph;
    if !graph.nodes.iter().all(|n| match runtimes::feature_of(&n.kind) {
        "core.mic" | "core.asr" | "core.caption" => true,
        "core.translate" => !graph.node_is_enabled_in_graph(&n.id)
            || (n.id == "tpl.tx" && graph.template_origin == WorkflowTemplate::CaptionOnly.origin()),
        _ => false,
    }) {
        return evaluate(&inputs);
    }
    let kind = |id: &str| graph.nodes.iter().find(|n| n.id == id).map(|n| runtimes::feature_of(&n.kind));
    // Check the wiring even when the microphone or captions are switched off.
    if !graph.edges.iter().any(|edge| {
        edge.is_enabled() && kind(&edge.from[0]) == Some("core.mic") && kind(&edge.to[0]) == Some("core.asr")
            && graph.edges.iter().any(|out| out.is_enabled() && out.from[0] == edge.to[0]
                && kind(&out.to[0]) == Some("core.caption"))
    }) {
        return evaluate(&inputs);
    }
    inputs.focus = Focus { mic_input: true, listening: false, translation: false, speech: false, rvc: false, ocr: false, virtual_mic: false, vrchat: false, captions: true };
    SetupProgress { original_captions: true, ..evaluate(&inputs) }
}

fn needed_features(focus: Focus) -> Vec<Feature> {
    let mut list = Vec::new();
    if focus.mic_input {
        list.push(Feature::MicInput);
    }
    if focus.listening {
        list.push(Feature::Listening);
    }
    if focus.translation {
        list.push(Feature::Translation);
    }
    if focus.rvc {
        list.push(Feature::Rvc);
    }
    if focus.ocr {
        list.push(Feature::ChatReading);
    }
    if focus.speech {
        list.push(Feature::Tts);
    }
    list
}

/// Stateful monitor that combines existing state sources for [`evaluate`].
///
/// - Core readiness is updated reactively from `/get/data/feature_readiness` pushes (via
///   [`CoreLink::latest_event`]) plus an initial request once the core is ready, and an explicit
///   retry when a request failed.
/// - VRChat presence is queried via `/get/data/vrchat_osc_presence` only when `poll_vrchat` is
///   `true` and at the existing [`PRESENCE_EVERY`] (5 s) interval, never mixed into the core's
///   100 ms `feature_readiness` watch loop.
#[derive(Default)]
pub struct SetupMonitor {
    was_ready: bool,
    readiness_asked: bool,
    readiness_seq: u64,
    readiness_slot: RequestSlot,
    readiness: ReadinessSource,
    vrchat_answer: Option<String>,
    vrchat_slot: RequestSlot,
    vrchat_asked: Option<Instant>,
}

impl SetupMonitor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Current core readiness payload state.
    pub fn readiness(&self) -> &ReadinessSource {
        &self.readiness
    }

    /// Current VRChat presence derived from settings and the latest 5 s probe answer.
    pub fn vrchat_presence(&self, config: &Config) -> Presence {
        Presence::of(
            config.read(keys::SEND_MESSAGE_TO_VRC),
            config.read(keys::VRCHAT_PRESENCE_CHECK),
            config.read(keys::OSC_QUERY),
            self.vrchat_answer.as_deref(),
        )
    }

    /// Advances readiness and (optionally) VRChat presence polling.
    /// Returns how long until the next scheduled poll, if any.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, now: Instant, poll_vrchat: bool) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            if !ready {
                // Core disconnected or stopped after previously being ready -> Failed until it reconnects.
                let was_up = self.was_ready;
                *self = Self::default();
                if was_up {
                    self.readiness = ReadinessSource::Failed;
                }
                return None;
            }
            *self = Self { was_ready: true, ..Self::default() };
        }
        if !ready {
            return None;
        }

        // Consume unsolicited `/get/data/feature_readiness` pushes from the core's watch thread.
        if let Some(push) = link.latest_event(crate::core_link::LatestPush::FeatureReadiness)
            && push.seq > self.readiness_seq
        {
            self.readiness_seq = push.seq;
            self.readiness = ReadinessSource::Loaded(push.result);
            // An answer still on its way may be older than this, and the core tells of a change
            // once: it is given up. One that is newer and differs comes as a push of its own.
            self.readiness_slot.cancel();
        }

        if let Some(reply) = self.readiness_slot.poll(link) {
            match reply.outcome {
                Ok(value) => self.readiness = ReadinessSource::Loaded(value),
                Err(_) => self.readiness = ReadinessSource::Failed,
            }
        }

        if !self.readiness_asked {
            self.readiness_asked = true;
            self.readiness_slot.send_command(link, CoreCommand::GetFeatureReadiness);
        }

        if let Some(reply) = self.vrchat_slot.poll(link)
            && let Ok(answer) = reply.outcome
        {
            self.vrchat_answer = answer.as_str().map(str::to_owned).or(self.vrchat_answer.take());
        }

        let mut wait: Option<Duration> = self.readiness_slot.is_pending().then(|| Duration::from_millis(100));

        if !poll_vrchat {
            return wait;
        }

        if !self.vrchat_presence(config).is_asked() {
            self.vrchat_answer = None;
            self.vrchat_asked = None;
            self.vrchat_slot.cancel();
            return wait;
        }

        let due = self.vrchat_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= PRESENCE_EVERY);
        if due && !self.vrchat_slot.is_pending() {
            self.vrchat_asked = Some(now);
            self.vrchat_slot.send_command(link, CoreCommand::GetVrchatOscPresence);
        }
        if let Some(asked) = self.vrchat_asked {
            let next = (asked + PRESENCE_EVERY).saturating_duration_since(now);
            wait = Some(wait.map_or(next, |current| current.min(next)));
        }
        wait
    }

    /// Re-requests `/get/data/feature_readiness` after a failure or manual refresh.
    pub fn retry_readiness(&mut self, link: &CoreLink) {
        if !link.is_ready() {
            self.readiness = ReadinessSource::Failed;
            return;
        }
        self.readiness = ReadinessSource::Waiting;
        self.readiness_asked = true;
        self.readiness_slot.send_command(link, CoreCommand::GetFeatureReadiness);
    }

    /// Builds [`SetupInputs`] from saved config, host-supplied device/caption state, and this monitor.
    pub fn inputs(&self, config: &Config, found: &Found) -> SetupInputs {
        let picked = picked_purposes(&config.read(keys::USAGE_PRESETS));
        let environment = Environment::from_saved(&config.read(keys::USAGE_ENVIRONMENT));
        SetupInputs {
            readiness: self.readiness.clone(),
            recognition_coming: [false; 2],
            no_engine_usable: config.offered().transcription_engines.iter().all(|(_, usable)| !usable),
            focus: focus_of(picked.as_deref()),
            environment,
            mic: found.mic.clone(),
            own_mic: found.own_mic,
            speaker: found.speaker.clone(),
            virtual_mic: found.virtual_mic,
            vrchat: self.vrchat_presence(config),
            vr_small_captions: config.read(keys::OVERLAY_SMALL_LOG),
            vr_large_captions: config.read(keys::OVERLAY_LARGE_LOG),
            desktop_captions: found.desktop_captions,
        }
    }

    /// Evaluates [`SetupProgress`] from saved config, host-supplied device/caption state, and this monitor.
    pub fn evaluate(&self, config: &Config, found: &Found) -> SetupProgress {
        evaluate(&self.inputs(config, found))
    }

    /// Injects readiness and VRChat presence directly for offscreen tests and screenshots.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, readiness: ReadinessSource, vrchat_answer: Option<&str>) {
        self.readiness = readiness;
        self.readiness_asked = true;
        self.vrchat_answer = vrchat_answer.map(str::to_owned);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn all_ready_payload() -> Value {
        json!({
            "translation": { "ready": true },
            "transcription_send": { "ready": true },
            "transcription_receive": { "ready": true },
            "ocr": { "ready": true },
            "tts": { "ready": true },
            "rvc": { "ready": true },
        })
    }

    #[test]
    fn original_captions_need_only_recognition_device_and_captions() {
        let mut project = crate::node_graph::tests::sample_projects().default;
        project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
        let inputs = SetupInputs {
            readiness: ReadinessSource::Loaded(serde_json::json!({"transcription_send":{"ready":true}})),
            mic: Some("mic".into()), desktop_captions: Some(true), ..Default::default()
        };
        assert!(project.graph.node_is_enabled_in_graph("tpl.tx"));
        let progress = for_workflow(inputs.clone(), Some(&project));
        assert!(progress.original_captions);
        assert_eq!((progress.completed, progress.total), (3, 3));
        assert!(progress.next_step().is_none());
        assert_eq!(progress.features.len(), 1);
        for pair in [("tpl.mic", "tpl.asr"), ("tpl.asr", "tpl.caption")] {
            let mut disconnected = project.clone();
            disconnected.graph.edges.iter_mut().find(|e| (e.from[0].as_str(), e.to[0].as_str()) == pair)
                .unwrap().enabled = Some(false);
            assert!(!for_workflow(inputs.clone(), Some(&disconnected)).original_captions);
        }
        let mut extended = project.clone();
        extended.graph.add_node("core.chatbox", [0, 0]).unwrap();
        assert!(!for_workflow(inputs.clone(), Some(&extended)).original_captions);

        // A custom workflow with translation still gets the general checklist.
        project.graph.template_origin = None;
        assert!(!for_workflow(inputs.clone(), Some(&project)).original_captions);
        project.graph.set_node_enabled("tpl.tx", false).unwrap();
        assert!(for_workflow(inputs, Some(&project)).original_captions);
    }

    #[test]
    fn evaluate_tracks_unconfigured_waiting_failed_and_ready_states() {
        // Waiting before core responds.
        let waiting = evaluate(&SetupInputs::default());
        assert_eq!(waiting.readiness_status, StepStatus::Waiting);
        assert_eq!(waiting.step(SetupStepId::Models).status, StepStatus::Waiting);
        assert_eq!(waiting.step(SetupStepId::Vrchat).status, StepStatus::Waiting);
        assert_eq!(waiting.next_step().map(|s| s.id), Some(SetupStepId::Models));

        // Failed readiness request.
        let failed = evaluate(&SetupInputs {
            readiness: ReadinessSource::Failed,
            ..SetupInputs::default()
        });
        assert_eq!(failed.readiness_status, StepStatus::Failed);
        assert_eq!(failed.step(SetupStepId::Models).status, StepStatus::Failed);

        // Unconfigured fresh install (asr_engine + translation_model missing, no mic, VRChat not found, captions off).
        let unconfigured = evaluate(&SetupInputs {
            readiness: ReadinessSource::Loaded(json!({
                "translation": { "ready": false, "reason": "translation_model", "action": "translation" },
                "transcription_send": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                "transcription_receive": { "ready": false, "reason": "asr_engine", "action": "transcription" },
                "ocr": { "ready": false, "reason": "ocr_models", "action": "ocr_models" },
                "tts": { "ready": false, "reason": "tts_source", "action": "tts" },
                "rvc": { "ready": false, "reason": "rvc_model", "action": "rvc" },
            })),
            recognition_coming: [false; 2],
            no_engine_usable: false,
            focus: focus_of(Some(&[Purpose::Translation])),
            environment: Environment::Both,
            mic: None,
            own_mic: false,
            speaker: Speaker::Missing,
            virtual_mic: None,
            vrchat: Presence::NotFound,
            vr_small_captions: false,
            vr_large_captions: false,
            desktop_captions: Some(false),
        });
        assert_eq!(unconfigured.completed, 0);
        assert_eq!(unconfigured.total, 4);
        assert_eq!(unconfigured.step(SetupStepId::Models).status, StepStatus::NeedsSetup);
        assert_eq!(unconfigured.step(SetupStepId::Models).primary_action, SetupAction::OpenPage(PageId::Transcription));
        assert_eq!(unconfigured.feature(Feature::MicInput).unwrap().block.as_ref().unwrap().reason, "asr_engine");
        assert_eq!(unconfigured.step(SetupStepId::Device).status, StepStatus::NeedsSetup);
        assert_eq!(unconfigured.step(SetupStepId::Vrchat).status, StepStatus::NeedsSetup);
        assert_eq!(unconfigured.step(SetupStepId::Captions).status, StepStatus::NeedsSetup);
        assert_eq!(unconfigured.step(SetupStepId::Captions).secondary_action, Some(SetupAction::OpenControlPanel));

        // Ready once models, mic, VRChat, and captions are configured.
        let ready = evaluate(&SetupInputs {
            readiness: ReadinessSource::Loaded(all_ready_payload()),
            recognition_coming: [false; 2],
            no_engine_usable: false,
            focus: focus_of(Some(&[Purpose::Translation])),
            environment: Environment::Both,
            mic: Some("USB Mic".into()),
            own_mic: false,
            speaker: Speaker::Named("Headset".into()),
            virtual_mic: None,
            vrchat: Presence::Found,
            vr_small_captions: true,
            vr_large_captions: false,
            desktop_captions: Some(false),
        });
        assert!(ready.all_ready());
        assert_eq!(ready.completed, 4);
        assert_eq!(ready.next_step(), None);
    }

    #[test]
    fn the_input_that_needs_the_user_speaks_for_speech_recognition() {
        let input = |reason: &str| json!({ "ready": false, "reason": reason, "action": "transcription" });
        let row_while = |recognition_coming: [bool; 2], mic: &Value, listening: &Value| {
            let progress = evaluate(&SetupInputs {
                readiness: ReadinessSource::Loaded(json!({ "transcription_send": mic, "transcription_receive": listening })),
                recognition_coming,
                focus: focus_of(Some(&[Purpose::Translation])),
                ..SetupInputs::default()
            });
            let row = progress.feature(Feature::MicInput).or(progress.feature(Feature::Listening)).unwrap();
            (row.feature, row.status, row.block.as_ref().unwrap().reason.clone())
        };
        let row = |mic: &Value, listening: &Value| row_while([true; 2], mic, listening);
        let (coming, asks) = (input("asr_models"), input("asr_endpoint"));
        let downloading = || ASR_DOWNLOADING.to_owned();
        assert_eq!(row(&coming, &coming), (Feature::MicInput, StepStatus::Waiting, downloading()));
        assert_eq!(row(&asks, &coming), (Feature::MicInput, StepStatus::NeedsSetup, "asr_endpoint".to_owned()));
        // The models on their way do not choose the device of Listening.
        assert_eq!(row(&coming, &asks), (Feature::Listening, StepStatus::NeedsSetup, "asr_endpoint".to_owned()));
        assert_eq!(row(&json!({ "ready": true }), &coming), (Feature::Listening, StepStatus::Waiting, downloading()));
        // Nor do they bring back a model that Listening has for itself.
        assert_eq!(row_while([true, false], &coming, &coming), (Feature::Listening, StepStatus::NeedsSetup, "asr_models".to_owned()));
        assert_eq!(row_while([false, true], &coming, &coming), (Feature::MicInput, StepStatus::NeedsSetup, "asr_models".to_owned()));
    }

    #[test]
    fn with_no_engine_to_choose_the_way_leads_to_a_model() {
        let reason_with = |no_engine_usable: bool, reason: &str| {
            let input = json!({ "ready": false, "reason": reason, "action": "transcription" });
            let progress = evaluate(&SetupInputs {
                readiness: ReadinessSource::Loaded(json!({ "transcription_send": input, "transcription_receive": input })),
                no_engine_usable,
                focus: focus_of(Some(&[Purpose::Translation])),
                ..SetupInputs::default()
            });
            assert_eq!(progress.step(SetupStepId::Models).primary_action, SetupAction::OpenPage(PageId::Transcription));
            progress.feature(Feature::MicInput).unwrap().block.as_ref().unwrap().reason.clone()
        };
        assert_eq!(reason_with(false, "asr_engine"), "asr_engine");
        assert_eq!(reason_with(true, "asr_engine"), "asr_models");
        assert_eq!(reason_with(true, "asr_endpoint"), "asr_endpoint", "another reason stays");
    }

    #[test]
    fn downloading_translation_model_marks_models_step_waiting_when_other_features_ready() {
        let downloading = evaluate(&SetupInputs {
            readiness: ReadinessSource::Loaded(json!({
                "translation": { "ready": false, "reason": "translation_downloading", "action": null },
                "transcription_send": { "ready": true },
                "transcription_receive": { "ready": true },
            })),
            focus: focus_of(Some(&[Purpose::Translation])),
            mic: Some("Mic".into()),
            vrchat: Presence::Found,
            desktop_captions: Some(true),
            ..SetupInputs::default()
        });
        assert_eq!(downloading.feature(Feature::Translation).unwrap().status, StepStatus::Waiting);
        assert_eq!(downloading.step(SetupStepId::Models).status, StepStatus::Waiting);
        assert_eq!(downloading.completed, 3);
    }

    #[test]
    fn focus_of_filters_features_to_selected_uses() {
        let everything = focus_of(None);
        assert!(everything.mic_input && everything.listening && everything.translation && everything.speech && everything.rvc && everything.ocr && everything.virtual_mic);
        assert_eq!(focus_of(Some(&[Purpose::All])), everything);

        let translation = focus_of(Some(&[Purpose::Translation]));
        assert!(translation.mic_input && translation.listening && translation.translation);
        assert!(!translation.speech && !translation.rvc && !translation.ocr && !translation.virtual_mic);
    }
}
