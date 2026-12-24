//! Inputs and outputs: where the user's voice and chat go with the current settings, how long
//! each step of the latest message took, and how much GPU memory the app holds.
//!
//! The rules are the shipping app's (`ioFlow.ts`, `flowText.ts`, `gpuMemory.ts`):
//!
//! - The route map comes from `/get/data/io_flow`, read every second while the section is open:
//!   two lanes (the user's voice, typed chat), each output on or off, and why when off.
//! - Each message arrives as a trace on `/run/io_trace`, a line the core sends by itself: the ms
//!   from a named origin to each stage and output. Speech that starts later sends the same id
//!   again, which replaces the earlier copy. The last 20 of the user's own are kept. What others
//!   said and wrote is timed too, for the log page.
//! - The GPUs' memory comes from `/get/data/gpu_memory`, read every 2 seconds and only while the
//!   section is open: the core measures it only when asked.
//!
//! The project editor shares these readings. Only Apply and Stop interrupt a running project.

use astarot_core::controller::Core;
use astarot_core::controller::messages::plan::{Project, files};
use astarot_core::controller::resource_budget::{CpuLoad, Outlook};
use crate::feature_switches::{Feature, FeatureSwitches};
use crate::realtime::RealtimeController;
use std::time::{Duration, Instant};

use astarot_i18n::keys::io_flow as text;
use astarot_i18n::{errors, tr};
use serde_json::Value;

use crate::core_link::project::{ProjectStop, StopProgress};
use crate::core_link::{CoreLink, RequestSlot, endpoint};

/// How often the route map is read while the section is open.
pub const FLOW_EVERY: Duration = Duration::from_millis(1000);
/// How often the GPUs' memory is read while the section is open.
pub const GPU_EVERY: Duration = Duration::from_millis(2000);
/// How many traces are kept, newest last.
pub const TRACE_KEEP: usize = 20;
/// How much of the latest message the panel shows, in letters.
const LATEST_CHARS: usize = 200;
/// A reading of the GPUs' memory older than this was taken before the section was opened again.
const STALE_MS: u64 = 5000;
/// A GPU with less memory of its own than this counts as integrated, working in system memory,
/// in an answer that does not say whether it is (the core says, from what the driver reports).
const INTEGRATED_BELOW: u64 = 1024 * 1024 * 1024;
/// The stages before any output, in the order they happen.
const STAGES: [(&str, Part); 5] = [
    ("recognition", Part::Recognition),
    ("reading", Part::Reading),
    ("wait", Part::Wait),
    ("translate", Part::Translate),
    ("deliver", Part::Deliver),
];
/// The parts of the app's GPU memory, in the order they are said.
const PARTS: [&str; 3] = ["speech", "conversion", "other"];
/// The states of an output a message did not reach.
const NOT_REACHED: [&str; 6] = ["off", "superseded", "withheld", "failed", "not_spoken", "queued"];
const ENDPOINT_TRACE: &str = "/run/io_trace";

/// What a message came in by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Voice,
    Chat,
    /// What Listening heard.
    Speaker,
    /// What Chat reading read.
    Ocr,
}

impl Input {
    /// The user's own two, which the panel follows.
    pub const OWN: [Self; 2] = [Self::Voice, Self::Chat];

    fn parse(id: &str) -> Option<Self> {
        [Self::Voice, Self::Chat, Self::Speaker, Self::Ocr].into_iter().find(|input| input.id() == id)
    }

    fn id(self) -> &'static str {
        match self {
            Self::Voice => "voice",
            Self::Chat => "chat",
            Self::Speaker => "speaker",
            Self::Ocr => "ocr",
        }
    }

    pub(crate) fn own(self) -> bool {
        Self::OWN.contains(&self)
    }
}

/// How a duration is written everywhere in the flow.
pub fn format_ms(ms: Option<u64>) -> String {
    // i18n-exempt: a unit, written the same in every language
    ms.map_or_else(|| "—".to_owned(), |ms| format!("{ms} ms"))
}

/// Sizes as people read them: GiB with one decimal from 1 GiB, else whole MiB.
pub fn format_bytes(bytes: Option<u64>) -> String {
    match bytes {
        None => "—".to_owned(),
        // i18n-exempt: units, written the same in every language
        Some(bytes) if bytes >= INTEGRATED_BELOW => format!("{:.1} GiB", bytes as f64 / INTEGRATED_BELOW as f64),
        Some(bytes) => format!("{} MiB", (bytes as f64 / (1024.0 * 1024.0)).round()),
    }
}

/// The middle of the durations given, or none of none.
pub fn median(values: &[u64]) -> Option<u64> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied()
}

/// What a trace says of one output.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Reached {
    state: String,
    at: Option<u64>,
    converted: bool,
    conversion: Option<u64>,
    /// When the speech was asked for.
    asked: Option<u64>,
    synthesis: Option<u64>,
}

impl Reached {
    fn parse(value: Option<&Value>) -> Option<Self> {
        let value = value?.as_object()?;
        let ms = |name: &str| value.get(name).and_then(Value::as_u64);
        Some(Self {
            state: value.get("state").and_then(Value::as_str).unwrap_or_default().to_owned(),
            at: ms("at_ms"),
            converted: value.get("converted").and_then(Value::as_bool) == Some(true),
            conversion: ms("conversion_ms"),
            asked: ms("asked_ms"),
            synthesis: ms("synthesis_ms"),
        })
    }
}

/// What one step of a message's way through the app was, in the order of that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    Recognition,
    /// Chat reading.
    Reading,
    Wait,
    Translate,
    Deliver,
    Chatbox,
    /// From when the speech was asked for until its synthesis began.
    Queue,
    Synthesis,
    Speech,
    Conversion,
}

impl Part {
    pub fn label(self) -> String {
        match self {
            Self::Recognition => text::stage::RECOGNITION,
            Self::Reading => text::stage::READING,
            Self::Wait => text::stage::WAIT,
            Self::Translate => text::stage::TRANSLATE,
            Self::Deliver => text::stage::DELIVER,
            Self::Chatbox => text::output_short::CHATBOX,
            Self::Queue => text::state::QUEUED,
            Self::Synthesis => text::SYNTHESIS,
            Self::Speech => text::output_short::SPEECH,
            Self::Conversion => text::CONVERSION_GUIDE,
        }
        .to_string()
    }
}

/// What is known of a step's time, in ms from the message's origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Timing {
    /// When it began and how long it took.
    Took(u64, u64),
    /// The same as a guide: the recent median, not this message's own.
    Guide(u64, u64),
    /// When an output was reached.
    Reached(u64),
    /// The state of an output that was not reached.
    NotReached(String),
}

impl Timing {
    /// When it was over, or none where there is no time.
    pub fn end(&self) -> Option<u64> {
        match self {
            Self::Took(from, ms) | Self::Guide(from, ms) => Some(from.saturating_add(*ms)),
            Self::Reached(at) => Some(*at),
            Self::NotReached(_) => None,
        }
    }
}

/// One step of a message's way through the app: what it was and its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub part: Part,
    pub timing: Timing,
}

impl Step {
    /// How long it took or when it was reached, or why not.
    pub fn value(&self) -> String {
        match &self.timing {
            Timing::Took(_, ms) | Timing::Guide(_, ms) | Timing::Reached(ms) => format_ms(Some(*ms)),
            Timing::NotReached(state) => word("io_flow.state", state),
        }
    }
}

/// One row of a trace's times: what was measured and how long it took, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRow {
    pub label: String,
    pub value: String,
}

/// One message, with the ms from its origin to each stage and output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trace {
    id: String,
    input: Input,
    text: String,
    origin: Option<String>,
    stages: [Option<u64>; STAGES.len()],
    chatbox: Option<Reached>,
    speech: Option<Reached>,
}

impl Trace {
    /// A trace as the core sends it, or none when it is not one.
    pub fn parse(value: &Value) -> Option<Self> {
        let input = Input::parse(value.get("input")?.as_str()?)?;
        let stages = value.get("stages")?.as_object()?;
        let outputs = value.get("outputs")?.as_object()?;
        Some(Self {
            id: value.get("id")?.as_str()?.to_owned(),
            input,
            text: value.get("text").and_then(Value::as_str).unwrap_or_default().to_owned(),
            origin: value.get("origin").and_then(Value::as_str).map(str::to_owned),
            stages: STAGES.map(|(stage, _)| stages.get(stage).and_then(Value::as_u64)),
            chatbox: Reached::parse(outputs.get("chatbox")),
            speech: Reached::parse(outputs.get("speech")),
        })
    }

