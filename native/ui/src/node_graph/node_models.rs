//! What the detail panel says of the models a node runs with: the list to choose one from, and the
//! memory the node is predicted to use.
//!
//! - A model belongs to the common settings, so a choice made here holds for every workflow. The
//!   panel says so, and the workflow keeps nothing of it.
//! - The host gives the lists before a frame ([`NodeModels::frame`]) and takes what was pressed
//!   after it ([`NodeModels::take_pressed`]). A download starts from its review alone, which shows
//!   the license and the size and asks for consent.
//! - The predictions are those of the resources page. They are read away from the drawing thread, as
//!   checking a model can open files.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

use astarot_core::config::Config;
use astarot_core::controller::Core;
use astarot_core::controller::messages::plan::free_graph::{FreeGraph, GraphNode};
use astarot_core::controller::messages::plan::runtimes;
use astarot_core::controller::voice::is_irodori_v5_model;
use astarot_core::controller::resource_budget::{Outlook, Prediction};
use astarot_i18n::keys::cpui::resources as resource_text;
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::keys::node_graph::models as words;
use astarot_i18n::keys::{model_catalog, recommended, speech_servers};
use astarot_i18n::{Key, tr};
use cpui::{FontWeight, IconName, Style, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, progress, status_readout};

use super::inspector::{InspectorAction, InspectorRowLayout};
use super::search::NodeMeta;
use crate::bundled_asr_proposal::is_external_asr_server;
use crate::core_link::CoreLink;
use crate::feature_switches::Feature;
use crate::model_downloads::choices::{ChoiceState, ModelChoice, ModelChoices, memory_size, review_name, stop_name};
use crate::model_downloads::{ModelDownloads, RowAction, error_words};
use crate::resources_page::feature_index;

/// How long a prediction holds before it is read again.
const READ_EVERY: Duration = Duration::from_secs(5);
const READ_WAIT: Duration = Duration::from_millis(100);

/// The models one setting can take, and which input it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListOf {
    target: &'static str,
    /// Speech recognition of what the others say, which can have a model of its own.
    listening: bool,
    /// Linux in-app `irodori-cpu` node (ADR-031): restricts Japanese models to Irodori-TTS v5 and
    /// runs on CPU without using an external speech.cpp server.
    irodori_cpu: bool,
}

/// The targets of the models a node of `kind` runs with.
fn targets(kind: &str) -> &'static [&'static str] {
    match kind {
        "core.asr.speechcpp" => &["asr"],
        "core.tts.speechcpp" => &["japanese", "multilingual"],
        "core.tts.irodori_cpu" => &["japanese", "codec_decoder"],
        _ => &[],
    }
}

/// Whether the detail panel of a node of `kind` lists its models.
pub(super) fn has_list(kind: &str) -> bool {
    !targets(kind).is_empty()
}

impl ListOf {
    /// The lists of a node.
    pub(super) fn node(node: &GraphNode, graph: &FreeGraph) -> Vec<Self> {
        let listening = is_listening(node, graph);
        let irodori_cpu = node.kind == "core.tts.irodori_cpu";
        targets(&node.kind).iter().map(|&target| Self { target, listening, irodori_cpu }).collect()
    }

    /// Reads the models as they are now.
    pub(crate) fn read(self, downloads: &ModelDownloads, config: &Config, link: Option<&CoreLink>) -> ModelList {
        let external = || speech_servers::EXTERNAL.to_string();
        let voice = config.get("VOICE_SETTINGS");
        let instead = if self.irodori_cpu || self.target == "codec_decoder" {
            None
        } else {
            match self.target {
                "asr" => is_external_asr_server(Some(config)),
                "japanese" => voice["japanese_server"] == "external",
                _ => voice["multilingual_server"] == "external",
            }
            .then(external)
        };
        let mut choices = downloads.choices(self.target, self.listening, config, link);
        if self.irodori_cpu && self.target == "japanese" {
            choices.models.retain(|model| is_irodori_v5_model(&model.id));
            choices.first = choices.first.min(choices.models.len());
            for model in &mut choices.models {
                // `irodori-cpu` runs Irodori-TTS v5 natively on CPU (~1.0 GiB RAM), so suppress
                // speech.cpp's CPU "impractical" warning and show CPU RAM.
                model.warning = None;
                model.memory = crate::model_downloads::choices::ModelMemory { on_gpu: false, bytes: Some(1019 << 20) };
            }
        }
        let route = link.filter(|_| self.target == "asr" && instead.is_none()).and_then(|link| {
            use astarot_core::controller::audio_devices::Source;
            use astarot_i18n::keys::realtime;
            let source = if self.listening { Source::Speaker } else { Source::Mic };
            let (path, fallback) = link.backend().core().active_recognition_model(source)?;
            let name = downloads.find_by_path("asr", &path).map(|m| m.name.as_str())
                .or_else(|| std::path::Path::new(&path).file_name()?.to_str())?;
            Some(if !fallback {
                tr!(realtime::ACTIVE_PRIMARY, model = name)
            } else {
                tr!(realtime::ACTIVE_FALLBACK, model = name)
            }.to_string())
        });
        ModelList { of: self, choices, instead, route }
    }
}

/// A list as the host read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelList {
    pub of: ListOf,
    pub choices: ModelChoices,
    /// The server that the settings use in place of these models.
    pub instead: Option<String>,
    pub route: Option<String>,
}

