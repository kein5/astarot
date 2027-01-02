//! The workflows as every screen shows them, what is done with them and their files, and the times
//! of a message's way through the app.
//!
//! - [`Projects`] is what the core and its library of saved workflows hold now. The graph, the
//!   sidebar and the control panel share it. Only Apply and Stop interrupt a running workflow.
//! - Each message arrives as a trace on `/run/io_trace`, a line the core sends by itself: the ms
//!   from a named origin to each stage and output. Speech that starts later sends the same id
//!   again. The log page shows them.

use astarot_core::controller::Core;
use astarot_core::controller::messages::plan::{Project, files};
use crate::feature_switches::{Feature, FeatureSwitches};
use crate::realtime::RealtimeController;
use std::time::{Duration, Instant};

use astarot_i18n::keys::io_flow as text;
use astarot_i18n::{errors, tr};
use serde_json::Value;

use crate::core_link::project::{ProjectStop, StopProgress};

/// How often the workflows are read again while a screen shows them.
pub const FLOW_EVERY: Duration = Duration::from_millis(1000);
const GIB: u64 = 1024 * 1024 * 1024;
/// The stages before any output, in the order they happen.
const STAGES: [(&str, Part); 5] = [
    ("recognition", Part::Recognition),
    ("reading", Part::Reading),
    ("wait", Part::Wait),
    ("translate", Part::Translate),
    ("deliver", Part::Deliver),
];
/// The states of an output a message did not reach.
const NOT_REACHED: [&str; 6] = ["off", "superseded", "withheld", "failed", "not_spoken", "queued"];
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

    /// Whether it came from the user.
    pub(crate) fn own(self) -> bool {
        matches!(self, Self::Voice | Self::Chat)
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
        Some(bytes) if bytes >= GIB => format!("{:.1} GiB", bytes as f64 / GIB as f64),
        Some(bytes) => format!("{} MiB", (bytes as f64 / (1024.0 * 1024.0)).round()),
    }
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