    /// The message's id in the core. A realtime final's is its connection and its item.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn input(&self) -> Input {
        self.input
    }

    /// The text said or typed, all of it.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Where the times are counted from, in words.
    pub(crate) fn origin_words(&self) -> Option<String> {
        self.origin_in("io_flow.origin")
    }

    /// The same in the words of `section`.
    pub(crate) fn origin_in(&self, section: &str) -> Option<String> {
        self.origin.as_deref().and_then(|origin| errors::key_in(section, origin)).map(|key| key.to_string())
    }

    /// What the core says of the chatbox: "sent", "off", "superseded", "withheld" or "failed".
    pub(crate) fn chatbox_state(&self) -> Option<&str> {
        self.chatbox.as_ref().map(|output| output.state.as_str())
    }

    /// What the core says of the speech: "queued", "playing", "not_spoken" or "failed", or
    /// "stopped" ([`Self::stop_speech`]).
    pub(crate) fn speech_state(&self) -> Option<&str> {
        self.speech.as_ref().map(|output| output.state.as_str())
    }

    /// The user stopped the speech while it waited. The core does not say so of the message.
    pub(crate) fn stop_speech(&mut self) {
        if let Some(speech) = self.speech.as_mut().filter(|speech| speech.state == "queued") {
            speech.state = "stopped".into();
        }
    }

    /// The stages measured, as consecutive parts from the origin: which, its start, its length.
    fn segments(&self) -> Vec<(Part, u64, u64)> {
        let mut at: u64 = 0;
        let mut segments = Vec::new();
        for ((_, stage), ms) in STAGES.into_iter().zip(self.stages) {
            if let Some(ms) = ms {
                segments.push((stage, at, ms));
                at = at.saturating_add(ms);
            }
        }
        segments
    }

    /// When the chatbox was reached.
    fn chatbox_at(&self) -> Option<u64> {
        self.chatbox.as_ref().filter(|chatbox| chatbox.state == "sent").and_then(|chatbox| chatbox.at)
    }

    /// The speech that began, with when its first sound was heard.
    fn speech_at(&self) -> Option<(u64, &Reached)> {
        let speech = self.speech.as_ref().filter(|speech| speech.state == "playing")?;
        Some((speech.at?, speech))
    }

    /// The voice changer's round trip where the speech went through it. It is a guide: the recent
    /// median, not this message's own.
    fn conversion(&self) -> Option<(u64, u64)> {
        let (at, speech) = self.speech_at()?;
        Some((at, speech.conversion.filter(|_| speech.converted)?))
    }

    /// When the stages before the outputs were over.
    fn stages_end(&self) -> Option<u64> {
        self.segments().last().map(|(_, start, ms)| start.saturating_add(*ms))
    }

    /// The time until the last output was reached, or the stages' end when nothing went out. All of
    /// it was measured: the voice changer's guide is left out.
    pub(crate) fn measured(&self) -> Option<u64> {
        self.chatbox_at().max(self.speech_at().map(|(at, _)| at)).or(self.stages_end())
    }

    /// When all of it was over, the voice changer's guide included.
    pub fn total(&self) -> Option<u64> {
        let converted = self.conversion().map(|(at, ms)| at.saturating_add(ms));
        self.measured().max(self.stages_end()).max(converted)
    }

    /// The message's way through the app: the stages one after another, then each output's arrival,
    /// then the outputs it did not reach, which say why. A wait of no time is no step.
    pub(crate) fn steps(&self) -> Vec<Step> {
        let step = |part, timing| Step { part, timing };
        let stages = self.segments().into_iter().filter(|(part, _, ms)| *part != Part::Wait || *ms > 0);
        let mut steps: Vec<Step> = stages.map(|(part, at, ms)| step(part, Timing::Took(at, ms))).collect();
        if let Some(at) = self.chatbox_at() {
            steps.push(step(Part::Chatbox, Timing::Reached(at)));
        }
        if let Some((at, speech)) = self.speech_at() {
            if let Some(ms) = speech.synthesis.map(|ms| ms.min(at)) {
                let began = at - ms;
                if let Some(asked) = speech.asked.filter(|asked| *asked < began) {
                    steps.push(step(Part::Queue, Timing::Took(asked, began - asked)));
                }
                steps.push(step(Part::Synthesis, Timing::Took(began, ms)));
            }
            steps.push(step(Part::Speech, Timing::Reached(at)));
        }
        if let Some((at, ms)) = self.conversion() {
            steps.push(step(Part::Conversion, Timing::Guide(at, ms)));
        }
        for (part, output) in [(Part::Chatbox, &self.chatbox), (Part::Speech, &self.speech)] {
            if let Some(output) = output.as_ref().filter(|output| NOT_REACHED.contains(&output.state.as_str())) {
                steps.push(step(part, Timing::NotReached(output.state.clone())));
            }
        }
        steps
    }

    /// The times of the message in words, as the core measured them.
    pub fn rows(&self) -> Vec<FlowRow> {
        self.steps().into_iter().map(|step| FlowRow { label: step.part.label(), value: step.value() }).collect()
    }
}

/// Keeps a trace of the user's own, newest last. One that comes again (its speech started) replaces
/// its earlier copy in place.
pub fn merge_trace(traces: &mut Vec<Trace>, trace: Trace) {
    if !trace.input.own() {
        return;
    }
    match traces.iter_mut().find(|kept| kept.id == trace.id) {
        Some(kept) => *kept = trace,
        None => traces.push(trace),
    }
    if traces.len() > TRACE_KEEP {
        traces.drain(..traces.len() - TRACE_KEEP);
    }
}

/// An output of a lane that is in use: its name and what it carries now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedOutput {
    pub name: String,
    pub detail: String,
}

/// One input, as the section shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneView {
    pub name: String,
    /// Said in place of the outputs' use while the input itself is off.
    pub note: Option<String>,
    pub used: Vec<UsedOutput>,
    /// The outputs not in use, one line for each reason.
    pub unused: Vec<String>,
    /// The latest message of this input, and where its times are counted from.
    pub latest: Option<String>,
    pub origin: Option<String>,
    pub rows: Vec<FlowRow>,
    pub total: Option<String>,
    /// The median of the totals kept, when more than one message was measured.
    pub median: Option<String>,
}

/// The memory of one GPU, in words.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuRow {
    pub name: String,
    /// What the app uses of it, and which of its parts uses how much.
    pub app: String,
    pub parts: Vec<String>,
    /// The whole GPU's use; none for an integrated GPU, which works in system memory.
    pub whole: Option<String>,
    /// The app's share of the GPU's own memory, 0 to 1.
    pub share: Option<f32>,
}

/// What the section shows of the GPUs' memory.
#[derive(Debug, Clone, PartialEq)]
pub enum GpuView {
    /// Not read, or nothing to show: said in words.
    Words(String),
    Rows(Vec<GpuRow>),
}

/// Everything the section shows.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowView {
    pub projects: Option<Projects>,
    /// Empty until the route map has been read.
    pub lanes: Vec<LaneView>,
    /// The voice changer's recent round trip, while it runs.
    pub round_trip: Option<String>,
    pub gpu: GpuView,
}

fn word(list: &str, name: &str) -> String {
    errors::key_in(list, name).filter(|key| key.variables().is_empty()).map_or_else(|| name.to_owned(), |key| key.to_string())
}

/// What an output of the route map does now.
fn output_detail(row: &Value) -> String {
    let named = |name: &str| row.get(name).and_then(Value::as_str).filter(|value| !value.is_empty());
    match row.get("id").and_then(Value::as_str) {
        Some("chatbox") => named("content").map_or_else(|| text::USED.to_string(), |content| word("io_flow.content", content)),
        Some("speech") => {
            let parts = [
                named("content").map(|content| word("io_flow.chat_speech", content)),
                named("language").map(|language| tr!(text::SPEECH_LANGUAGE, language = language).to_string()),
                named("path").map(|path| word("io_flow.speech_path", path)),
            ];
            parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
        }
        Some("live_voice") => {
            let carried = match (named("carried"), named("engine")) {
                (Some("converted"), Some("rvc")) => tr!(text::live::CONVERTED, engine = "RVC").to_string(),
                (Some("converted"), Some("seed-vc")) => tr!(text::live::CONVERTED, engine = "Seed-VC").to_string(),
                (Some("converted"), _) => text::live::CONVERTED_UNKNOWN.to_string(),
                (Some(carried), _) => word("io_flow.live", carried),
                (None, _) => text::USED.to_string(),
            };
            match named("during_speech") {
                Some(during) => [carried, word("io_flow.during_speech", during)].join(" · "),
                None => carried,
            }
        }
        _ => text::USED.to_string(),
    }
}