/// The predictions of the resources page, while a panel shows one.
#[derive(Default)]
struct Reading {
    reply: Option<Receiver<Option<Outlook>>>,
    /// What came last, and when it was asked for. The inner `None` is a PC whose sizes are not known.
    value: Option<Option<Outlook>>,
    asked: Option<Instant>,
}

impl Reading {
    /// Answers when to look again.
    fn poll(&mut self, core: &Arc<Core>, now: Instant) -> Duration {
        if let Some(reply) = &self.reply {
            match reply.try_recv() {
                Err(TryRecvError::Empty) => return READ_WAIT,
                Ok(outlook) => self.value = Some(outlook),
                Err(TryRecvError::Disconnected) => self.value = Some(None),
            }
            self.reply = None;
        }
        let age = self.asked.map(|asked| now.saturating_duration_since(asked));
        if let Some(age) = age && age < READ_EVERY {
            return READ_EVERY - age;
        }
        self.asked = Some(now);
        let (core, (send, reply)) = (core.clone(), sync_channel(1));
        let started = std::thread::Builder::new().name("node-outlook".into()).spawn(move || {
            let _ = send.send(core.resource_outlook());
        });
        self.reply = started.is_ok().then_some(reply);
        READ_WAIT
    }
}

/// The models and the memory in the detail panel.
#[derive(Default)]
pub struct NodeModels {
    lists: Vec<ModelList>,
    /// The targets whose list shows every model.
    open: BTreeSet<&'static str>,
    pressed: RowAction,
    reading: Reading,
    /// A dialog of a download is open over the graph.
    pub(crate) dialog_open: bool,
}

impl std::fmt::Debug for NodeModels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeModels").field("lists", &self.lists.len()).field("open", &self.open).finish_non_exhaustive()
    }
}

/// Whether `node` recognizes what the others say. Its place in the graph says which input it is for.
pub(super) fn is_listening(node: &GraphNode, graph: &FreeGraph) -> bool {
    let hears = |source: &str| graph.nodes_between_kinds(&[source], runtimes::RECOGNITION_KINDS, false).contains(&node.id);
    runtimes::is_recognition(&node.kind) && hears("core.speaker") && !hears("core.mic")
}

/// The switch whose prediction is that of a node.
pub(super) fn feature_of(kind: &str, listening: bool) -> Option<Feature> {
    Some(match runtimes::feature_of(kind) {
        "core.translate" => Feature::Translation,
        "core.asr" if listening => Feature::Listening,
        "core.asr" => Feature::MicInput,
        "core.ocr" => Feature::ChatReading,
        "core.tts" => Feature::Tts,
        "core.rvc" => Feature::Rvc,
        _ => return None,
    })
}

/// Whether the panel of a node of `kind` says what the node uses.
pub(super) fn has_usage(kind: &str) -> bool {
    feature_of(kind, false).is_some()
}

fn memory_words(vram: u64, ram: u64) -> String {
    let sep = tr!(astarot_i18n::keys::companion::LIST_SEPARATOR).to_string();
    let part = |bytes: u64, key: fn(String) -> String| (bytes > 0).then(|| key(memory_size(bytes)));
    [
        part(vram, |memory| tr!(words::GPU_MEMORY, memory = memory).to_string()),
        part(ram, |memory| tr!(words::MAIN_MEMORY, memory = memory).to_string()),
    ].into_iter().flatten().collect::<Vec<_>>().join(&sep)
}

/// A prediction in words. `chosen` is the memory of the model chosen, for one that is not measured
/// or that waits for another setting to start.
fn usage_words(prediction: Option<Prediction>, chosen: Option<&ModelChoice>) -> String {
    let Some(Prediction { load, measured, .. }) = prediction else {
        return resource_text::STATE_UNMEASURED.to_string();
    };
    if load.vram > 0 || load.ram > 0 {
        let memory = memory_words(load.vram, load.ram);
        return if measured { memory } else { format!("{memory} ({})", resource_text::UNMEASURED_BADGE) };
    }
    match chosen.map(|chosen| (chosen.memory.on_gpu, chosen.memory.bytes)) {
        Some((true, Some(bytes))) => memory_words(bytes, 0),
        Some((false, Some(bytes))) => memory_words(0, bytes),
        None if measured => words::NO_MODEL_RUNS.to_string(),
        _ => resource_text::STATE_UNMEASURED.to_string(),
    }
}

impl NodeModels {
    /// Before a frame of the graph: takes the lists of the node whose panel is open.
    pub(crate) fn frame(&mut self, lists: Vec<ModelList>, dialog_open: bool) {
        self.lists = lists;
        self.dialog_open = dialog_open;
    }

    /// Whether the last frame had a list, so that the catalog is kept up to date.
    pub(crate) fn shows_list(&self) -> bool {
        !self.lists.is_empty()
    }

    /// Reads the predictions while the panel of a node that has one is open. Answers when to look
    /// again.
    pub(crate) fn poll_usage(&mut self, core: Option<&Arc<Core>>, now: Instant) -> Option<Duration> {
        let Some(core) = core else {
            self.reading = Reading::default();
            return None;
        };
        Some(self.reading.poll(core, now))
    }

    /// What the rows asked for in this frame.
    pub(crate) fn take_pressed(&mut self) -> RowAction {
        std::mem::take(&mut self.pressed)
    }