fn word(list: &str, name: &str) -> String {
    errors::key_in(list, name).filter(|key| key.variables().is_empty()).map_or_else(|| name.to_owned(), |key| key.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Projects {
    pub default: Project,
    pub default_deleted: bool,
    pub active: Option<Project>,
    /// The applied workflow goes on with the local translator in the place of its own.
    pub local_stands_in: bool,
    pub saved: Vec<Project>,
    pub recording: bool,
    pub saving: Option<u64>,
    /// What goes on with the files: those being finished, and those to look for.
    pub file_updates: Vec<String>,
    /// The save that ended last. It stays for as long as the app runs.
    pub file_finished: Option<String>,
    pub warning_ids: Vec<u64>,
    pub incomplete: bool,
    pub epoch: u64,
    /// What is wrong with the library or with the files.
    pub problems: Vec<String>,
    /// What is wrong with the files alone.
    pub file_problems: Vec<String>,
    pub preview: Option<(Project, String)>,
    pub prepared: Option<(FileAction, String, u64)>,
    pub busy: bool,
    pub stopping: bool,
    /// Latest StopAll confirmation `(seq, confirmed_stopped)`, independent of `file_notice`.
    pub last_stop: Option<(u64, bool)>,
    pub notice: Option<astarot_i18n::Key>,
    /// Whether the export asked for last failed, also while `notice` tells of a stop.
    pub share_failed: bool,
    /// What came of saving to files, or of looking for unfinished ones.
    pub saving_notice: Option<astarot_i18n::Key>,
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

/// The files that `project` saves, by what goes into them.
pub(crate) fn saved_files(project: &Project) -> Vec<(String, Vec<String>)> {
    let sources = [text::FILE_MIC, text::FILE_CHAT, text::FILE_SPEAKER, text::FILE_OCR];
    let formats = [
        (files::TXT, text::FILE_TXT),
        (files::SRT, text::FILE_SRT),
        (files::TRANSLATED, text::FILE_TRANSLATION),
        (files::WAV, text::FILE_WAV),
    ];
    let builtins = sources.into_iter().map(|source| source.to_string()).zip(project.files);
    let plugins = project.plugin_recordings().map(|(node, label, flags)| {
        let name = node.custom_name().or_else(|| node.settings.get("pluginId")?.as_str());
        (name.map_or_else(|| label.clone(), |name| format!("{name} ({label})")), flags)
    });
    builtins.chain(plugins).filter_map(|(source, flags)| {
        let outputs: Vec<_> = formats.into_iter().filter(|(flag, _)| flags & flag != 0)
            .map(|(_, format)| format.to_string()).collect();
        (!outputs.is_empty()).then_some((source, outputs))
    }).collect()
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

/// The workflows of the core and what is under way with them.
#[derive(Default)]
pub struct IoFlow {
    default_deleted: bool,
    library: Option<Vec<Project>>,
    library_read: Option<Instant>,
    preview: Option<(Project, String)>,
    problems: Vec<String>,
    recovery: Vec<String>,
    prepared: Option<(FileAction, files::Destination)>,
    confirmation: u64,
    file_job: Option<std::sync::mpsc::Receiver<FileResult>>,
    file_notice: Option<astarot_i18n::Key>,
    /// Whether `file_notice` is of a workflow brought in or written out, and not of a save.
    sharing: bool,
    switching: Option<Switching>,
    prompt: Option<Box<StartPrompt>>,
    pub stop_report: Option<StopReport>,
    /// A Stop all of this flow ended after a later stop had begun elsewhere.
    overtaken: bool,
    /// What the workflow that this flow turned on last is to start.
    starts: Option<InputStarts>,
    notice: Option<astarot_i18n::Key>,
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
        match action {
            FileAction::Import(_) | FileAction::Preview(_) | FileAction::Export(_) => self.sharing = true,
            FileAction::Start(..) | FileAction::Recover(_) => self.sharing = false,
            // They go on with what was asked for before.
            FileAction::Confirm(_) | FileAction::CancelDestination | FileAction::DismissNotice | FileAction::Acknowledge(_) => {}
        }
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

    /// Dialog key for the workflow-switch confirmation modal.
    pub(crate) const WORKFLOW_SWITCH_DIALOG: &'static str = "workflow-switch";

    pub(crate) fn confirm_switch(&mut self, ui: &mut cpui::Ui<'_>, theme: &segal_cpui::SegalTheme,
        controller: &RealtimeController, requested: bool) {
        let key = Self::WORKFLOW_SWITCH_DIALOG;
        if requested && self.prompt.is_some() { ui.open_dialog(key); }
        if !ui.is_dialog_open(key) { return; }
        let Some(prompt) = self.prompt.take() else { ui.close_dialog(key); return };
        let name = |p: &Project| if p.id == 0 { text::PROJECT_DEFAULT.to_string() } else { p.name.clone() };
        let Some(before) = &prompt.stopping else { ui.close_dialog(key); return };
        let detail = tr!(text::SWITCH_WORKFLOW, before = name(before), after = name(&prompt.starting)).to_string();
        if crate::confirm::ask(ui, theme, key, &text::APPLY_PLAN.to_string(), Some(&detail), &text::APPLY_PLAN.to_string()) {
            if self.start_workflow(controller, prompt.starting.clone(), Some((&prompt, StartChoice::UseSaved))).is_err() {
                self.notice = Some(text::INVALID_PROJECT);
                self.library = None;
            }
            ui.waker().wake();
        } else if ui.is_dialog_open(key) {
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
        false
    }

    /// The workflows as they are now. With `refresh`, the saved ones are read again
    /// ([`Self::library_refresh_due`]).
    pub fn projects(&mut self, controller: &RealtimeController, refresh: bool) -> Projects {
        let core = controller.backend().core();
        if refresh {
            self.problems.clear();
            use astarot_i18n::keys::node_graph::sidebar;
            let (saved, broken, error) = core.workflow_library();
            self.default_deleted = core.default_workflow_deleted(0);
            self.library = Some(saved);
            self.library_read = Some(Instant::now());
            if error.is_some() {
                self.problems.push(sidebar::UNREADABLE.to_string());
            }
            for id in broken {
                self.problems.push(tr!(sidebar::BROKEN, id = id).to_string());
            }
        }
        let mut file_problems = self.recovery.clone();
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
            file_problems.push(tr!(text::FILE_LOCATION, n = n, file = file).to_string());
        }
        let file_finished = status.finished.last().map(|&n| tr!(text::FILE_FINISHED, n = n).to_string());
        for file in status.cleanup {
            file_problems.push(tr!(text::FILE_CLEANUP, file = file).to_string());
        }
        file_problems.extend(gap_warnings);
        Projects {
            saving: status.active,
            file_updates,
            file_finished,
            warning_ids: status.warning_ids,
            incomplete,
            epoch: core.delivery_epoch(),
            problems: self.problems.iter().chain(&file_problems).cloned().collect(),
            file_problems,
            preview: self.preview.clone(),
            prepared: self.prepared.as_ref().map(|(action, folder)| {
                (action.clone(), folder.resolved().display().to_string(), self.confirmation)
            }),
            default: core.default_project(),
            default_deleted: self.default_deleted,
            active: core.active_project(),
            local_stands_in: core.local_stands_in(),
            saved: self.library.clone().unwrap_or_default(),
            recording: core.recording_phrase(),
            busy: status.stopping || self.switching.is_some() || self.files_pending(),
            stopping: status.stopping || self.switching.is_some(),
            last_stop: controller.last_stop().get(),
            notice: self.stop_notice().or(self.file_notice).or(self.notice),
            share_failed: self.share_failed(),
            saving_notice: self.saving_notice(),
        }
    }

    fn share_failed(&self) -> bool {
        self.sharing && matches!(self.file_notice, Some(text::SHARE_FAILED | text::FILE_ERROR))
    }

    fn saving_notice(&self) -> Option<astarot_i18n::Key> {
        self.file_notice.filter(|_| !self.sharing)
    }

    /// Whether the saved workflows are to be read again.
    pub(crate) fn library_refresh_due(&self, now: Instant) -> bool {
        self.library.is_none() || self.library_read.is_none_or(|at| now.saturating_duration_since(at) >= FLOW_EVERY)
    }

    /// Whether the saved workflows were read since a screen that shows them closed.
    pub(crate) fn has_library(&self) -> bool {
        self.library.is_some()
    }

    pub(crate) fn refresh_library(&mut self) {
        self.library = None;
    }

    /// Drops the saved workflows as they were read, as when the screen that shows them closes:
    /// nothing read before is shown as new later.
    pub fn forget(&mut self) {
        self.library = None;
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
        // A failure is told where the workflow was written out, whatever a stop says beside it, and
        // not among the files being saved.
        (flow.file_notice, flow.sharing) = (Some(text::SHARE_FAILED), true);
        assert!(flow.share_failed() && flow.saving_notice().is_none());
        (flow.file_notice, flow.sharing) = (Some(text::FILE_ERROR), false);
        assert!(!flow.share_failed() && flow.saving_notice() == Some(text::FILE_ERROR));
    }

    fn trace(id: &str, input: &str, stages: Value, outputs: Value) -> Trace {
        Trace::parse(&json!({ "id": id, "input": input, "text": "hello", "origin": "final", "stages": stages, "outputs": outputs })).expect("a trace")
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
    }
}