/// The start of a text, which the panel shows to tell which message its times are of.
fn shortened(text: &str) -> String {
    match text.char_indices().nth(LATEST_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn lane_view(input: Input, lane: &Value, traces: &[Trace]) -> LaneView {
    let outputs = lane.get("outputs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let is_on = |row: &&Value| row.get("on").and_then(Value::as_bool) == Some(true);
    let name_of = |row: &Value| word("io_flow.output", row.get("id").and_then(Value::as_str).unwrap_or_default());
    let used = outputs.iter().filter(is_on).map(|row| UsedOutput { name: name_of(row), detail: output_detail(row) }).collect();
    // The outputs not in use, grouped by why, in the order the reasons first come.
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for row in outputs.iter().filter(|row| !is_on(row)) {
        let reason = row.get("reason").and_then(Value::as_str).unwrap_or_default().to_owned();
        match groups.iter_mut().find(|(kept, _)| *kept == reason) {
            Some((_, names)) => names.push(name_of(row)),
            None => groups.push((reason, vec![name_of(row)])),
        }
    }
    let separator = text::LIST_SEPARATOR.to_string();
    let unused = groups
        .into_iter()
        .map(|(reason, names)| tr!(text::UNUSED, outputs = names.join(&separator), reason = word("io_flow.reason", &reason)).to_string())
        .collect();
    let own: Vec<&Trace> = traces.iter().filter(|trace| trace.input == input).collect();
    let latest = own.last().copied();
    let totals: Vec<u64> = own.iter().filter_map(|trace| trace.total()).collect();
    let lane_on = lane.get("on").and_then(Value::as_bool) != Some(false);
    LaneView {
        name: if input == Input::Chat { text::CHAT } else { text::VOICE }.to_string(),
        note: (input == Input::Voice && !lane_on).then(|| text::MIC_OFF_LANE.to_string()),
        used,
        unused,
        latest: latest.filter(|trace| !trace.text.is_empty()).map(|trace| tr!(text::LATEST_TEXT, text = shortened(&trace.text)).to_string()),
        origin: latest.and_then(Trace::origin_words),
        rows: latest.map(Trace::rows).unwrap_or_default(),
        total: latest.and_then(Trace::total).map(|total| format_ms(Some(total))),
        median: (totals.len() > 1).then(|| tr!(text::MEDIAN, count = totals.len(), value = format_ms(median(&totals))).to_string()),
    }
}

/// The GPUs' memory as the section shows it. An answer that is not one, and a reading left from
/// the last time the section was open, read as "measuring": the new one follows within a poll.
pub fn gpu_view(answer: Option<&Value>) -> GpuView {
    gpu_view_after(answer, Duration::ZERO)
}

/// [`gpu_view`] of an answer taken `since` ago: the reading has aged that much more.
pub fn gpu_view_after(answer: Option<&Value>, since: Duration) -> GpuView {
    let measuring = || GpuView::Words(text::gpu::state::MEASURING.to_string());
    let Some(answer) = answer else { return measuring() };
    let Some(gpus) = answer.get("gpus").and_then(Value::as_array) else { return measuring() };
    let waited = u64::try_from(since.as_millis()).unwrap_or(u64::MAX);
    if answer.get("age_ms").and_then(Value::as_u64).is_some_and(|age| age.saturating_add(waited) > STALE_MS) {
        return measuring();
    }
    match answer.get("state").and_then(Value::as_str) {
        Some("ready") => {}
        Some("unsupported") => return GpuView::Words(text::gpu::state::UNSUPPORTED.to_string()),
        Some("failed") => return GpuView::Words(text::gpu::state::FAILED.to_string()),
        _ => return measuring(),
    }
    let rows: Vec<GpuRow> = gpus.iter().filter_map(gpu_row).collect();
    if rows.is_empty() { GpuView::Words(text::gpu::NONE.to_string()) } else { GpuView::Rows(rows) }
}

/// One GPU's row; none for an integrated GPU the app does not work on, and for a reading that
/// does not say what the app uses.
fn gpu_row(gpu: &Value) -> Option<GpuRow> {
    let name: String = gpu.get("name")?.as_str()?.chars().take(128).collect();
    let app = gpu.get("app")?.as_object()?;
    let sizes = [app.get(PARTS[0])?.as_u64()?, app.get(PARTS[1])?.as_u64()?, app.get(PARTS[2])?.as_u64()?];
    let used_by_app: u64 = sizes.iter().sum();
    let total = gpu.get("total").and_then(Value::as_u64);
    let shared = gpu.get("app_shared").and_then(Value::as_u64).unwrap_or(0);
    let part_keys = [text::gpu::part::SPEECH, text::gpu::part::CONVERSION, text::gpu::part::OTHER];
    let parts = part_keys
        .into_iter()
        .zip(sizes)
        .filter(|(_, size)| *size > 0)
        .map(|(key, size)| key.message().arg("size", format_bytes(Some(size))).to_string())
        .collect();
    let integrated = gpu.get("integrated").and_then(Value::as_bool).unwrap_or_else(|| total.is_none_or(|total| total < INTEGRATED_BELOW));
    match total.filter(|_| !integrated) {
        Some(total) => Some(GpuRow {
            name,
            app: tr!(text::gpu::APP, size = format_bytes(Some(used_by_app))).to_string(),
            parts,
            whole: Some(tr!(text::gpu::WHOLE, used = format_bytes(gpu.get("used").and_then(Value::as_u64)), total = format_bytes(Some(total))).to_string()),
            share: Some((used_by_app as f64 / total as f64).clamp(0.0, 1.0) as f32),
        }),
        // What the app holds on an integrated GPU is in system memory, even the part the firmware
        // sets aside as the GPU's own.
        None if used_by_app > 0 || shared > 0 => Some(GpuRow {
            name,
            app: tr!(text::gpu::APP_SHARED, size = format_bytes(Some(shared + used_by_app))).to_string(),
            parts,
            whole: None,
            share: None,
        }),
        None => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Projects {
    pub default: Project,
    pub active: Option<Project>,
    /// The applied workflow goes on with the local translator in the place of its own.
    pub local_stands_in: bool,
    pub saved: Vec<Project>,
    pub forecast: Vec<String>,
    pub recording: bool,
    pub saving: Option<u64>,
    pub file_updates: Vec<String>,
    pub warning_ids: Vec<u64>,
    pub incomplete: bool,
    pub epoch: u64,
    pub problems: Vec<String>,
    pub preview: Option<(Project, String)>,
    pub prepared: Option<(FileAction, String, u64)>,
    pub busy: bool,
    pub stopping: bool,
    /// Latest StopAll confirmation `(seq, confirmed_stopped)`, independent of `file_notice`.
    pub last_stop: Option<(u64, bool)>,
    pub notice: Option<astarot_i18n::Key>,
    pub setup: Vec<String>,
}

impl Projects {
    /// What to say while the settings have another translator than `item` was saved with.
    pub(crate) fn translator_words(&self, item: &Project) -> Option<astarot_i18n::Key> {
        if item.provider_matches(&self.default) {
            None
        } else if self.local_stands_in && self.active.as_ref().is_some_and(|active| active.id == item.id) {
            Some(text::LOCAL_STANDS_IN)
        } else {
            Some(text::PROVIDER_CHANGED)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileAction {
    DismissNotice,
    Acknowledge(Vec<u64>),
    Confirm(u64),
    CancelDestination,
    Preview(Box<Project>),
    Export(String),
    Import(String),
    Start(Box<Project>, String, u64),
    Recover(String),
}

use astarot_core::controller::messages::plan::workflow::{StartChoice, StartPrompt, StartResult, StopReport, StopState, StopTargets};

pub enum ProjectAction {
    Apply(Box<Project>),
    StopAll,
}

struct Switching {
    _hold: astarot_core::controller::messages::plan::files::FileStartHold,
    action: ProjectAction,
    stop: ProjectStop,
    targets: Option<StopTargets>,
    resources: Option<std::sync::mpsc::Receiver<StopReport>>,
    deadline: Instant,
}

fn measured_total(usage: &Value, app: &Value) -> Option<u64> {
    if usage["state"] != "ready" || usage["age_ms"].as_u64()? > STALE_MS { return None; }
    PARTS.iter().try_fold(0u64, |total, key| total.checked_add(app[*key].as_u64()?))
}

fn measured(usage: &Value) -> String {
    tr!(text::MEASURED, ram = format_bytes(measured_total(usage, &usage["ram"]["app"])),
        vram = format_bytes(measured_total(usage, &usage["vram"]["memory"]["app"]))).to_string()
}

fn forecast(outlook: Option<Outlook>) -> Vec<String> {
    use astarot_i18n::keys::resource_forecast::cpu_level;
    let Some(outlook) = outlook else { return vec![text::UNKNOWN_LOAD.to_string()] };
    let during = outlook.budget().in_use();
    let after = outlook.after_stop;
    let cpu = outlook.predictions.iter().zip(outlook.on).filter_map(|(p,on)| on.then_some(p.cpu)).max();
    let level = match cpu {
        Some(CpuLoad::Heavy) => cpu_level::HEAVY,
        Some(CpuLoad::Medium) => cpu_level::MEDIUM,
        Some(CpuLoad::Light) => cpu_level::LIGHT,
        None => text::IDLE_CPU,
    };
    let size = |v| format_bytes((v != 0).then_some(v));
    vec![
        tr!(text::DURING, ram = size(during.ram), vram = size(during.vram), cpu = level.to_string()).to_string(),
        tr!(text::AFTER, ram = size(after.ram), vram = size(after.vram)).to_string(),
        tr!(text::LIMITS, ram = format_bytes(outlook.ram_limit), vram = format_bytes(outlook.vram_limit)).to_string(),
        text::UNKNOWN_LOAD.to_string(),
    ]
}

/// What a save that failed asks of the user.
fn save_failure(error: &std::io::Error) -> astarot_i18n::Key {
    use std::io::ErrorKind::{QuotaExceeded, StorageFull, WouldBlock};
    match error.kind() {
        // Another write in the settings folder took longer than a save waits for it.
        WouldBlock => text::SAVE_BUSY,
        StorageFull | QuotaExceeded => text::SAVE_FULL,
        _ => text::SAVE_FAILED,
    }
}

/// Whether the answer to a command says that it failed.
pub(crate) fn is_failure(answer: astarot_i18n::Key) -> bool {
    matches!(answer, text::STOP_FAILED | text::SAVE_FAILED | text::SAVE_BUSY | text::SAVE_FULL | text::INVALID_PROJECT
        | text::FILE_ERROR | text::SHARE_FAILED | text::IMPORT_FAILED | text::RECOVERY_FAILED)
}

fn prepare_destination(action: FileAction) -> FileResult {
    let parent = match &action {
        FileAction::Start(_, path, _) => std::path::Path::new(path),
        FileAction::Export(path) => files::export_parent(path.as_ref()),
        _ => return FileResult::Prepared(None),
    };
    FileResult::Prepared(files::Destination::prepare(parent).ok().map(|folder| (action, folder)))
}

enum FileResult {
    Prepared(Option<(FileAction, files::Destination)>),
    Started(bool),
    Imported(Option<Box<Project>>),
    Exported(bool),
    Recovered(std::io::Result<files::Recovery>),
}

/// The flow over a [`CoreLink`]: reads the route map and the GPUs' memory while its section is
/// open, and keeps the traces the core sends.
#[derive(Default)]
pub struct IoFlow {
    library: Option<Vec<Project>>,
    library_read: Option<Instant>,
    preview: Option<(Project, String)>,
    problems: Vec<String>,
    setup: Vec<String>,
    recovery: Vec<String>,
    prepared: Option<(FileAction, files::Destination)>,
    confirmation: u64,
    file_job: Option<std::sync::mpsc::Receiver<FileResult>>,
    file_notice: Option<astarot_i18n::Key>,
    estimates: Vec<String>,
    switching: Option<Switching>,
    prompt: Option<Box<StartPrompt>>,
    pub stop_report: Option<StopReport>,
    /// A Stop all of this flow ended after a later stop had begun elsewhere.
    overtaken: bool,
    /// What the workflow that this flow turned on last is to start.
    starts: Option<InputStarts>,
    notice: Option<astarot_i18n::Key>,
    flow: Option<Value>,
    flow_read: RequestSlot,
    flow_asked: Option<Instant>,
    gpu: Option<Value>,
    gpu_read: RequestSlot,
    gpu_asked: Option<Instant>,
    /// When the reading of the GPUs' memory was taken: it ages on from then.
    gpu_taken: Option<Instant>,
    traces: Vec<Trace>,
    /// The last line of the core read ([`CoreLink::pushes_since`]).
    seq: u64,
}

/// The inputs to start for a workflow that the user turned on (decision of 2026-12-24). They start
/// once, and only while nothing was started or stopped after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InputStarts {
    /// [`Core::delivery_epoch`](astarot_core::controller::Core::delivery_epoch) once it was on.
    pub epoch: u64,
    pub inputs: Vec<Feature>,
}

impl InputStarts {
    /// The inputs to start now, once. `waiting` stays until the inputs [can be asked
    /// for](Self::can_ask), and goes with the first start or stop after it. The caller holds the
    /// stops.
    pub(crate) fn due(waiting: &mut Option<Self>, epoch: u64, can_ask: bool) -> Option<Vec<Feature>> {
        let _overtaken = waiting.take_if(|starts| starts.epoch != epoch);
        waiting.take_if(|_| can_ask).map(|starts| starts.inputs)
    }

    /// Whether the core has said what each input misses, and would not refuse one because the
    /// speech recognition server of the workflow before it is still ending.
    pub(crate) fn can_ask(core: &Core, switches: &FeatureSwitches) -> bool {
        switches.is_known() && !core.speech_servers().recognition_ending()
    }
}

/// How the last stop ended, for every surface that can ask for one: the desktop's windows and the
/// panel inside VR each have an [`IoFlow`] of their own. A stop that one of them could not confirm
/// is no less unsure on the others.
///
/// A stop is named by the epoch it began ([`ProjectStop::epoch`]). Only the one that began last
/// tells how it ended: what an earlier one could not confirm says nothing about what runs now.
#[derive(Debug, Default)]
pub(crate) struct LastStop(std::sync::Mutex<Stops>);

#[derive(Debug, Default)]
struct Stops {
    begun: u64,
    begun_at: Option<Instant>,
    ended: Option<(u64, bool)>,
    /// When the last one that is confirmed began.
    silent_from: Option<Instant>,
}

impl LastStop {
    fn stops(&self) -> std::sync::MutexGuard<'_, Stops> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `(epoch, confirmed)`, until a workflow was started since.
    pub fn get(&self) -> Option<(u64, bool)> {
        self.stops().ended
    }

    pub fn began(&self, epoch: u64) {
        let mut stops = self.stops();
        if epoch > stops.begun {
            stops.begun = epoch;
            stops.begun_at = Some(Instant::now());
        }
    }

    /// When the last stop that is confirmed began: what waited to be read aloud then is not read
    /// any more.
    pub fn silent_from(&self) -> Option<Instant> {
        self.stops().silent_from
    }

    /// Whether this is what there is to tell: false once a later stop began.
    pub fn ended(&self, epoch: u64, confirmed: bool) -> bool {
        let mut stops = self.stops();
        let last = stops.begun == epoch;
        if last {
            stops.ended = Some((epoch, confirmed));
            if confirmed {
                stops.silent_from = stops.begun_at;
            }
        }
        last
    }

    /// The workflow that the stop of `epoch` made way for runs.
    fn superseded(&self, epoch: u64) {
        let mut stops = self.stops();
        if stops.begun == epoch {
            stops.ended = None;
        }
    }
}

fn file_gap_warnings(status: &files::FileStatus) -> Vec<String> {
    status.gaps.iter().map(|(name, ms)| {
        if status.no_audio.contains(name) {
            text::FILE_NO_AUDIO.to_string()
        } else if status.partial.contains(name) {
            tr!(text::FILE_PARTIAL_WAV, file = name).to_string()
        } else {
            tr!(text::FILE_GAP, file = name, ms = *ms).to_string()
        }
    }).chain(status.finalize_failed.iter().map(|name| {
        tr!(text::FILE_FINALIZE_FAILED, file = name).to_string()
    })).collect()
}

impl IoFlow {
    pub fn new() -> Self {
        Self::default()
    }

    fn background(&mut self, work: impl FnOnce() -> FileResult + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.file_job = Some(rx);
        // A failed spawn or a panic disconnects the receiver.
        let _ = std::thread::Builder::new().name("plan-io".into()).spawn(move || {
            let _ = tx.send(work());
        });
    }

    pub(crate) fn files_pending(&self) -> bool {
        self.file_job.is_some()
    }

    pub(crate) fn poll_files(&mut self) -> Option<Project> {
        use std::sync::mpsc::TryRecvError;
        let result = self.file_job.as_ref()?.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return None;
        }
        self.file_job = None;
        self.file_notice = match result {
            Ok(FileResult::Prepared(Some(prepared))) => {
                self.confirmation += 1;
                self.prepared = Some(prepared);
                None
            }
            Ok(FileResult::Started(true)) => None,
            Ok(FileResult::Imported(project)) => {
                self.library = None;
                self.file_notice = Some(if project.is_some() { text::IMPORT_OK } else { text::IMPORT_FAILED });
                return project.map(|p| *p);
            }
            Ok(FileResult::Exported(ok)) => Some(if ok { text::SHARE_OK } else { text::SHARE_FAILED }),
            Ok(FileResult::Recovered(Ok(files::Recovery { names, incomplete }))) => {
                self.recovery = names.into_iter().map(|name| tr!(text::FILE_PART, name = name).to_string()).collect();
                if incomplete { Some(text::RECOVERY_FAILED) } else { self.recovery.is_empty().then_some(text::FILE_NONE) }
            }
            Ok(FileResult::Recovered(Err(_))) => Some(text::RECOVERY_FAILED),
            _ => Some(text::FILE_ERROR),
        };
        None
    }

    fn confirm_destination(&mut self, id: u64) -> Option<(FileAction, files::Destination)> {
        if id != self.confirmation { return None; }
        self.prepared.take()
    }

    pub fn files(&mut self, controller: &RealtimeController, action: FileAction) {
        let core = controller.backend().core().clone();
        if action == FileAction::DismissNotice {
            self.file_notice = None;
            if self.switching.is_none() { self.notice = None; }
            self.recovery.clear();
            return;
        }
        if let FileAction::Acknowledge(ids) = &action {
            return core.acknowledge_file_warnings(ids);
        }
        if self.files_pending() {
            return;
        }
        self.file_notice = None;
        self.recovery.clear();
        if self.stop_notice().is_none() { self.notice = None; }
        if !matches!(action, FileAction::Confirm(_)) {
            self.prepared = None;
        }
        match action {
            FileAction::DismissNotice | FileAction::CancelDestination | FileAction::Acknowledge(_) => {}
            FileAction::Import(path) => {
                let name = text::SHARE_NAME.to_string();
                self.preview = None;
                self.background(move || FileResult::Imported(core.import_plan(path.as_ref(), name).ok().map(Box::new)));
            }
            FileAction::Preview(p) => {
                self.preview = core.shared_plan(&p).ok().map(|json| (*p, json));
                if self.preview.is_none() {
                    self.file_notice = Some(text::SHARE_FAILED);
                }
            }
            FileAction::Export(_) | FileAction::Start(..) => {
                self.background(move || prepare_destination(action));
            }
            FileAction::Confirm(id) => match self.confirm_destination(id) {
                Some((FileAction::Export(path), folder)) => {
                    let preview = self.preview.take();
                    self.background(move || {
                        FileResult::Exported(preview.is_some_and(|(p, json)| {
                            core.export_plan_at(&p, &json, path.as_ref(), &folder).is_ok()
                        }))
                    });
                }
                Some((FileAction::Start(p, path, epoch), folder)) if !core.file_status().stopping => {
                    self.background(move || FileResult::Started(core.start_files_at(&p, path.as_ref(), epoch, &folder).is_ok()));
                }
                _ => self.file_notice = Some(text::FILE_ERROR),
            },
            FileAction::Recover(path) => {
                self.recovery.clear();
                self.background(move || {
                    FileResult::Recovered(files::unfinished(path.as_ref()))
                });
            }
        }
    }

    pub fn save(&mut self, controller: &RealtimeController, project: Project) -> Option<Project> {
        self.file_notice = None;
        let result = controller.backend().core().save_project(project);
        self.library = None;
        self.notice = Some(result.as_ref().map_or_else(save_failure, |_| text::SAVED));
        result.ok()
    }

    /// All start surfaces use the same confirmation and stop-before-commit sequence.
    pub fn start_workflow(&mut self, controller: &RealtimeController, draft: Project,
        answer: Option<(&StartPrompt, StartChoice)>) -> std::io::Result<StartResult> {
        if self.switching.is_some() { return Err(std::io::ErrorKind::WouldBlock.into()); }
        let core = controller.backend().core();
        // The answer is for what runs now. Another screen can start or stop something before the
        // stop below, and that one was not asked about.
        let since = core.delivery_epoch();
        let result = core.start_workflow(draft, answer)?;
        if let StartResult::Ready(candidate) = &result {
            self.library = None;
            self.begin_switch(controller, ProjectAction::Apply(candidate.clone()), Some(since));
        }
        Ok(result)
    }

    pub(crate) fn stopping_all(&self) -> bool {
        self.switching.as_ref().is_some_and(|s| matches!(s.action, ProjectAction::StopAll))
    }

    pub fn switch(&mut self, controller: &RealtimeController, action: ProjectAction) {
        if let ProjectAction::Apply(project) = action {
            match self.start_workflow(controller, *project, None) {
                Ok(StartResult::Confirm(prompt)) if !prompt.dirty => self.prompt = Some(prompt),
                Ok(StartResult::Ready(_)) => (),
                _ => {
                    self.notice = Some(text::INVALID_PROJECT);
                    self.library = None;
                }
            }
        } else {
            self.prompt = None;
            if !self.stopping_all() {
                self.begin_switch(controller, action, None);
            }
        }
    }

    pub(crate) fn confirm_switch(&mut self, ui: &mut cpui::Ui<'_>, theme: &segal_cpui::SegalTheme,
        controller: &RealtimeController, requested: bool) {
        const KEY: &str = "workflow-switch";
        if requested && self.prompt.is_some() { ui.open_dialog(KEY); }
        if !ui.is_dialog_open(KEY) { return; }
        let Some(prompt) = self.prompt.take() else { ui.close_dialog(KEY); return };
        let name = |p: &Project| if p.id == 0 { text::PROJECT_DEFAULT.to_string() } else { p.name.clone() };
        let Some(before) = &prompt.stopping else { ui.close_dialog(KEY); return };
        let detail = tr!(text::SWITCH_WORKFLOW, before = name(before), after = name(&prompt.starting)).to_string();
        if crate::confirm::ask(ui, theme, KEY, &text::APPLY_PLAN.to_string(), Some(&detail), &text::APPLY_PLAN.to_string()) {
            if self.start_workflow(controller, prompt.starting.clone(), Some((&prompt, StartChoice::UseSaved))).is_err() {
                self.notice = Some(text::INVALID_PROJECT);
                self.library = None;
            }
            ui.waker().wake();
        } else if ui.is_dialog_open(KEY) {
            self.prompt = Some(prompt);
        }
    }

    /// With `since`, it does nothing once something was started or stopped after that epoch.
    fn begin_switch(&mut self, controller: &RealtimeController, action: ProjectAction, since: Option<u64>) {
        self.file_notice = None;
        let core = controller.backend().core();
        let refused = matches!(&action, ProjectAction::Apply(project) if !core.can_select_project(project));
        let hold = core.hold_file_starts();
        let Some(stop) = (!refused).then(|| controller.stop_project(since)).flatten() else {
            self.notice = Some(text::INVALID_PROJECT);
            self.library = None;
            return;
        };
        controller.last_stop().began(stop.epoch());
        let deadline = Instant::now() + ProjectStop::TIMEOUT;
        let targets = matches!(action, ProjectAction::StopAll)
            .then(|| core.workflow_stop_targets(stop.epoch(), Some(deadline)));
        // Apply also stops routes, but never produces a five-target StopAll report.
        self.stop_report = None;
        let resources = targets.map(|targets| {
            let (tx, rx) = std::sync::mpsc::channel();
            let core = core.clone();
            let _ = std::thread::Builder::new().name("workflow-stop".into()).spawn(move || {
                let _ = tx.send(core.stop_workflow_targets(targets));
            });
            rx
        });
        self.switching =
            Some(Switching { _hold: hold, action, stop, targets, resources, deadline });
        self.notice = Some(text::STOPPING);
    }

    /// A VR stop must not report idle before all its requests succeed.
    pub fn stop_notice(&self) -> Option<astarot_i18n::Key> {
        self.notice.filter(|key| *key == text::STOPPING || *key == text::STOP_FAILED)
    }

    /// Whether a workflow is on its way on or off.
    pub(crate) fn switching(&self) -> bool {
        self.switching.is_some()
    }

    /// Whether the last start was refused. How the last stop ended is for all to tell
    /// ([`LastStop`]).
    pub(crate) fn refused(&self) -> bool {
        self.notice == Some(text::INVALID_PROJECT)
    }

    /// Whether a start waits for the answer to its question.
    pub(crate) fn asks(&self) -> bool {
        self.prompt.is_some()
    }

    /// Whether a Stop all of this flow has ended without anything to tell, because a later start or
    /// stop from elsewhere took its place. Told once.
    pub(crate) fn take_overtaken(&mut self) -> bool {
        std::mem::take(&mut self.overtaken)
    }

    /// What the workflow that was just turned on is to start. Told once. The surface that turned it
    /// on starts them, by the rules of its own switches.
    pub(crate) fn take_starts(&mut self) -> Option<InputStarts> {
        self.starts.take()
    }

    /// Takes back the question before a start that was not answered, and what was said of the last
    /// start.
    pub(crate) fn forget_question(&mut self) {
        self.prompt = None;
        if self.switching.is_none() {
            self.notice = None;
        }
    }

    pub fn finish_switch(&mut self, controller: &RealtimeController) -> bool {
        let Some(mut change) = self.switching.take() else { return false };
        let core = controller.backend().core();
        use crate::core_link::talk_ai::Phase;
        let talk = controller.link().talk_ai();
        if let Some(rx) = change.resources.as_ref() {
            use std::sync::mpsc::TryRecvError;
            self.stop_report = Some(match rx.try_recv() {
                Ok(report) => report,
                Err(TryRecvError::Empty) if Instant::now() < change.deadline => {
                    self.switching = Some(change);
                    return true;
                }
                Err(_) => StopReport::default(),
            });
            change.resources = None;
        }
        let progress = change.stop.poll(controller.link(), change.deadline, &talk);
        let stops = controller.last_stop();
        let epoch = change.stop.epoch();
        let all = matches!(change.action, ProjectAction::StopAll);
        // Whether the end of the stop is told. `None`: the workflow it made way for has the word.
        let mut told = None;
        self.notice = Some(match progress {
            StopProgress::Waiting => {
                self.switching = Some(change);
                return true;
            }
            StopProgress::Failed => {
                if all && (core.active_features().contains(&true) || core.talk_ai_active() || core.saving_files() || core.recording_phrase())
                {
                    self.stop_report.get_or_insert_default().routes = StopState::StillRunning;
                }
                told = Some(stops.ended(epoch, false));
                text::STOP_FAILED
            }
            // Stop all also ends file saving, and the core confirms it only once the files are closed.
            // Past the deadline `poll` reports the failure.
            StopProgress::Confirmed(_) if !controller.mic_stopped()
                || all && !core.file_status().finalizing.is_empty() =>
            {
                self.switching = Some(change);
                return true;
            }
            StopProgress::Confirmed(epoch) => {
                let stopped = matches!(talk.phase, Phase::Idle | Phase::Failed)
                    && !core.active_features().contains(&true) && !core.recording_phrase() && !core.talk_ai_active() && !core.saving_files();
                let complete = if let Some(targets) = change.targets {
                    let report = self.stop_report.get_or_insert_default();
                    report.routes = if !stopped { StopState::StillRunning }
                        else if core.finish_workflow_stop(epoch) { StopState::Stopped }
                        else { StopState::Unconfirmed };
                    core.recheck_workflow_stop(targets, report);
                    report.complete()
                } else { stopped };
                if !complete {
                    told = Some(stops.ended(epoch, false));
                    text::STOP_FAILED
                } else if let ProjectAction::Apply(candidate) = change.action {
                    let inputs = crate::node_graph::recorded_inputs(&candidate);
                    if core.activate_workflow(*candidate, epoch) {
                        // Turning it on is the one step after the stop.
                        self.starts = Some(InputStarts { epoch: epoch.wrapping_add(1), inputs });
                        // What runs now supersedes the old warning. It must not acknowledge a
                        // StopAll or authorize recovery.
                        stops.superseded(epoch);
                        text::APPLIED
                    } else {
                        text::INVALID_PROJECT
                    }
                } else {
                    told = Some(stops.ended(epoch, true));
                    text::STOPPED
                }
            }
        });
        if told == Some(false) {
            (self.notice, self.stop_report, self.overtaken) = (None, None, all);
        }
        self.flow_asked = None;
        false
    }

    pub fn projects(&mut self, controller: &RealtimeController, open: bool, refresh: bool) -> Projects {
        let core = controller.backend().core();
        if open && (refresh || self.library.is_none()) {
            use astarot_core::controller::audio_devices::Source;
            self.setup.clear();
            for (source, key) in [(Source::Mic, text::FILE_MISSING_MIC), (Source::Speaker, text::FILE_MISSING_SPEAKER)] {
                if core.audio_devices().selected(source).is_none() {
                    self.setup.push(key.to_string());
                }
            }
            self.problems.clear();
            use astarot_i18n::keys::node_graph::sidebar;
            let (saved, broken, error) = core.workflow_library();
            self.library = Some(saved);
            self.library_read = Some(Instant::now());
            if error.is_some() {
                self.problems.push(sidebar::UNREADABLE.to_string());
            }
            for id in broken {
                self.problems.push(tr!(sidebar::BROKEN, id = id).to_string());
            }
            let outlook = core.resource_outlook();
            let usage = core.resource_usage();
            self.estimates = forecast(outlook);
            self.estimates.insert(0, measured(&usage));
        }
        let mut problems = self.problems.clone();
        problems.extend(self.recovery.iter().cloned());
        let status = core.file_status();
        let gap_warnings = file_gap_warnings(&status);
        let incomplete = !gap_warnings.is_empty();
        let mut file_updates = Vec::new();
        for n in status.finalizing {
            file_updates.push(tr!(text::FILE_FINISHING, n = n).to_string());
        }
        if !status.relocated.is_empty() {
            file_updates.push(text::FILE_LOCATION_CHECK.to_string());
        }
        for (n, path) in status.relocated {
            let file = path.to_string_lossy().into_owned();
            problems.push(tr!(text::FILE_LOCATION, n = n, file = file).to_string());
        }
        if status.active.is_none() && file_updates.is_empty() && !incomplete && let Some(&n) = status.finished.last() {
            file_updates.push(tr!(text::FILE_FINISHED, n = n).to_string());
        }
        for file in status.cleanup {
            problems.push(tr!(text::FILE_CLEANUP, file = file).to_string());
        }
        problems.extend(gap_warnings);
        Projects {
            saving: status.active,
            file_updates,
            warning_ids: status.warning_ids,
            incomplete,
            epoch: core.delivery_epoch(),
            problems,
            preview: self.preview.clone(),
            prepared: self.prepared.as_ref().map(|(action, folder)| {
                (action.clone(), folder.resolved().display().to_string(), self.confirmation)
            }),
            default: core.default_project(),
            active: core.active_project(),
            local_stands_in: core.local_stands_in(),
            saved: self.library.clone().unwrap_or_default(),
            forecast: self.estimates.clone(),
            recording: core.recording_phrase(),
            busy: status.stopping || self.switching.is_some() || self.files_pending(),
            stopping: status.stopping || self.switching.is_some(),
            last_stop: controller.last_stop().get(),
            notice: self.stop_notice().or(self.file_notice).or(self.notice),
            setup: self.setup.clone(),
        }
    }

    // The graph can be open without the control panel polling the route map.
    pub(crate) fn library_refresh_due(&self, now: Instant) -> bool {
        self.library.is_none() || self.library_read.is_none_or(|at| now.saturating_duration_since(at) >= FLOW_EVERY)
    }

    pub fn refresh_due(&self, now: Instant) -> bool {
        self.flow_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= FLOW_EVERY)
    }

    /// Once a frame of the panel. Keeps the traces that came, whether the section is open or
    /// not, so that it has the latest message when it is opened. Asks the core for the route
    /// map and the GPUs' memory only while the section is open and the core is ready. Returns
    /// how long until the next read is due.
    pub fn poll(&mut self, link: &CoreLink, now: Instant, open: bool) -> Option<Duration> {
        for push in link.pushes_since(self.seq) {
            self.seq = push.seq;
            if push.endpoint == ENDPOINT_TRACE
                && push.status == 200
                && let Some(trace) = Trace::parse(&push.result)
            {
                merge_trace(&mut self.traces, trace);
            }
        }
        if let Some(reply) = self.flow_read.poll(link)
            && let Ok(flow) = reply.outcome
        {
            self.flow = Some(flow).filter(Value::is_object);
        }
        if let Some(reply) = self.gpu_read.poll(link)
            && let Ok(gpu) = reply.outcome
        {
            self.gpu = Some(gpu);
            self.gpu_taken = Some(now);
        }
        if !open || !link.is_ready() {
            self.forget();
            return None;
        }
        let due = |asked: Option<Instant>, every: Duration| asked.is_none_or(|asked| now.saturating_duration_since(asked) >= every);
        if due(self.flow_asked, FLOW_EVERY) {
            self.flow_asked = Some(now);
            if !self.flow_read.is_pending() {
                self.flow_read.send(link, &endpoint::get_data("io_flow"), None);
            }
        }
        if due(self.gpu_asked, GPU_EVERY) {
            self.gpu_asked = Some(now);
            if !self.gpu_read.is_pending() {
                self.gpu_read.send(link, &endpoint::get_data("gpu_memory"), None);
            }
        }
        let wait = |asked: Option<Instant>, every: Duration| asked.map_or(Duration::ZERO, |asked| (asked + every).saturating_duration_since(now));
        Some(wait(self.flow_asked, FLOW_EVERY).min(wait(self.gpu_asked, GPU_EVERY)))
    }

    pub(crate) fn refresh_library(&mut self) {
        self.library = None;
    }

    /// Drops what was read of the routes and the GPUs' memory and the reads on their way, as
    /// when the section closes: nothing read before is shown as new later. The times of the
    /// messages are kept. Called also when the whole panel closes.
    pub fn forget(&mut self) {
        self.library = None;
        self.flow_read.cancel();
        self.gpu_read.cancel();
        self.flow = None;
        self.gpu = None;
        self.flow_asked = None;
        self.gpu_asked = None;
        self.gpu_taken = None;
    }

    /// What the section shows now.
    pub fn view(&self) -> FlowView {
        let lanes = self.flow.as_ref().map_or_else(Vec::new, |flow| {
            Input::OWN.into_iter().filter_map(|input| Some(lane_view(input, flow.get(input.id()).filter(|lane| lane.is_object())?, &self.traces))).collect()
        });
        let round_trip = self.flow.as_ref().and_then(|flow| flow.get("conversion_round_trip_ms")).and_then(Value::as_u64);
        FlowView { projects: None, lanes, round_trip: round_trip.map(|ms| tr!(text::CONVERSION_LIVE, ms = ms).to_string()), gpu: gpu_view_after(self.gpu.as_ref(), self.gpu_taken.map_or(Duration::ZERO, |taken| taken.elapsed())) }
    }

    /// The traces kept, newest last.
    pub fn traces(&self) -> &[Trace] {
        &self.traces
    }

    /// Takes the core's answers and a trace as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, flow: Option<Value>, gpu: Option<Value>, traces: &[Value]) {
        self.flow = flow;
        self.gpu = gpu;
        for trace in traces.iter().filter_map(Trace::parse) {
            merge_trace(&mut self.traces, trace);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_inputs_of_a_workflow_start_once_and_never_after_a_later_start_or_stop() {
        let mic = || Some(InputStarts { epoch: 7, inputs: vec![Feature::MicInput] });
        let mut waiting = mic();
        assert_eq!(InputStarts::due(&mut waiting, 7, false), None);
        assert_eq!(waiting, mic(), "the core has not said yet what they miss");
        assert_eq!(InputStarts::due(&mut waiting, 7, true), Some(vec![Feature::MicInput]));
        assert_eq!(InputStarts::due(&mut waiting, 7, true), None);
        for known in [false, true] {
            let mut waiting = mic();
            assert_eq!((InputStarts::due(&mut waiting, 8, known), waiting), (None, None), "{known}");
        }
    }

    #[test]
    fn a_save_that_found_no_room_asks_for_space() {
        // The system's codes for a full disk and for a quota used up.
        for code in if cfg!(windows) { [112, 1295] } else { [28, 122] } {
            assert_eq!(save_failure(&std::io::Error::from_raw_os_error(code)), text::SAVE_FULL, "{code}");
        }
    }

    #[test]
    fn recording_warnings_distinguish_playable_absent_and_unfinished_files() {
        let status = files::FileStatus {
            gaps: vec![("saved.wav".into(), 1), ("absent.wav".into(), 2), ("broken.wav".into(), 3)],
            partial: vec!["saved.wav".into()],
            finalize_failed: vec!["complete.wav.part".into()],
            no_audio: vec!["absent.wav".into()],
            ..Default::default()
        };
        for (language, playable, absent, unfinished) in [
            ("en", "play", "did not create", "Incomplete"),
            ("ja", "再生できます", "作成しませんでした", "未完了"),
        ] {
            let _language = astarot_i18n::testing::use_language(language);
            let warnings = file_gap_warnings(&status);
            assert!(warnings[3].contains("complete.wav.part"));
            assert!(!warnings[3].contains("missing") && !warnings[3].contains("欠け"));
            assert!(warnings[0].contains("saved.wav") && warnings[0].contains(playable));
            assert!(warnings[1].contains(absent) && !warnings[1].contains("absent.wav"));
            assert!(warnings[2].contains("broken.wav") && warnings[2].contains(unfinished));
            assert!(!text::FILE_INCOMPLETE.to_string().to_lowercase().contains(&unfinished.to_lowercase()));
            println!("{language} {} {warnings:?}", text::FILE_INCOMPLETE);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn recovery_shows_no_unfinished_files_after_saving_in_a_write_only_folder() {
        use std::fs;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let _language = astarot_i18n::testing::use_language("ja");
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        let uid = path.metadata().unwrap().uid();
        fs::set_permissions(path, fs::Permissions::from_mode(0o300)).unwrap();
        // A completed save leaves its final file and an empty private directory.
        let parts = path.join(format!(".astarot-parts-{uid}"));
        fs::create_dir(&parts).unwrap();
        fs::set_permissions(&parts, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(path.join("astarot-test.txt"), b"done").unwrap();
        let result = files::unfinished(path);
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();

        let mut flow = IoFlow::new();
        let (tx, rx) = std::sync::mpsc::channel();
        flow.file_job = Some(rx);
        assert!(tx.send(FileResult::Recovered(result)).is_ok());
        flow.poll_files();
        assert!(flow.recovery.is_empty());
        assert_eq!(flow.file_notice.unwrap().to_string(), "検索した場所に未完了のファイルはありません。名前が変わったサブフォルダーは検索していません。");
    }

    #[test]
    fn destination_confirmation_is_single_use_and_cannot_authorize_a_later_check() {
        let mut flow = IoFlow::new();
        for name in ["first.json", "second.json"] {
            let (tx, rx) = std::sync::mpsc::channel();
            flow.file_job = Some(rx);
            assert!(tx.send(prepare_destination(FileAction::Export(name.into()))).is_ok());
            flow.poll_files();
        }
        assert!(flow.confirm_destination(1).is_none());
        let (action, _) = flow.confirm_destination(2).unwrap();
        assert_eq!(action, FileAction::Export("second.json".into()));
        assert!(flow.confirm_destination(2).is_none());
    }

    #[test]
    fn recovery_shows_legacy_candidates_alongside_a_private_folder_error() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut flow = IoFlow::new();
        let (tx, rx) = std::sync::mpsc::channel();
        flow.file_job = Some(rx);
        let recovery = files::Recovery { names: vec!["astarot-old.txt.part".into()], incomplete: true };
        assert!(tx.send(FileResult::Recovered(Ok(recovery))).is_ok());
        flow.poll_files();
        assert!(flow.file_notice == Some(text::RECOVERY_FAILED));
        assert!(flow.recovery[0].contains("astarot-old.txt.part"));
    }

    fn headless(dir: &std::path::Path) -> std::sync::Arc<RealtimeController> {
        use astarot_core::config::{Environment, Platform, secrets::MemoryStore};
        std::fs::write(
            dir.join("config.json"),
            r#"{"OSC_QUERY":false,"CHECK_SOFTWARE_UPDATES":false,"SEND_MESSAGE_TO_VRC":false}"#,
        )
        .unwrap();
        let mut options = astarot_core::backend::Options::new(Environment {
            version: "test".into(),
            state_dir: dir.into(),
            app_dir: dir.into(),
            data_dir: dir.into(),
            platform: Platform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        options.services.secret_store = std::sync::Arc::new(|_| MemoryStore::new());
        options.services.ops.telemetry_forced_off = std::sync::Arc::new(|| true);
        options.services.vr.runtime = std::sync::Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
        options.services.vr.steamvr_install = None;
        let controller = RealtimeController::start(
            options,
            Err(astarot_overlay::OverlayError::Unsupported("headless test")),
        );
        assert!(controller.wait_ready(ProjectStop::TIMEOUT));
        controller
    }

    #[test]
    fn only_the_stop_that_began_last_tells_how_it_ended() {
        let stops = LastStop::default();
        stops.began(1);
        assert!(stops.ended(1, false));
        assert_eq!(stops.get(), Some((1, false)));
        assert_eq!(stops.silent_from(), None, "it may still be read");
        let before = Instant::now();
        // Two begin on two threads, and the later one is heard of first.
        stops.began(3);
        stops.began(2);
        assert!(!stops.ended(2, false));
        stops.superseded(2);
        assert_eq!(stops.get(), Some((1, false)), "neither its failure nor its start counts");
        let after = Instant::now();
        assert!(stops.ended(3, true));
        assert_eq!(stops.get(), Some((3, true)));
        assert!(stops.silent_from().is_some_and(|from| before <= from && from <= after), "since it began");
        stops.superseded(3);
        assert_eq!(stops.get(), None);
    }

    #[test]
    fn a_start_that_something_else_overtook_stops_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let controller = headless(dir.path());
        let core = controller.backend().core();
        let before = core.delivery_epoch();
        let now = core.revoke_delivery();
        let mut flow = IoFlow::new();
        flow.begin_switch(&controller, ProjectAction::Apply(Box::new(core.default_project())), Some(before));
        assert!(flow.refused() && !flow.switching());
        assert_eq!((core.delivery_epoch(), core.file_status().stopping), (now, false));
        controller.shutdown();
    }

    #[test]
    fn a_stop_all_that_a_later_start_overtook_tells_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let controller = headless(dir.path());
        let core = controller.backend().core();
        let (mut first, mut later) = (IoFlow::new(), IoFlow::new());
        first.switch(&controller, ProjectAction::StopAll);
        later.switch(&controller, ProjectAction::Apply(Box::new(core.default_project())));
        let finish = |flow: &mut IoFlow| {
            let deadline = Instant::now() + ProjectStop::TIMEOUT * 2;
            while flow.finish_switch(&controller) {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        };
        finish(&mut later);
        assert!(later.notice == Some(text::APPLIED) && core.running_workflow().is_some());
        finish(&mut first);
        assert_eq!(controller.last_stop().get(), None, "what it could not confirm is over");
        assert!(first.notice.is_none() && first.stop_report.is_none());
        assert!(first.take_overtaken() && !first.take_overtaken() && !later.take_overtaken());
        controller.shutdown();
    }

    #[test]
    fn expired_project_stop_reports_failure_and_releases_the_pending_switch() {
        let dir = tempfile::tempdir().unwrap();
        let controller = headless(dir.path());
        let mut flow = IoFlow::new();
        flow.switch(&controller, ProjectAction::StopAll);
        assert!(flow.stop_notice() == Some(text::STOPPING));
        flow.switching.as_mut().unwrap().deadline = Instant::now();
        assert!(!flow.finish_switch(&controller));
        assert!(flow.stop_notice() == Some(text::STOP_FAILED));
        let epoch = || controller.backend().core().delivery_epoch();
        assert_eq!(controller.last_stop().get(), Some((epoch(), false)));
        assert!(flow.switching.is_none());

        // Switching only stops routes. Never reuse a previous five-target report,
        // even if this switch also fails before committing the project.
        let apply = || ProjectAction::Apply(Box::new(controller.backend().core().default_project()));
        assert!(flow.stop_report.is_some());
        flow.begin_switch(&controller, apply(), None);
        assert!(flow.stop_report.is_none());
        flow.switching.as_mut().unwrap().deadline = Instant::now();
        assert!(!flow.finish_switch(&controller));
        assert_eq!(controller.last_stop().get(), Some((epoch(), false)));
        assert!(flow.stop_report.is_none());

        flow.begin_switch(&controller, apply(), None);
        while flow.finish_switch(&controller) {
            std::thread::yield_now();
        }
        assert!(flow.notice == Some(text::APPLIED));
        assert_eq!(controller.last_stop().get(), None, "Apply cannot acknowledge StopAll");
        assert!(flow.stop_report.is_none());
        controller.shutdown();
    }

    #[test]
    fn pending_io_never_waits_on_the_worker_or_replaces_stop_status() {
        let mut flow = IoFlow::new();
        flow.notice = Some(text::STOP_FAILED);
        let (release, wait) = std::sync::mpsc::channel();
        flow.background(move || {
            wait.recv().unwrap();
            FileResult::Exported(true)
        });
        assert!(flow.poll_files().is_none());
        assert!(flow.files_pending());
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while flow.files_pending() {
            flow.poll_files();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(flow.file_notice == Some(text::SHARE_OK));
        assert!(flow.stop_notice() == Some(text::STOP_FAILED));
    }

    #[test]
    fn project_measurements_distinguish_missing_and_stale_samples_from_zero() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut sample = json!({"state":"ready","age_ms":0,
            "ram":{"app":{"speech":1048576,"conversion":1048576,"other":0}}});
        let fresh = measured(&sample);
        assert!(fresh.contains("RAM 2 MiB") && fresh.contains("VRAM —"), "{fresh}");
        sample["age_ms"] = json!(STALE_MS + 1);
        assert!(!measured(&sample).contains("2 MiB"));
    }

    fn trace(id: &str, input: &str, stages: Value, outputs: Value) -> Trace {
        Trace::parse(&json!({ "id": id, "input": input, "text": "hello", "origin": "final", "stages": stages, "outputs": outputs })).expect("a trace")
    }

    #[test]
    fn only_a_trace_of_the_users_voice_or_chat_is_kept() {
        let mut traces = Vec::new();
        for input in ["voice", "speaker", "chat", "ocr"] {
            merge_trace(&mut traces, trace(input, input, json!({}), json!({})));
        }
        assert_eq!(traces.iter().map(Trace::id).collect::<Vec<_>>(), ["voice", "chat"], "the panel does not follow what others said");
        assert!(Trace::parse(&json!({ "id": "1", "input": "elsewhere", "stages": {}, "outputs": {} })).is_none());
        assert!(Trace::parse(&json!({ "id": 1, "input": "voice", "stages": {}, "outputs": {} })).is_none());
        assert!(Trace::parse(&json!({ "id": "1", "input": "chat", "outputs": {} })).is_none());
        assert!(Trace::parse(&json!(null)).is_none());
    }

    #[test]
    fn a_trace_that_comes_again_replaces_its_copy_and_only_the_last_twenty_are_kept() {
        let mut traces = Vec::new();
        merge_trace(&mut traces, trace("a", "voice", json!({ "recognition": 100 }), json!({})));
        merge_trace(&mut traces, trace("b", "chat", json!({}), json!({})));
        merge_trace(&mut traces, trace("a", "voice", json!({ "recognition": 100 }), json!({ "speech": { "state": "playing", "at_ms": 900 } })));
        assert_eq!(traces.len(), 2);
        assert_eq!(traces[0].total(), Some(900), "in place, with what came later");
        for n in 0..30 {
            merge_trace(&mut traces, trace(&format!("n{n}"), "chat", json!({}), json!({})));
        }
        assert_eq!(traces.len(), TRACE_KEEP);
        assert_eq!(traces.last().map(|trace| trace.id.as_str()), Some("n29"));
    }

    #[test]
    fn the_total_is_the_last_output_reached_or_the_end_of_the_stages() {
        let stages = json!({ "recognition": 300, "translate": 200, "deliver": 10 });
        assert_eq!(trace("a", "voice", stages.clone(), json!({})).total(), Some(510));
        let sent = json!({ "chatbox": { "state": "sent", "at_ms": 520 } });
        assert_eq!(trace("a", "voice", stages.clone(), sent).total(), Some(520));
        // The voice changer's round trip is added to speech that went through it.
        let spoken = json!({ "speech": { "state": "playing", "at_ms": 900, "converted": true, "conversion_ms": 150 } });
        assert_eq!(trace("a", "voice", stages.clone(), spoken).total(), Some(1050));
        let plain = json!({ "speech": { "state": "playing", "at_ms": 900, "converted": false, "conversion_ms": 150 } });
        assert_eq!(trace("a", "voice", stages, plain).total(), Some(900));
        // An output not reached adds nothing, and a message with nothing measured has no total.
        assert_eq!(trace("a", "chat", json!({}), json!({ "speech": { "state": "queued" } })).total(), None);
    }

    #[test]
    fn the_times_are_said_stage_by_stage_then_output_by_output() {
        let _language = astarot_i18n::testing::use_language("en");
        let stages = json!({ "recognition": 300, "wait": 5, "translate": 200 });
        let outputs = json!({
            "chatbox": { "state": "sent", "at_ms": 520 },
            "speech": { "state": "playing", "at_ms": 900, "asked_ms": 610, "synthesis_ms": 250, "converted": true, "conversion_ms": 150 },
        });
        let said: Vec<(String, String)> = trace("a", "voice", stages, outputs).rows().into_iter().map(|row| (row.label, row.value)).collect();
        let expect = [
            ("Speech recognition", "300 ms"),
            ("Waiting", "5 ms"),
            ("Translation", "200 ms"),
            ("Chatbox", "520 ms"),
            ("Waiting to speak", "40 ms"),
            ("Speech synthesis", "250 ms"),
            ("Speech", "900 ms"),
            ("Voice changer (guide)", "150 ms"),
        ];
        assert_eq!(said, expect.map(|(label, value)| (label.to_owned(), value.to_owned())));
        // An output the message did not reach says why, in place of a time.
        let outputs = json!({ "chatbox": { "state": "off" }, "speech": { "state": "superseded" } });
        let said: Vec<(String, String)> = trace("a", "chat", json!({}), outputs).rows().into_iter().map(|row| (row.label, row.value)).collect();
        assert_eq!(said, [("Chatbox".to_owned(), "Not sent".to_owned()), ("Speech".to_owned(), "Replaced by a newer message".to_owned())]);
    }

    #[test]
    fn each_step_says_when_it_began_so_that_steps_side_by_side_can_be_drawn() {
        let stages = json!({ "wait": 5, "translate": 400, "deliver": 10 });
        // The original is read aloud while it is still being translated.
        let outputs = json!({
            "chatbox": { "state": "sent", "at_ms": 412 },
            "speech": { "state": "playing", "at_ms": 260, "asked_ms": 6, "synthesis_ms": 240, "converted": true, "conversion_ms": 150 },
        });
        let steps: Vec<(Part, Timing)> = trace("a", "voice", stages, outputs).steps().into_iter().map(|step| (step.part, step.timing)).collect();
        assert_eq!(steps, [
            (Part::Wait, Timing::Took(0, 5)),
            (Part::Translate, Timing::Took(5, 400)),
            (Part::Deliver, Timing::Took(405, 10)),
            (Part::Chatbox, Timing::Reached(412)),
            (Part::Queue, Timing::Took(6, 14)),
            (Part::Synthesis, Timing::Took(20, 240)),
            (Part::Speech, Timing::Reached(260)),
            (Part::Conversion, Timing::Guide(260, 150)),
        ]);
        // What did not wait does not say so.
        assert_eq!(trace("a", "voice", json!({ "wait": 0, "translate": 5 }), json!({})).steps(), [Step { part: Part::Translate, timing: Timing::Took(0, 5) }]);
        let late = json!({ "speech": { "state": "playing", "at_ms": 900, "asked_ms": 600, "synthesis_ms": 300, "converted": true, "conversion_ms": 150 } });
        let late = trace("a", "voice", json!({ "translate": 400, "deliver": 10 }), late);
        assert_eq!(late.steps()[2], Step { part: Part::Synthesis, timing: Timing::Took(600, 300) });
        assert_eq!((late.measured(), late.total()), (Some(900), Some(1050)), "the guide is no measurement");
        let sent = trace("a", "chat", json!({ "translate": 400, "deliver": 10 }), json!({ "chatbox": { "state": "sent", "at_ms": 405 } }));
        assert_eq!((sent.measured(), sent.total()), (Some(405), Some(410)), "the stages end a little after the message was sent");
        // Times past any clock are drawn at its end, not wrapped.
        assert_eq!(trace("a", "voice", json!({ "wait": u64::MAX, "translate": 5 }), json!({})).total(), Some(u64::MAX));
        // A synthesis longer than the way to the first sound began with the message.
        let early = json!({ "speech": { "state": "playing", "at_ms": 100, "synthesis_ms": 130 } });
        assert_eq!(trace("a", "voice", json!({}), early).steps()[0].timing, Timing::Took(0, 100));
    }

    #[test]
    fn durations_and_sizes_are_written_with_their_units() {
        assert_eq!(format_ms(Some(0)), "0 ms");
        assert_eq!(format_ms(None), "—");
        assert_eq!(format_bytes(Some(512 * 1024 * 1024)), "512 MiB");
        assert_eq!(format_bytes(Some(3 * 1024 * 1024 * 1024 / 2)), "1.5 GiB");
        assert_eq!(format_bytes(None), "—");
        assert_eq!(median(&[900, 100, 500]), Some(500));
        assert_eq!(median(&[100, 900]), Some(900), "the upper one of two, as the shipping app takes it");
        assert_eq!(median(&[]), None);
    }

    fn flow() -> Value {
        json!({
            "voice": {
                "on": false,
                "translation": { "on": false, "source": "Japanese", "targets": [] },
                "outputs": [
                    { "id": "chatbox", "on": true, "reason": null, "content": "both" },
                    { "id": "speech", "on": false, "reason": "tts_off" },
                    { "id": "live_voice", "on": true, "reason": null, "carried": "converted", "engine": "rvc", "during_speech": "mix" },
                    { "id": "vr_log", "on": false, "reason": "setting_off" },
                    { "id": "clipboard", "on": false, "reason": "setting_off" },
                ],
            },
            "chat": {
                "on": true,
                "translation": { "on": false, "targets": [] },
                "outputs": [{ "id": "speech", "on": true, "reason": null, "content": "translated", "language": "English", "path": "device" }],
            },
            "conversion_round_trip_ms": 180,
        })
    }

    #[test]
    fn a_lane_says_what_each_output_carries_and_why_the_others_are_not_used() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut io = IoFlow::new();
        assert!(io.view().lanes.is_empty(), "nothing before the route map is read");
        let spoken = json!({ "id": "a", "input": "voice", "text": "hi", "origin": "final", "stages": { "recognition": 300 }, "outputs": {} });
        let again = json!({ "id": "b", "input": "voice", "text": "there", "origin": "final", "stages": { "recognition": 500 }, "outputs": {} });
        io.set_for_test(Some(flow()), None, &[spoken, again]);
        let view = io.view();
        let voice = &view.lanes[0];
        assert_eq!(voice.name, "Your voice");
        assert_eq!(voice.note.as_deref(), Some("The microphone is off. When it is on, your voice goes to the outputs below."));
        let used: Vec<(&str, &str)> = voice.used.iter().map(|output| (output.name.as_str(), output.detail.as_str())).collect();
        assert_eq!(
            used,
            [
                ("VRChat chatbox", "Original and translation"),
                ("Voice to the virtual microphone", "Converted with RVC · Speech and your microphone are mixed"),
            ]
        );
        assert_eq!(
            voice.unused,
            ["Not used: Text to speech (Text to speech (TTS) is off)", "Not used: Large VR log, Clipboard (Off in the settings)"]
        );
        assert_eq!(voice.latest.as_deref(), Some("Latest: “there”"));
        assert_eq!(voice.origin.as_deref(), Some("Counted from the final recognition result. The app does not know when the speech ended."));
        assert_eq!(voice.total.as_deref(), Some("500 ms"));
        assert_eq!(voice.median.as_deref(), Some("Median of the last 2: 500 ms"));
        // The core sends all of a text, and the panel shows the start of a long one.
        let long = json!({ "id": "c", "input": "voice", "text": "あ".repeat(LATEST_CHARS + 1), "origin": "final", "stages": { "recognition": 500 }, "outputs": {} });
        io.set_for_test(Some(flow()), None, &[long]);
        assert_eq!(io.view().lanes[0].latest, Some(format!("Latest: “{}…”", "あ".repeat(LATEST_CHARS))));

        let chat = &view.lanes[1];
        assert_eq!(chat.note, None);
        assert_eq!(chat.used[0].detail, "Speaks the translation · English voice · To the Text to speech (TTS) output device");
        assert_eq!((chat.latest.as_deref(), chat.total.as_deref(), chat.median.as_deref()), (None, None, None), "no chat was measured");
        assert!(chat.rows.is_empty());
        assert_eq!(view.round_trip.as_deref(), Some("Voice changer round trip 180 ms (recent median)"));
    }

    #[test]
    fn the_gpu_memory_is_said_for_each_gpu_the_app_can_work_on() {
        let _language = astarot_i18n::testing::use_language("en");
        const GB: u64 = 1024 * 1024 * 1024;
        let words = |view: GpuView| match view {
            GpuView::Words(words) => words,
            GpuView::Rows(rows) => panic!("rows: {rows:?}"),
        };
        assert_eq!(words(gpu_view(None)), "Reading the VRAM in use.");
        assert_eq!(words(gpu_view(Some(&json!({ "state": "unsupported", "gpus": [], "age_ms": null })))), "No GPU that reports its VRAM use was found.");
        assert_eq!(words(gpu_view(Some(&json!({ "state": "failed", "gpus": [], "age_ms": 10 })))), "Could not read the VRAM in use.");
        let discrete = json!({ "name": "GPU A", "total": 8 * GB, "used": 3 * GB, "app": { "speech": 2 * GB, "conversion": 0, "other": GB / 2 }, "app_shared": 0 });
        let integrated = json!({ "name": "GPU B", "total": 128 * 1024 * 1024, "used": 0, "app": { "speech": 0, "conversion": 0, "other": 0 }, "app_shared": 0 });
        // A reading left from before the section was opened again is not shown.
        assert_eq!(words(gpu_view(Some(&json!({ "state": "ready", "gpus": [discrete.clone()], "age_ms": 6000 })))), "Reading the VRAM in use.");
        // So is one that was fresh when it came and has waited here since.
        let fresh = json!({ "state": "ready", "gpus": [discrete.clone()], "age_ms": 200 });
        assert!(matches!(gpu_view_after(Some(&fresh), Duration::from_secs(4)), GpuView::Rows(_)));
        assert_eq!(words(gpu_view_after(Some(&fresh), Duration::from_secs(6))), "Reading the VRAM in use.");
        // An integrated GPU the app does not work on has no row.
        assert_eq!(words(gpu_view(Some(&json!({ "state": "ready", "gpus": [integrated.clone()], "age_ms": 100 })))), "No GPU with memory of its own was found.");

        let GpuView::Rows(rows) = gpu_view(Some(&json!({ "state": "ready", "gpus": [discrete, integrated], "age_ms": 100 }))) else { panic!("rows") };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "GPU A");
        assert_eq!(rows[0].app, "ASTAROT uses 2.5 GiB");
        assert_eq!(rows[0].parts, ["Recognition and speech 2.0 GiB", "Other 512 MiB"]);
        assert_eq!(rows[0].whole.as_deref(), Some("Whole GPU 3.0 GiB / 8.0 GiB"));
        assert_eq!(rows[0].share, Some(0.3125));

        // An integrated GPU the app works on says what it holds in shared memory, with no whole.
        let working = json!({ "name": "GPU B", "total": 0, "used": 0, "app": { "speech": 0, "conversion": 0, "other": 0 }, "app_shared": 300 * 1024 * 1024 });
        let GpuView::Rows(rows) = gpu_view(Some(&json!({ "state": "ready", "gpus": [working], "age_ms": 100 }))) else { panic!("rows") };
        assert_eq!(rows[0].app, "ASTAROT uses 300 MiB of shared memory");
        assert_eq!((rows[0].whole.as_deref(), rows[0].share), (None, None));

        // The core says which GPU is integrated, whatever its size: an APU given 2 GB of the main
        // memory as its own, and a separate GPU with 512 MB.
        let apu = json!({ "name": "Radeon 610M", "total": 2 * GB, "used": GB / 4, "app": { "speech": 0, "conversion": 0, "other": 163 * 1024 * 1024 }, "app_shared": null, "integrated": true });
        let small = json!({ "name": "GPU C", "total": GB / 2, "used": GB / 4, "app": { "speech": 0, "conversion": 0, "other": GB / 8 }, "app_shared": 0, "integrated": false });
        let GpuView::Rows(rows) = gpu_view(Some(&json!({ "state": "ready", "gpus": [apu, small], "age_ms": 100 }))) else { panic!("rows") };
        assert_eq!(rows[0].app, "ASTAROT uses 163 MiB of shared memory");
        assert_eq!((rows[0].whole.as_deref(), rows[0].share), (None, None));
        assert_eq!(rows[1].whole.as_deref(), Some("Whole GPU 256 MiB / 512 MiB"));
        assert_eq!(rows[1].share, Some(0.25));
    }
}