    /// Takes predictions as given, for a screen drawn without a core.
    #[cfg(test)]
    pub(crate) fn set_outlook_for_test(&mut self, outlook: Option<Outlook>) {
        self.reading.value = Some(outlook);
    }

    /// Only one measured RAM estimate fits the translation badge. Keep the full readout for
    /// GPU memory, missing measurements and estimates that span more than one memory pool.
    pub(super) fn translation_ram(&self) -> Option<String> {
        let outlook = self.reading.value.as_ref()?.as_ref()?;
        let prediction = outlook.predictions[feature_index(Feature::Translation)];
        let load = prediction.load;
        (prediction.measured && load.ram > 0 && load.vram == 0)
            .then(|| tr!(words::RAM_ESTIMATE, memory = memory_size(load.ram)).to_string())
    }

    /// What the node uses while it runs, or would use. `None` for a node without a model, while no
    /// model is chosen, and while the predictions are of another runtime. `listening` is
    /// [`is_listening`].
    pub(super) fn usage(&self, meta: &NodeMeta, listening: bool, running: bool) -> Option<String> {
        let index = feature_index(feature_of(&meta.kind, listening)?);
        let chosen = self.lists.iter().filter(|list| list.instead.is_none())
            .flat_map(|list| &list.choices.models).find(|model| model.state == ChoiceState::Selected);
        // Without a model there is nothing to predict: the state says that one is missing.
        if has_list(&meta.kind) && chosen.is_none() && self.lists.iter().all(|list| list.instead.is_none()) {
            return None;
        }
        let usage = match &self.reading.value {
            None => words::READING.to_string(),
            Some(Some(outlook)) if !outlook.predicts(index, &meta.kind) => return None,
            Some(outlook) => {
                let prediction = outlook.as_ref().map(|outlook| outlook.predictions[index]);
                usage_words(prediction, chosen)
            }
        };
        Some(if running { tr!(words::USES, usage = usage) } else { tr!(words::WOULD_USE, usage = usage) }.to_string())
    }

    /// Draws the models of a node. `stacked` puts what stands at the right of a row under its words.
    pub(super) fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, layout: &InspectorRowLayout<'_>, stacked: bool, meta: &NodeMeta, action: &mut Option<InspectorAction>) {
        if !has_list(&meta.kind) {
            return;
        }
        // The panel opened in this frame: its lists come with the next one.
        if self.lists.is_empty() {
            ui.request_repaint();
        }
        let lists = std::mem::take(&mut self.lists);
        if let [list] = lists.as_slice() && list.of.target == "asr" {
            let settings = InspectorAction::OpenCommonSettingsPage(crate::settings_frame::PageId::Transcription);
            if let Some(instead) = &list.instead {
                let hint = tr!(words::NOT_USED, instead = instead.as_str()).to_string();
                ui.row().w_fill().items_center().bg(theme.palette.warning_tint).px(theme.spacing.small)
                    .rounded(theme.radii.small).gap(theme.spacing.xsmall).children(|ui| {
                        ui.icon(IconName::Warning).size(theme.typography.body).text_color(theme.palette.state_warning);
                        let external = ui.text(words::EXTERNAL_ACTIVE.to_string()).w_fill().text_color(theme.palette.state_warning)
                            .text_size(theme.typography.description).response();
                        segal_cpui::tooltip(ui, theme, &external, &hint);
                        if segal_cpui::text_link(ui, theme, &words::SERVER_SETTINGS.to_string(), Some(&hint)).clicked() {
                            *action = Some(settings.clone());
                        }
                    });
            }
            let (heading, hint) = if list.of.listening {
                (words::LISTENING_TITLE, words::COMMON_LISTENING)
            } else {
                (words::MIC_TITLE, words::COMMON_MIC)
            };
            segal_cpui::view!(ui, theme, {
                <row class="w-full items-center flex-wrap">
                    {
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full">
                                {
                                    crate::resources_page::quiet_line_with_hint(ui, theme, &heading.to_string(), &hint.to_string());
                                }
                            </col>
                        });
                        if segal_cpui::text_link(ui, theme, &ng::sidebar::CATALOG.to_string(), None).clicked() {
                            *action = Some(InspectorAction::Catalog);
                        }
                    }
                </row>
                <col class="w-full bg-surface rounded-control px-xs">
                    {
                        ui.key(list.of.target, |ui| self.list(ui, theme, stacked, list, false));
                    }
                </col>
            });
            if segal_cpui::text_link(ui, theme, &words::RECOGNITION_SETTINGS.to_string(), None).clicked() {
                *action = Some(settings);
            }
            self.lists = lists;
            return;
        }
        layout.section(ui, &words::SECTION.to_string(), |ui| {
            for (index, list) in lists.iter().enumerate() {
                if index > 0 {
                    layout.divider(ui);
                }
                ui.key(list.of.target, |ui| self.list(ui, theme, stacked, list, lists.len() > 1));
            }
            layout.divider(ui);
            let whose = match lists.first().map(|list| list.of) {
                Some(ListOf { target: "asr", listening: true, .. }) => words::COMMON_LISTENING,
                Some(ListOf { target: "asr", .. }) => words::COMMON_MIC,
                _ => words::COMMON_VOICE,
            };
            let catalog_label = ng::sidebar::CATALOG.to_string();
            let whose_hint = whose.to_string();
            ui.row().w_fill().py(theme.spacing.xsmall).gap(theme.spacing.small).items_center().justify_end().children(|ui| {
                crate::resources_page::info(ui, theme, &catalog_label, &whose_hint);
                if segal_cpui::text_link(ui, theme, &catalog_label, None).clicked() {
                    *action = Some(InspectorAction::Catalog);
                }
            });
        });
        self.lists = lists;
    }

    fn list(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stacked: bool, list: &ModelList, named: bool) {
        let choices = &list.choices;
        let target = list.of.target;
        let xsmall = theme.spacing.xsmall;
        if named && let Some(name) = Key::find(&format!("model_catalog.group.{target}")) {
            ui.text(name.to_string()).w_fill().text_size(theme.typography.description).font_weight(FontWeight::MEDIUM)
                .text_color(theme.palette.secondary_text);
        }
        let mut notes = Vec::new();
        notes.extend(list.route.clone().map(|route| (ReadoutTone::Info, route)));
        notes.extend(choices.refusal.clone().map(|refusal| (ReadoutTone::Failed, refusal)));
        if target != "asr" {
            notes.extend(list.instead.as_ref().map(|instead| (ReadoutTone::Info, tr!(words::NOT_USED, instead = instead).to_string())));
        }
        notes.extend(match &choices.locked {
            Some(locked) => Some((ReadoutTone::Info, locked.clone())),
            None => choices.elsewhere.then(|| (ReadoutTone::Info, error_words("download_busy"))),
        });
        if !notes.is_empty() {
            ui.column().w_fill().py(xsmall).gap(xsmall).children(|ui| {
                for (tone, note) in &notes {
                    status_readout(ui, theme, *tone, note);
                }
            });
        }
        if choices.loading {
            segal_cpui::loading_readout(ui, theme, &astarot_i18n::keys::model_downloads::LOADING.to_string(), 3);
            return;
        }
        let whole = self.open.contains(target);
        let shown = if whole { choices.models.len() } else { choices.first };
        // One radio button for each row: a press chooses a model, and an arrow key never does.
        let mut marks: Vec<bool> = choices.models.iter().map(|model| model.state == ChoiceState::Selected).collect();
        let gpu_max = (target == "asr").then(|| choices.models.iter().take(shown).filter(|m| m.memory.on_gpu)
            .filter_map(|m| m.memory.bytes).max()).flatten().filter(|&n| n > 0);
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-[0.0]">
                {
                    for (model, mark) in choices.models.iter().zip(&mut marks).take(shown) {
                        ui.key(("model-choice", &model.id), |ui| self.row(ui, theme, stacked, list, model, mark, gpu_max));
                    }
                }
            </col>
        });
        let more = choices.models.len() - choices.first;
        if more > 0 {
            let label = if whole { words::FEWER.to_string() } else { tr!(words::MORE, count = more).to_string() };
            ui.row().w_fill().px(xsmall).pb(xsmall).items_center().flex_wrap().children(|ui| {
                let icon = if whole { IconName::ChevronUp } else { IconName::ChevronDown };
                if ui.button(label).icon(icon).small().ghost().clicked() {
                    if !self.open.remove(target) {
                        self.open.insert(target);
                    }
                    ui.request_repaint();
                }
                if gpu_max.is_some() {
                    ui.column().w_fill().children(|_| {});
                    segal_cpui::view!(ui, theme, {
                        <text class="text-description text-secondary">{words::GPU_BAR.to_string()}</text>
                    });
                }
            });
        }
    }

    fn row(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stacked: bool, list: &ModelList, model: &ModelChoice, mark: &mut bool, gpu_max: Option<u64>) {
        let p = theme.palette;
        let (small, xsmall) = (theme.spacing.small, theme.spacing.xsmall);
        let chosen = model.state == ChoiceState::Selected;
        let usable = model.state == ChoiceState::Downloaded && list.choices.locked.is_none() && !list.choices.busy;
        let note = |ui: &mut Ui<'_>, words: &str, color: cpui::Color| {
            ui.text(words).w_fill().text_size(theme.typography.description).text_color(color);
        };
        let state = match model.state {
            ChoiceState::Selected if list.instead.is_some() => ng::STATUS_SELECTED.to_string(),
            ChoiceState::Selected => model_catalog::status::IN_USE.to_string(),
            ChoiceState::Downloaded => model_catalog::status::DOWNLOADED.to_string(),
            ChoiceState::NotDownloaded => model_catalog::status::NOT_DOWNLOADED.to_string(),
            ChoiceState::Unreadable => model_catalog::status::UNREADABLE.to_string(),
            ChoiceState::Working { ref words, .. } => words.clone(),
        };
        let show_recommended = model.recommended && model.warning.is_none() && !list.choices.any_downloaded;
        let mut pressed = RowAction::default();
        let mut trailing = |ui: &mut Ui<'_>| match &model.state {
            // Normal Selected/Downloaded states are already shown by the radio button itself;
            // only surface a trailing status label on the exception where another engine overrides it.
            ChoiceState::Selected if list.instead.is_some() => {
                ui.text(&state).text_size(theme.typography.description).text_color(p.text);
            }
            ChoiceState::Selected | ChoiceState::Downloaded => {}
            ChoiceState::NotDownloaded | ChoiceState::Unreadable => {
                let get = ui.button(words::GET.to_string()).small().outline().disabled(list.choices.busy).aria_label(review_name(&model.name));
                if get.clicked() {
                    pressed.review = Some(model.id.clone());
                }
            }
            ChoiceState::Working { stoppable, .. } => {
                let stop = ui.button(words::STOP.to_string()).small().outline().disabled(!stoppable).aria_label(stop_name(&model.name));
                if stop.clicked() {
                    pressed.cancel = Some(model.id.clone());
                }
            }
        };
        let look = Style::row().w_fill().px(xsmall).py(small).gap(small).items_center().rounded(theme.radii.small);
        let row = ui.container(look).hover(|style| if usable { style.bg(p.surface_elevated) } else { style });
        let (radio, row) = row.children_with_response(|ui| {
            let sep = tr!(astarot_i18n::keys::companion::LIST_SEPARATOR).to_string();
            let mut about = vec![state.clone()];
            about.extend(model.facts.iter().cloned());
            about.extend(show_recommended.then(|| recommended::BADGE.to_string()));
            about.extend(model.warning.clone());
            let radio = ui.radio(mark, true, "").aria_label(&model.name).aria_description(about.join(&sep))
                .disabled(!chosen && !usable).response();
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-[2.0]">
                    {
                        let asr = list.of.target == "asr";
                        let line = if asr { ui.row() } else { ui.flow() };
                        line.w_fill().gap(xsmall).items_center().children(|ui| {
                            let name = ui.text(&model.name).text_size(theme.typography.body).font_weight(FontWeight::MEDIUM);
                            if asr {
                                let resp = name.w_fill().truncate().response();
                                segal_cpui::tooltip(ui, theme, &resp, &model.name);
                            } else {
                                name.response();
                            }
                            if show_recommended {
                                ui.text(recommended::BADGE.to_string()).text_size(theme.typography.description).text_color(p.state_active);
                            }
                        });
                        if !model.facts.is_empty() {
                            ui.flow().w_fill().gap(small).items_center().children(|ui| {
                                for fact in &model.facts {
                                    ui.text(fact).text_size(theme.typography.description).text_color(p.secondary_text);
                                }
                            });
                        }
                        if model.memory.on_gpu && let Some((bytes, max)) = model.memory.bytes.zip(gpu_max) {
                            let ratio = bytes as f32 / max as f32;
                            let ink = if ratio <= 0.4 { p.success } else if ratio <= 0.7 { p.primary } else { p.state_warning };
                            ui.canvas(cpui::Sizing::FILL, 3.0).pointer_events_none().paint(|painter| {
                                let (w, h) = painter.size();
                                painter.rect(cpui::Rect::new(0., 0., w, h), p.track);
                                painter.rect(cpui::Rect::new(0., 0., w * ratio, h), ink);
                            });
                        }
                        if let ChoiceState::Working { fraction, words: arrived, .. } = &model.state {
                            note(ui, arrived, p.text);
                            progress(ui, theme, ReadoutTone::Info, &astarot_i18n::keys::model_downloads::PROGRESS.to_string(), *fraction);
                        }
                        if model.state == ChoiceState::Unreadable {
                            note(ui, &state, p.state_warning);
                        }
                        if let Some(problem) = &model.problem {
                            note(ui, problem, p.state_failed);
                        }
                        if let Some(warning) = &model.warning {
                            let badge = ui.text(model_catalog::hardware_warning::BADGE.to_string()).text_size(theme.typography.description)
                                .text_color(p.state_warning).response();
                            segal_cpui::tooltip(ui, theme, &badge, warning);
                        }
                        if stacked {
                            ui.row().w_fill().justify_end().children(&mut trailing);
                        }
                    }
                </col>
            });
            if !stacked {
                trailing(ui);
            }
            radio
        });
        if usable {
            if row.hovered() {
                ui.set_cursor(cpui::CursorIcon::Pointer);
            }
            if radio.changed() || row.clicked() {
                pressed.apply = Some((model.id.clone(), list.of.listening));
                ui.focus(&radio);
                ui.request_repaint();
            }
        }
        self.pressed.merge(pressed);
    }
}

#[cfg(test)]
mod tests {
    use super::super::search::build_node_catalog;
    use super::super::tests::sample_projects;
    use super::*;
    use crate::model_downloads::choices::tests::{catalog, memory_config};
    use astarot_core::controller::resource_budget::{Load, Machine};
    use cpui::accesskit::{Node, Role};
    use cpui::{App, Context, Offscreen};
    use serde_json::{Value, json};

    /// The models of a node, drawn alone in a panel, and what was asked for of them.
    struct Panel {
        models: NodeModels,
        lists: Vec<ModelList>,
        meta: NodeMeta,
        theme: SegalTheme,
        pressed: RowAction,
        action: Option<InspectorAction>,
    }

    impl App for Panel {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.models.frame(self.lists.clone(), false);
            let layout = InspectorRowLayout::new(&self.theme, false);
            ui.column().w(400.).children(|ui| {
                self.models.show(ui, &self.theme, &layout, false, &self.meta, &mut self.action);
            });
            self.pressed.merge(self.models.take_pressed());
        }
    }

    struct Shown(Panel, Context, Offscreen);

    impl Shown {
        /// The recognizers of `asr.mic`, or of `asr.speaker`, with `state` as the core gives it.
        fn new(node: &str, state: &Value) -> Self {
            let (_dir, config) = memory_config();
            config.update("SPEECH_SERVER_SETTINGS", |saved| {
                let mut saved = saved.clone();
                saved["profiles"]["asr"]["model"] = json!("/m/large");
                saved["profiles"]["asr"]["listening_model"] = json!("/m/large");
                saved
            });
            let mut downloads = ModelDownloads::new();
            downloads.set_for_test(&catalog(), state);
            let project = sample_projects().default;
            let place = project.graph.nodes.iter().find(|it| it.id == node).unwrap();
            let mut lists: Vec<ModelList> =
                ListOf::node(place, &project.graph).into_iter().map(|of| of.read(&downloads, &config, None)).collect();
            // There is no core to be ready.
            lists.iter_mut().for_each(|list| list.choices.locked = None);
            let meta = build_node_catalog(&project).into_iter().find(|it| it.id == node).unwrap();
            let theme = SegalTheme::lilac().with_reduced_motion(true);
            let panel = Panel { models: NodeModels::default(), lists, meta, theme, pressed: RowAction::default(), action: None };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut shown = Self(panel, ctx, Offscreen::new(400., 900., 1.).unwrap());
            shown.frames(3);
            shown
        }

        fn frames(&mut self, count: usize) {
            for _ in 0..count {
                let _ = self.1.frame(&mut self.2, &mut self.0);
            }
        }

        fn nodes(&self, role: Role) -> Vec<Node> {
            self.1.accessibility().nodes.into_iter().map(|(_, node)| node).filter(|node| node.role() == role).collect()
        }

        fn names(&self, role: Role) -> Vec<String> {
            self.nodes(role).iter().filter_map(|node| node.label().map(str::to_owned)).collect()
        }

        /// Presses at `(x, y)` of what has the name, from its left top.
        fn press(&mut self, role: Role, name: &str, at: Option<(f32, f32)>) -> RowAction {
            let node = self.nodes(role).into_iter().find(|node| node.label() == Some(name));
            let b = node.unwrap_or_else(|| panic!("no {name} in {:?}", self.names(role))).bounds().unwrap();
            let (x, y) = at.map_or(((b.x0 + b.x1) as f32 / 2., (b.y0 + b.y1) as f32 / 2.), |(x, y)| (b.x0 as f32 + x, b.y0 as f32 + y));
            self.1.input.pointer = Some((x, y));
            (self.1.input.pressed, self.1.input.down) = (true, true);
            self.frames(1);
            (self.1.input.pressed, self.1.input.down, self.1.input.released) = (false, false, true);
            self.frames(1);
            (self.1.input.released, self.1.input.pointer) = (false, None);
            self.frames(2);
            std::mem::take(&mut self.0.pressed)
        }
    }

    fn two_here() -> Value {
        json!({ "jobs": {}, "downloaded": { "large": { "model": "/m/large" }, "here": { "model": "/m/here" } } })
    }

    #[test]
    fn a_node_lists_the_models_of_its_kind_for_the_input_it_hears() {
        let project = sample_projects().default;
        let of = |id: &str| {
            let node = project.graph.nodes.iter().find(|node| node.id == id).unwrap();
            ListOf::node(node, &project.graph)
        };
        assert_eq!(of("asr.mic"), [ListOf { target: "asr", listening: false, irodori_cpu: false }]);
        assert_eq!(of("asr.speaker"), [ListOf { target: "asr", listening: true, irodori_cpu: false }]);
        assert_eq!(of("tts.self").iter().map(|list| list.target).collect::<Vec<_>>(), ["japanese", "multilingual"]);
        assert_eq!(of("tx.send"), []);
        assert_eq!(of("in.mic"), []);
    }

    #[test]
    fn a_list_says_what_the_settings_use_in_its_place() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, config) = memory_config();
        let mut downloads = ModelDownloads::new();
        downloads.set_for_test(&catalog(), &two_here());
        let set = |name: &str, field: &str, value: &str| {
            config.update(name, |saved| {
                let mut saved = saved.clone();
                saved[field] = json!(value);
                saved
            });
        };
        let instead = |target| ListOf { target, listening: false, irodori_cpu: false }.read(&downloads, &config, None).instead;
        set("REALTIME_ASR_SETTINGS", "server", "bundled");
        assert_eq!(["asr", "japanese", "multilingual"].map(instead), [None, None, None]);
        set("REALTIME_ASR_SETTINGS", "server", "external");
        set("VOICE_SETTINGS", "multilingual_server", "external");
        let external = Some(speech_servers::EXTERNAL.to_string());
        assert_eq!(["asr", "japanese", "multilingual"].map(instead), [external.clone(), None, external.clone()]);
        set("VOICE_SETTINGS", "japanese_server", "external");
        assert_eq!(instead("japanese"), external);
        // The node runs with speech.cpp, whatever engines the settings use.
        set("VOICE_SETTINGS", "japanese_server", "bundled");
        set("REALTIME_ASR_SETTINGS", "server", "bundled");
        set("VOICE_SETTINGS", "japanese_engine", "voicevox_core");
        config.set("SELECTED_TRANSCRIPTION_ENGINE", json!("Deepgram")).unwrap();
        assert_eq!(["asr", "japanese"].map(instead), [None, None]);
    }

    #[test]
    fn a_press_anywhere_on_a_downloaded_model_chooses_it_for_its_input() {
        let _lang = astarot_i18n::testing::use_language("en");
        for (node, listening) in [("asr.mic", false), ("asr.speaker", true)] {
            let mut shown = Shown::new(node, &two_here());
            let chosen = RowAction { apply: Some(("here".into(), listening)), ..RowAction::default() };
            assert_eq!(shown.press(Role::RadioButton, "Here", None), chosen);
            // The facts at the right of the radio button are the row's own.
            assert_eq!(shown.press(Role::RadioButton, "Here", Some((180., 8.))), chosen);
            assert_eq!(shown.press(Role::RadioButton, "Large", None), RowAction::default(), "it is chosen already");
        }
    }

    #[test]
    fn an_arrow_key_never_changes_the_model() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new("asr.mic", &two_here());
        shown.press(Role::RadioButton, "Here", None);
        for key in [cpui::Key::Up, cpui::Key::Down] {
            shown.1.input.keys.push(key);
            shown.frames(2);
        }
        assert_eq!(shown.0.pressed, RowAction::default());
        let tree = shown.1.accessibility();
        let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, node)| node.label());
        assert_eq!(focused, Some("Here"), "the keys went to the pressed model");
    }

    #[test]
    fn a_model_that_is_not_here_opens_its_review_and_one_on_its_way_can_be_stopped() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new("asr.mic", &two_here());
        assert_eq!(shown.press(Role::Button, &review_name("Small"), None), RowAction { review: Some("small".into()), ..RowAction::default() });
        assert_eq!(shown.press(Role::RadioButton, "Small", None), RowAction::default(), "the row alone downloads nothing");

        let mut state = two_here();
        state["jobs"]["small"] = json!({ "job_id": "1", "phase": "downloading", "received_bytes": 1, "total_bytes": 4 });
        let mut shown = Shown::new("asr.mic", &state);
        assert_eq!(shown.press(Role::Button, &stop_name("Small"), None), RowAction { cancel: Some("small".into()), ..RowAction::default() });
        assert_eq!(shown.press(Role::RadioButton, "Here", None), RowAction::default(), "a change waits for the download");
    }

    #[test]
    fn the_other_models_come_on_a_press_and_a_lock_says_why_none_can_be_chosen() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new("asr.mic", &json!({ "jobs": {}, "downloaded": {} }));
        assert_eq!(shown.names(Role::RadioButton).len(), 3);
        let more = tr!(words::MORE, count = 1).to_string();
        shown.press(Role::Button, &more, None);
        assert_eq!(shown.names(Role::RadioButton).len(), 4);
        shown.press(Role::Button, &words::FEWER.to_string(), None);
        assert_eq!(shown.names(Role::RadioButton).len(), 3);

        let mut shown = Shown::new("asr.mic", &two_here());
        shown.0.lists[0].choices.locked = Some("why".into());
        shown.frames(3);
        assert_eq!(shown.press(Role::RadioButton, "Here", None), RowAction::default());
        let said = shown.1.accessibility().nodes.iter().any(|(_, node)| [node.label(), node.value()].contains(&Some("why")));
        assert!(said, "the reason is not shown");
    }

    #[test]
    fn the_catalog_is_one_press_away() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new("asr.mic", &two_here());
        shown.press(Role::Button, &ng::sidebar::CATALOG.to_string(), None);
        assert_eq!(shown.0.action, Some(InspectorAction::Catalog));
    }

    fn outlook(prediction: Prediction) -> Outlook {
        Outlook {
            machine: Machine::default(), vram_limit: None, ram_limit: None, predictions: [prediction; 6], on: [false; 6],
            kinds: [None; 6], recognition_apart: false, left_running: Load::default(), after_stop: Load::default(),
        }
    }

    #[test]
    fn the_translation_badge_never_hides_gpu_memory_or_an_unmeasured_estimate() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut models = NodeModels::default();
        let mut badge = |vram, measured| {
            models.set_outlook_for_test(Some(outlook(Prediction {
                load: Load { vram, ram: 1 << 30 }, measured, ..Prediction::default()
            })));
            models.translation_ram()
        };
        assert_eq!(badge(0, true).as_deref(), Some("RAM ≈1.0 GiB"));
        assert_eq!(badge(1 << 30, true), None);
        assert_eq!(badge(0, false), None);
    }

    #[test]
    fn the_use_of_a_node_is_that_of_the_resources_page() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new("asr.mic", &two_here());
        let (meta, models) = (&shown.0.meta, &mut shown.0.models);
        let mut said = |prediction: Option<Prediction>, running: bool| {
            models.set_outlook_for_test(prediction.map(outlook));
            models.usage(meta, false, running).unwrap()
        };
        let load = |vram: u64, ram: u64, measured: bool| Some(Prediction { load: Load { vram, ram }, measured, ..Prediction::default() });
        let gib = 1_u64 << 30;
        assert_eq!(said(load(2 * gib, gib, true), true), "Estimated use: GPU memory about 2.0 GiB, Main memory about 1.0 GiB");
        assert_eq!(said(load(0, gib, true), false), "Estimated use while running: Main memory about 1.0 GiB");
        assert_eq!(said(load(gib, 0, false), true), format!("Estimated use: GPU memory about 1.0 GiB ({})", resource_text::UNMEASURED_BADGE));
        // Without a measurement, or before the model can start, the figure of its card stands in.
        assert_eq!(said(load(0, 0, false), true), "Estimated use: GPU memory about 3.0 GiB");
        assert_eq!(said(load(0, 0, true), false), "Estimated use while running: GPU memory about 3.0 GiB");
        assert_eq!(said(None, true), format!("Estimated use: {}", resource_text::STATE_UNMEASURED));
    }

    #[test]
    fn a_node_says_no_use_without_a_model_or_with_none_chosen() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut shown = Shown::new("asr.mic", &two_here());
        shown.0.models.set_outlook_for_test(None);
        let mut other = shown.0.meta.clone();
        other.kind = "core.chatbox".into();
        assert_eq!(shown.0.models.usage(&other, false, true), None);
        shown.0.lists[0].choices.models.iter_mut().for_each(|model| model.state = ChoiceState::NotDownloaded);
        shown.frames(1);
        assert_eq!(shown.0.models.usage(&shown.0.meta, false, true), None);
        // Another engine is chosen, and its use is known without a model of this list.
        shown.0.lists[0].instead = Some("Google".into());
        shown.0.models.set_outlook_for_test(Some(outlook(Prediction::default())));
        shown.frames(1);
        assert_eq!(shown.0.models.usage(&shown.0.meta, false, true).as_deref(), Some("Estimated use: No model runs in the app"));
    }

    #[test]
    fn recommended_badge_stays_hidden_when_a_downloaded_model_is_verifying_or_unreadable() {
        let _lang = astarot_i18n::testing::use_language("en");
        let verifying = json!({
            "jobs": {
                "here": { "action": "verify", "phase": "verifying", "received_bytes": 1, "total_bytes": 2 }
            },
            "downloaded": { "here": { "model": "/m/here" } }
        });
        let mut shown = Shown::new("asr.mic", &verifying);
        assert!(shown.0.lists[0].choices.any_downloaded);
        shown.0.lists[0].choices.models.iter_mut().for_each(|model| model.recommended = true);
        shown.frames(2);
        let badge = recommended::BADGE.to_string();
        let has_badge = |shown: &Shown| {
            shown.1.accessibility().nodes.iter().any(|(_, node)| [node.label(), node.value()].contains(&Some(badge.as_str())))
        };
        assert!(!has_badge(&shown), "verifying a downloaded model must not make the recommended badge reappear");

        shown.0.lists[0].choices.models.iter_mut().for_each(|model| model.state = ChoiceState::Unreadable);
        shown.frames(2);
        assert!(!has_badge(&shown), "an unreadable downloaded model must not make the recommended badge reappear");

        shown.0.lists[0].choices.any_downloaded = false;
        shown.frames(2);
        assert!(has_badge(&shown), "without any downloaded model, the recommended badge is shown");

        for model in &mut shown.0.lists[0].choices.models {
            model.warning = Some("Insufficient memory".into());
        }
        shown.frames(2);
        assert!(!has_badge(&shown), "a hardware warning takes precedence over the badge");
    }

    #[test]
    fn irodori_cpu_node_filters_to_v5_models_adds_codec_decoder_and_ignores_external_speechcpp() {
        let (_dir, config) = crate::model_downloads::choices::tests::memory_config();
        let mut voice = config.get("VOICE_SETTINGS");
        voice["japanese_server"] = json!("external");
        config.set("VOICE_SETTINGS", voice).unwrap();

        let mut downloads = ModelDownloads::new();
        let catalog = json!({
            "catalog_version": "1",
            "models": [
                {
                    "id": "irodori-v5-pdd4-q8", "name": "Irodori v5 PDD4", "target": "japanese", "license": "MIT",
                    "total_bytes": 1_759_757_216_u64, "speech": { "default": true },
                    "profile": { "memory_bytes": 3_000_000_000_u64, "cpu": "impractical" }
                },
                {
                    "id": "irodori-v41-f16", "name": "Irodori v4.1", "target": "japanese", "license": "MIT",
                    "total_bytes": 2_000_000_000_u64, "speech": { "default": true },
                    "profile": { "memory_bytes": 3_000_000_000_u64, "cpu": "impractical" }
                },
                {
                    "id": "irodori-fast-24k", "name": "Irodori fast-24k", "target": "codec_decoder", "license": "MIT",
                    "total_bytes": 146_453_769_u64, "speech": { "default": true },
                    "profile": { "memory_bytes": 150_000_000_u64, "cpu": "comfortable" }
                }
            ]
        });
        downloads.set_for_test(&catalog, &json!({ "jobs": {}, "downloaded": {} }));
        let node = GraphNode { id: "tts.cpu".into(), kind: "core.tts.irodori_cpu".into(), version: 2, xy: [0, 0], settings: Default::default() };
        let lists: Vec<ModelList> = ListOf::node(&node, &FreeGraph::default())
            .into_iter()
            .map(|of| of.read(&downloads, &config, None))
            .collect();
        assert_eq!(lists.len(), 2);
        assert_eq!(lists[0].of.target, "japanese");
        assert_eq!(lists[1].of.target, "codec_decoder");
        assert_eq!(lists[0].instead, None, "irodori-cpu is unaffected by external speech.cpp");
        let ids: Vec<&str> = lists[0].choices.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["irodori-v5-pdd4-q8"], "v4.1 is excluded from irodori-cpu");
        assert_eq!(lists[0].choices.models[0].warning, None, "speech.cpp CPU impractical warning is suppressed");
        assert!(!lists[0].choices.models[0].memory.on_gpu);
        assert_eq!(lists[1].choices.models.len(), 1);
        assert_eq!(lists[1].choices.models[0].id, "irodori-fast-24k");
    }
}
