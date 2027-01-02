//! The Resources screen beside the sidebar: the memory's card, and what each model of a workflow
//! takes of it.
//!
//! - What is measured belongs to a process and not to a node, so only the estimates are told apart
//!   by node. Each says so with its words and never stands in the measured bar.
//! - Nodes that run on the same model are one row, as the model is in memory once.

use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::runtimes;
use astarot_core::controller::resource_budget::{Load, Outlook, Prediction, Resource};
use astarot_i18n::keys::cpui::resources as text;
use astarot_i18n::keys::node_graph::{resources as words, sidebar};
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Font, FontWeight, IconName, Rect, Sizing, Ui};
use segal_cpui::{ReadoutTone, SegalTheme};

use super::node_models::{feature_of, is_listening};
use super::search::{NodeMeta, build_node_catalog};
use super::sidebar::preview_notice;
use super::{Leaving, NodeGraphAction, NodeGraphContext, NodeGraphViewState, catalog, inspector};
use crate::feature_switches::Feature;
use crate::io_flow::format_bytes;
use crate::resources_page::{BarSegment, Ruler, SegmentStyle, build_memory_graph, feature_index, graph_of_nodes, show_memory};
use crate::settings_frame::PageId;

/// The lengths of a row at the UI scaling 100%.
const ROW: f32 = 46.;
const TILE: f32 = 28.;
const NAME: f32 = 170.;
const AMOUNT: f32 = 110.;
/// Under this the bar of a row stands under its name.
const ONE_LINE: f32 = 550.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running,
    /// Safe mode keeps it from starting.
    Held,
    Stopped,
}

/// A model that a workflow runs with, and the nodes that use it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Use {
    kind: String,
    /// The first of the nodes, which "Open" leads to.
    node: String,
    name: String,
    nodes: usize,
    load: Load,
    measured: bool,
    state: State,
    /// Whether multiple aggregated nodes share one in-app model server.
    shares_server: bool,
}

impl Use {
    fn title(&self) -> String {
        if self.nodes == 1 { self.name.clone() } else { tr!(words::NODES, name = catalog::display_kind_name(&self.kind), count = self.nodes).to_string() }
    }
}

/// The models (and external plugins as an unmeasured slot) of `project` in the order of its nodes.
fn uses(
    project: &Project,
    outlook: &Outlook,
    held: &[Feature],
    workflow_running: bool,
    faulted_plugins: &std::collections::HashSet<String>,
) -> Vec<Use> {
    let mut found: Vec<(Option<Feature>, Use)> = Vec::new();
    for meta in build_node_catalog(project) {
        let Some(node) = project.graph.nodes.iter().find(|node| node.id == meta.id) else { continue };
        if meta.kind == "core.plugin" {
            let state = if workflow_running
                && project.graph.node_is_enabled_in_graph(&meta.id)
                && !faulted_plugins.contains(&meta.id)
            {
                State::Running
            } else {
                State::Stopped
            };
            let new = new_use(meta, Load::default(), false, state, false);
            match found.iter_mut().find(|(other, each)| other.is_none() && each.kind == "core.plugin") {
                None => found.push((None, new)),
                Some((_, old)) => {
                    old.nodes += 1;
                    if old.state != State::Running && new.state == State::Running {
                        old.state = State::Running;
                    }
                }
            }
            continue;
        }
        let Some(feature) = feature_of(&meta.kind, is_listening(node, &project.graph)) else { continue };
        let index = feature_index(feature);
        // The prediction is of the engine in use. What another one would take is not known, unless
        // it runs outside the app and takes nothing here.
        let in_use = outlook.predicts(index, &meta.kind);
        let prediction = if in_use { outlook.predictions[index] } else { Prediction::default() };
        let elsewhere = !in_use && runtimes::runtime_of(&meta.kind).is_some_and(|runtime| !runtime.in_app());
        if elsewhere || prediction.measured && prediction.load == Load::default() {
            continue;
        }
        // The two kinds of recognition share one server, unless Listening has its own.
        let recognition = |feature| matches!(feature, Feature::MicInput | Feature::Listening);
        let same = |other: Option<Feature>| other.is_some_and(|other| other == feature || !outlook.recognition_apart && recognition(other) && recognition(feature));
        let state = if !in_use { State::Stopped } else if outlook.on[index] { State::Running } else if held.contains(&feature) { State::Held } else { State::Stopped };
        let new = new_use(meta, prediction.load, prediction.measured, state, true);
        match found.iter_mut().find(|(other, each)| each.kind == new.kind && same(*other)) {
            None => found.push((Some(feature), new)),
            Some((_, old)) => {
                old.nodes += 1;
                old.load = Load { vram: old.load.vram.max(new.load.vram), ram: old.load.ram.max(new.load.ram) };
                old.measured &= new.measured;
                if old.state != State::Running && new.state != State::Stopped {
                    old.state = new.state;
                }
            }
        }
    }
    found.into_iter().map(|(_, each)| each).collect()
}

fn new_use(meta: NodeMeta, load: Load, measured: bool, state: State, shares_server: bool) -> Use {
    Use { kind: meta.kind, node: meta.id, name: meta.title, nodes: 1, load, measured, state, shares_server }
}

/// The parts of the estimate's bar, one for each model.
fn parts(uses: &[Use], resource: Resource, theme: &SegalTheme) -> Vec<BarSegment> {
    let bytes = |load: Load| match resource {
        Resource::Vram => load.vram,
        Resource::Ram => load.ram,
    };
    uses.iter()
        .filter(|each| bytes(each.load) > 0)
        .map(|each| BarSegment {
            label: each.title(),
            bytes: bytes(each.load),
            color: catalog::kind_visual(&each.kind, theme).1,
            style: if each.state == State::Running { SegmentStyle::Estimated } else { SegmentStyle::EstimatedOff },
        })
        .collect()
}

/// Standard `setting_group` surface for Resources modal groups: 15px outer heading (with
/// optional stopped badge + info mark), 12px radius, borderless, no row dividers (Decision Set 694 D-2).
fn card(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str, stopped: bool, body: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
        segal_cpui::view!(ui, theme, {
            <row class="w-full items-center gap-sm">
                {
                    ui.text(title).w_fill()
                    .aria_role(Role::Heading)
                    .aria_label(title)
                    .text_size(theme.typography.subheading)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.palette.secondary_text);
                    if stopped {
                        let badge = words::OFF_BADGE.to_string();
                        let tip = format!("{}\n{}", words::OFF, words::OFF_HINT);
                        ui.row().items_center().gap(theme.spacing.xsmall).children(|ui| {
                            ui.row()
                                .px(theme.spacing.small)
                                .py(2.0)
                                .rounded(theme.radii.control)
                                .bg(theme.palette.surface_elevated)
                                .children(|ui| {
                                    ui.text(&badge)
                                        .text_size(theme.typography.description)
                                        .text_color(theme.palette.secondary_text);
                                });
                            crate::resources_page::info(ui, theme, &badge, &tip);
                        });
                    }
                }
            </row>
        });
        ui.column()
            .w_fill()
            .px(theme.spacing.medium)
            .py(theme.spacing.small)
            .gap(theme.spacing.xsmall)
            .bg(theme.palette.surface)
            .rounded(theme.radii.group)
            .children(body);
    });
}

impl NodeGraphViewState {
    /// Whether the screen is shown, so that the memory is measured for it.
    pub(crate) fn shows_resources(&self) -> bool {
        self.sidebar.shows_resources()
    }

    /// Returns the first of its buttons.
    pub(crate) fn resource_cards(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool, actions: &mut Vec<NodeGraphAction>) -> Option<cpui::Response> {
        let theme = cx.theme;
        let (mut open, mut first) = (None, None);
        segal_cpui::view!(ui, theme, {
            <row class="w-full justify-end flex-wrap gap-sm items-center">
                {
                    // Do not offer a dead link in builds without the resource page.
                    if let Some(page) = PageId::from_id("resources") {
                        let label = sidebar::RESOURCE_SETTINGS.to_string();
                        let button = ui.button(&label).outline().small().icon(IconName::Settings).aria_label(&label).response();
                        first.get_or_insert(button);
                        if button.clicked() && !blocked {
                            if self.sidebar.shows_resources() {
                                self.sidebar.leave_resources_for_settings();
                            }
                            actions.push(NodeGraphAction::OpenCommonSettings(Some(page)));
                        }
                    }
                    let catalog_label = sidebar::CATALOG.to_string();
                    let catalog = ui.button(&catalog_label).outline().small().icon(IconName::Cube).aria_label(&catalog_label).response();
                    first.get_or_insert(catalog);
                    if catalog.clicked() && !blocked {
                        actions.push(NodeGraphAction::OpenModelDialog);
                    }
                }
            </row>
        });
        let snap = std::mem::take(&mut self.resources);
        // What runs is what uses the memory. With nothing on, the open workflow says what it would.
        let running = self.sidebar.running.clone();
        let project = running.clone().unwrap_or_else(|| self.current_project(cx.projects));
        let held: Vec<Feature> = snap.held.iter().map(|held| held.feature).collect();
        let known = project.unresolved.is_empty();
        let workflow_running = running.is_some();
        let faulted_plugins = self.plugins.faulted_nodes(&project);
        let uses = snap.outlook.filter(|_| known).map(|outlook| uses(&project, &outlook, &held, workflow_running, &faulted_plugins));
        let plugin_summary = project.plugin_resource_summary();
        // A PC without a GPU of its own runs everything in the main memory.
        let resource = if build_memory_graph(&snap, theme, Resource::Vram, None).is_some() || build_memory_graph(&snap, theme, Resource::Ram, None).is_none() {
            Resource::Vram
        } else {
            Resource::Ram
        };
        let totals = |resource| {
            let uses = uses.as_deref().unwrap_or_default();
            graph_of_nodes(&snap, theme, resource, parts(uses, resource, theme), uses.iter().any(|each| !each.measured))
        };
        let data = totals(resource);
        let title = if resource == Resource::Vram { text::SECTION_VRAM } else { text::SECTION_RAM };
        card(ui, theme, &title.to_string(), false, |ui| {
            ui.row().w_fill().flex_wrap().gap(theme.spacing.small).children(|ui| {
                if resource == Resource::Vram && let Some(name) = &snap.usage.gpu_name {
                    ui.text(name).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                }
                if let Some(limit) = data.as_ref().and_then(|data| data.limit) {
                    ui.text(tr!(sidebar::MEMORY_LIMIT, limit = format_bytes(Some(limit))).to_string())
                        .text_size(theme.typography.description);
                }
            });
            // On a short window keep the figures and the first breakdown rows together.
            let compact = cx.height < 620. * theme.ui_scaling_percent as f32 / 100.;
            if compact && let Some(data) = &data {
                crate::resources_page::show_memory_warning(ui, theme, &snap);
                crate::resources_page::memory_summary(ui, theme, data, false, snap.outlook.is_some());
            } else {
                show_memory(ui, theme, &snap, data.as_ref(), resource);
            }
            if resource == Resource::Vram && let Some(ram) = totals(Resource::Ram) {
                crate::resources_page::memory_summary(ui, theme, &ram, true, snap.outlook.is_some());
            }
            if let Some(reason) = self.preview_refusal {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Warning} message={&preview_notice(reason)} />
                });
            }
        });
        if let Some(uses) = &uses {
            let name = if project.id == 0 || project.name.trim().is_empty() { sidebar::DEFAULT_NAME.to_string() } else { project.name.clone() };
            // By its name: it comes in after the buttons under it, which keep the keyboard.
            ui.key("breakdown", |ui| card(ui, theme, &tr!(words::BREAKDOWN, name = name).to_string(), !uses.is_empty() && !workflow_running, |ui| {
                let ruler = data.as_ref().map(|data| Ruler::own(data, resource));
                open = breakdown(ui, theme, uses, ruler.as_ref(), workflow_running);
                if uses.is_empty() {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full text-description text-muted">{words::NONE.to_string()}</text>
                    });

                }
            }));
        }
        if plugin_summary.total_nodes > 0 {
            ui.key("plugin-limits", |ui| {
                card(ui, theme, &words::PLUGIN_LIMITS_HEADING.to_string(), false, |ui| {
                    let small = theme.typography.description;
                    let p = theme.palette;
                    let serial = tr!(
                        words::PLUGIN_LIMITS_SERIAL,
                        depth = plugin_summary.max_serial_depth,
                        limit = plugin_summary.serial_stage_limit
                    )
                    .to_string();
                    let timeout = tr!(
                        words::PLUGIN_LIMITS_TIMEOUT,
                        chain_sec = plugin_summary.chain_timeout_ms / 1000,
                        stage_sec = plugin_summary.stage_timeout_ms / 1000
                    )
                    .to_string();
                    ui.flow().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
                        for pill in [serial, timeout] {
                            ui.row()
                                .px(theme.spacing.small)
                                .py(3.0)
                                .bg(p.surface_elevated)
                                .border(1.0, p.border)
                                .rounded(theme.radii.control)
                                .children(|ui| {
                                    ui.text(pill).text_size(small).text_color(p.text);
                                });
                        }
                        crate::resources_page::quiet_line_with_hint(
                            ui,
                            theme,
                            &text::STATE_UNMEASURED.to_string(),
                            &words::PLUGIN_LIMITS_UNMEASURED.to_string(),
                        );
                    });
                });
            });
        }
        self.resources = snap;
        if let Some(node) = open.filter(|_| !blocked) {
            if ui.is_dialog_open(crate::settings::SIDEBAR_DIALOG) {
                ui.close_dialog(crate::settings::SIDEBAR_DIALOG);
            }
            if project.id == self.current_plan_id() {
                self.close_sidebar_page();
                self.show_node(node, cx);
            } else {
                self.ask_to_leave(Leaving::OpenNode { id: project.id, node });
            }
        }
        first
    }
}

/// One line for each model, relative to the largest shown estimate. Returns the node to open.
fn breakdown(ui: &mut Ui<'_>, theme: &SegalTheme, uses: &[Use], ruler: Option<&Ruler>, workflow_running: bool) -> Option<String> {
    let p = theme.palette;
    let scale = theme.ui_scaling_percent as f32 / 100.;
    let small = theme.typography.description;
    let wide = ui.available_width() >= ONE_LINE * scale;
    let mut open = None;
    let said = |state: State| match state {
        State::Running => words::RUNNING.to_string(),
        State::Held => words::HELD.to_string(),
        // When the workflow itself is off, avoid repeating "Stopped" on every row.
        State::Stopped if !workflow_running => String::new(),
        State::Stopped => words::STOPPED.to_string(),
    };
    let displayed = |each: &Use| {
        let bytes = ruler.map_or(each.load.vram, |ruler| ruler.of_load(each.load));
        if bytes == 0 { each.load.ram } else { bytes }
    };
    let largest = uses.iter().map(displayed).max().unwrap_or(0).max(1);
    // The bars end at one place, whatever the rows say.
    let state_width = uses
        .iter()
        .map(|each| {
            let label = said(each.state);
            if label.is_empty() { 0. } else { ui.font_system().measure(Font::ui(small), &label).ceil() + 1. }
        })
        .fold(0., f32::max);
    segal_cpui::view!(ui, theme, {
        <col class="w-full gap-xs">
            {
                for each in uses {
                    let on = each.state == State::Running;
                    let title = each.title();
                    let color = catalog::kind_visual(&each.kind, theme).1;
                    let bytes = ruler.map_or(each.load.vram, |ruler| ruler.of_load(each.load));
                    let ram = each.load.vram == 0 || ruler.is_some_and(|r| r.resource == Resource::Ram);
                    let amount = if !each.measured && each.load == Load::default() {
                        text::STATE_UNMEASURED.to_string()
                    } else if ram && each.load.ram > 0 {
                        format!("{} {}", astarot_i18n::keys::resource_usage::short::RAM, format_bytes(Some(each.load.ram)))
                    } else {
                        format!("{} {}", astarot_i18n::keys::resource_usage::short::VRAM, format_bytes(Some(bytes)))
                    };
                    let shared = each.shares_server && each.nodes > 1;
                    let shared_note = shared.then(|| astarot_i18n::keys::node_graph::multi_input::SHARED_SERVER_SUMMARY.to_string());
                    let name = |ui: &mut Ui<'_>| {
                        let row = ui.row().gap(theme.spacing.small + theme.spacing.xsmall).items_center();
                        (if wide { row } else { row.w_fill() }).children(|ui| {
                            inspector::kind_tile(ui, theme, &each.kind, TILE, scale);
                            let column = ui.row().items_center().gap(theme.spacing.xsmall);
                            (if wide { column.w((NAME * scale).round()) } else { column.w_fill() }).children(|ui| {
                                let shown = ui.text(&title).w_fill().text_size(theme.typography.body).truncate().response();
                                segal_cpui::tooltip(ui, theme, &shown, shared_note.as_ref().map_or_else(|| title.clone(), |note| format!("{title}\n{note}")));
                                if let Some(note) = &shared_note {
                                    ui.row().bg(p.surface_elevated).rounded(4.).px(theme.spacing.xsmall).children(|ui| {
                                        ui.text(words::SHARED.to_string()).aria_label(note).text_size(small).text_color(p.secondary_text);
                                    });
                                }
                            });
                        });
                    };
                    let bar = |ui: &mut Ui<'_>| {
                        ui.canvas(Sizing::FILL, (8. * scale).round()).pointer_events_none().paint(|painter| {
                            let (w, h) = painter.size();
                            painter.rounded(Rect::new(0., 0., w, h), h * 0.5, p.track);
                            let part = (displayed(each) as f64 / largest as f64) as f32 * w;
                            if part > 0. {
                                painter.rounded(Rect::new(0., 0., part, h), (h.min(part)) * 0.5, color.alpha(if on { 1. } else { 0.4 }));
                            }
                        });
                    };
                    let state = |ui: &mut Ui<'_>| {
                        if state_width <= 0. {
                            return;
                        }
                        let label = said(each.state);
                        let tint = if each.state == State::Held { p.state_warning } else { p.secondary_text };
                        ui.column().w(state_width).children(|ui| {
                            if !label.is_empty() {
                                ui.text(label).text_size(small).text_color(tint).truncate();
                            }
                        });
                    };
                    let figure = |ui: &mut Ui<'_>| {
                        ui.column().min_w((AMOUNT * scale).round()).items_end().children(|ui| {
                            let shown = ui.text(&amount).mono().text_size(small).response();
                            if !each.measured && each.load != Load::default() {
                                segal_cpui::tooltip(ui, theme, &shown, text::UNMEASURED_HINT.to_string());
                            }
                        });
                    };
                    let mut button = |ui: &mut Ui<'_>| {
                        let label = tr!(words::OPEN_NODE, name = title.clone()).to_string();
                        let button = crate::setting_rows::text_link_labeled(ui, theme, &words::OPEN.to_string(), &label, None);
                        segal_cpui::tooltip(ui, theme, &button, &label);
                        if button.clicked() {
                            open = Some(each.node.clone());
                        }
                    };
                    ui.key(("model-use", &each.node), |ui| {
                        if wide {
                            ui.row().w_fill().min_h((ROW * scale).round()).gap(theme.spacing.small + theme.spacing.xsmall).items_center().children(|ui| {
                                name(ui);
                                bar(ui);
                                state(ui);
                                figure(ui);
                                button(ui);
                            });
                        } else {
                            segal_cpui::view!(ui, theme, {
                                <col class="w-full py-sm gap-xs">
                                    <row class="w-full gap-sm items-center">
                                        {
                                            name(ui);
                                            button(ui);
                                        }
                                    </row>
                                    <row class="w-full gap-sm items-center">
                                        {
                                            bar(ui);
                                            state(ui);
                                            figure(ui);
                                        }
                                    </row>
                                </col>
                            });
                        }
                    });
                }
            }
        </col>
    });
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_graph::{DetailDrawer, NodeGraphView, tests::sample_projects};
    use crate::resources_page::{MeasuredMemory, UsageReading, UsageState};
    use crate::{LiveAudienceSummary, VoiceState};
    use astarot_core::controller::resource_budget::Machine;
    use astarot_core::gpu_memory::AppUsage;
    use cpui::{App, Context, Offscreen};

    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;

    /// Translation in the main memory, recognition, chat reading on the CPU, a voice and RVC.
    fn outlook(on: [bool; 6]) -> Outlook {
        let loads = [(0, 674), (1007, 168), (1007, 168), (0, 56), (2888, 219), (1341, 1019)];
        Outlook {
            machine: Machine { gpu: Some(12 * GIB), ram: Some(32 * GIB) },
            vram_limit: Some(8 * GIB),
            ram_limit: Some(28 * GIB),
            predictions: loads.map(|(vram, ram)| Prediction { load: Load { vram: vram * MIB, ram: ram * MIB }, measured: true, ..Default::default() }),
            kinds: [None, Some("core.asr.speechcpp"), Some("core.asr.speechcpp"), None, Some("core.tts.speechcpp"), None],
            on,
            recognition_apart: false,
            left_running: Load::default(),
            after_stop: Load::default(),
        }
    }

    fn kinds(uses: &[Use]) -> Vec<(&str, usize, State)> {
        uses.iter().map(|each| (each.kind.as_str(), each.nodes, each.state)).collect()
    }

    #[test]
    fn nodes_on_one_model_are_one_row_and_count_once() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let project = sample_projects().default;
        let all = |kind: &str| project.graph.nodes.iter().filter(|node| node.kind == kind).count();
        let (asr, translate) = (all("core.asr.speechcpp"), all("core.translate"));
        assert!(asr > 1 && translate > 1, "the default workflow has several of both");
        let no_faults = std::collections::HashSet::new();
        let mut looked = outlook([true, true, false, false, false, false]);
        let shared = uses(&project, &looked, &[Feature::Rvc], true, &no_faults);
        let recognition: Vec<_> = kinds(&shared).into_iter().filter(|(kind, ..)| *kind == "core.asr.speechcpp").collect();
        assert_eq!(recognition, [("core.asr.speechcpp", asr, State::Running)], "one server for both");
        assert!(kinds(&shared).contains(&("core.translate", translate, State::Running)));
        assert!(kinds(&shared).contains(&("core.rvc", 1, State::Held)));
        assert!(kinds(&shared).iter().any(|(kind, _, state)| kind.starts_with("core.tts") && *state == State::Stopped));
        let vram: u64 = parts(&shared, Resource::Vram, &SegalTheme::lilac()).iter().map(|part| part.bytes).sum();
        assert_eq!(vram, (1007 + 2888 + 1341) * MIB, "translation and chat reading stay out of the GPU's bar");
        assert!(shared.iter().find(|each| each.kind == "core.translate").unwrap().title().contains(&translate.to_string()));

        looked.recognition_apart = true;
        let apart = uses(&project, &looked, &[], true, &no_faults);
        assert_eq!(kinds(&apart).iter().filter(|(kind, ..)| *kind == "core.asr.speechcpp").count(), 2);
        // An engine that runs elsewhere takes nothing here.
        looked.predictions[0].load = Load::default();
        assert!(!kinds(&uses(&project, &looked, &[], true, &no_faults)).iter().any(|(kind, ..)| *kind == "core.translate"));
        looked.predictions[0].measured = false;
        assert!(kinds(&uses(&project, &looked, &[], true, &no_faults)).iter().any(|(kind, ..)| *kind == "core.translate"), "not measured is not nothing");
    }

    #[test]
    fn resources_screen_shows_plugin_unmeasured_slot_and_serial_timeout_limits() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut projects = sample_projects();
        let plugin_id = projects.default.graph.add_node("core.plugin", [400, 300]).unwrap();
        let looked = outlook([false; 6]);
        let no_faults = std::collections::HashSet::new();
        let rows = uses(&projects.default, &looked, &[], false, &no_faults);
        let plugin_row = rows.iter().find(|u| u.kind == "core.plugin").expect("plugin row appears as unmeasured");
        assert!(!plugin_row.measured);
        assert!(!plugin_row.shares_server);
        assert_eq!(plugin_row.node, plugin_id);
        assert_eq!(plugin_row.load, Load::default());

        for width in [1280., 640.] {
            let mut host = Host(NodeGraphView::new(), projects.clone(), width);
            host.0.sidebar.show_resources();
            host.0.resources = crate::resources_page::ResourcesSnapshot {
                outlook: Some(outlook([false; 6])),
                ..Default::default()
            };
            let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(width, 900., 1.).unwrap();
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            let tree = ctx.accessibility();
            let texts: Vec<_> = tree.nodes.iter().flat_map(|(_, node)| [node.label(), node.value()]).flatten().map(str::to_owned).collect();
            let expected_serial = tr!(
                words::PLUGIN_LIMITS_SERIAL,
                depth = 0usize,
                limit = astarot_core::plugin::MAX_SERIAL_STAGES
            )
            .to_string();
            let expected_timeout = tr!(
                words::PLUGIN_LIMITS_TIMEOUT,
                chain_sec = astarot_core::plugin::MAX_CHAIN_TIMEOUT.as_secs(),
                stage_sec = astarot_core::plugin::STAGE_TIMEOUT.as_secs()
            )
            .to_string();
            assert!(texts.contains(&words::PLUGIN_LIMITS_HEADING.to_string()), "{width}: {texts:?}");
            assert!(texts.contains(&expected_serial), "{width}: {expected_serial} not in {texts:?}");
            assert!(texts.contains(&expected_timeout), "{width}: {expected_timeout} not in {texts:?}");
            assert!(texts.contains(&text::STATE_UNMEASURED.to_string()), "{width}: unmeasured badge missing");
            assert!(tree.nodes.iter().all(|(_, node)| node.bounds().is_none_or(|bounds| bounds.x1 <= f64::from(width) + 0.5)), "{width} overflow");
        }
    }

    #[test]
    fn faulted_plugins_are_stopped_and_multiple_plugins_never_show_shared_server_note() {
        let _lang = astarot_i18n::testing::use_language("en");
        let dir = tempfile::tempdir().unwrap();
        let mut options = astarot_core::backend::Options::new(astarot_core::config::Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().into(),
            data_dir: dir.path().into(),
            app_dir: dir.path().into(),
            platform: astarot_core::config::Platform::current(),
            compute_devices: vec![astarot_core::config::Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        let link = crate::core_link::CoreLink::start(options, crate::core_link::Hooks::default());
        let core = link.backend().core();
        let entry = core.install_plugin(&astarot_core::plugin::Candidate::example(), None).unwrap().entry;

        let mut projects = sample_projects();
        projects.default.graph.nodes.clear();
        projects.default.graph.edges.clear();
        let chat = projects.default.graph.add_node("core.chat", [0, 100]).unwrap();
        let p1 = projects.default.graph.add_node("core.plugin", [200, 100]).unwrap();
        let p2 = projects.default.graph.add_node("core.plugin", [400, 100]).unwrap();
        let srt = projects.default.graph.add_node("core.file.srt", [600, 100]).unwrap();
        projects.default.graph.connect_ports(&chat, "text", &p1, "text").unwrap();
        projects.default.graph.connect_ports(&p1, "text", &p2, "text").unwrap();
        projects.default.graph.connect_ports(&p2, "text", &srt, "text").unwrap();
        entry.bind(&mut projects.default, &p1).unwrap();
        entry.bind(&mut projects.default, &p2).unwrap();
        core.enable_plugin(&mut projects.default, &p1).unwrap();
        core.enable_plugin(&mut projects.default, &p2).unwrap();
        let looked = outlook([false; 6]);

        // Both healthy -> aggregated row is Running.
        let no_faults = std::collections::HashSet::new();
        let rows = uses(&projects.default, &looked, &[], true, &no_faults);
        assert_eq!(kinds(&rows), [("core.plugin", 2, State::Running)]);
        assert!(!rows[0].shares_server);

        // Both faulted -> aggregated row is Stopped (never Running or Held).
        let both_faulted: std::collections::HashSet<String> = [p1.clone(), p2.clone()].into_iter().collect();
        let rows = uses(&projects.default, &looked, &[], true, &both_faulted);
        assert_eq!(kinds(&rows), [("core.plugin", 2, State::Stopped)]);

        // One faulted and one healthy -> aggregated row stays Running.
        let one_faulted: std::collections::HashSet<String> = [p1.clone()].into_iter().collect();
        let rows = uses(&projects.default, &looked, &[], true, &one_faulted);
        assert_eq!(kinds(&rows), [("core.plugin", 2, State::Running)]);

        // Rendering two plugins shows unmeasured load and never displays Shared server / No extra memory.
        let mut host = Host(NodeGraphView::new(), projects, 1280.);
        host.0.sidebar.show_resources();
        host.0.resources = crate::resources_page::ResourcesSnapshot {
            outlook: Some(looked),
            ..Default::default()
        };
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1280., 900., 1.).unwrap();
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        let tree = ctx.accessibility();
        let texts: Vec<_> = tree
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value(), node.description()])
            .flatten()
            .map(str::to_owned)
            .collect();
        let shared_summary = astarot_i18n::keys::node_graph::multi_input::SHARED_SERVER_SUMMARY.to_string();
        assert!(texts.contains(&text::STATE_UNMEASURED.to_string()), "unmeasured badge missing: {texts:?}");
        assert!(
            !texts.iter().any(|t| t.contains(&shared_summary)),
            "plugin aggregate must not display shared server summary: {texts:?}"
        );
    }

    #[test]
    fn compact_totals_keep_the_warning_and_mark_incomplete_forecasts() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut projects = sample_projects();
        projects.default.graph.add_node("core.plugin", [400, 300]).unwrap();
        let mut host = Host(NodeGraphView::new(), projects, 1000.);
        host.0.sidebar.show_resources();
        host.0.resources.usage.state = UsageState::Ready;
        host.0.resources.usage.level = Some(crate::resources_page::UsageLevel::NearlyFull);
        host.0.resources.outlook = Some(outlook([false; 6]));
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        let mut target = Offscreen::new(1000., 560., 1.).unwrap();
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        let tree = ctx.accessibility();
        let texts: Vec<_> = tree.nodes.iter().flat_map(|(_, node)| [node.label(), node.value()]).flatten().map(str::to_owned).collect();
        for key in [astarot_i18n::keys::resource_usage::level::NEARLY_FULL, text::UNMEASURED_BADGE] {
            assert!(texts.contains(&key.to_string()), "{key} missing from {texts:?}");
        }
    }

    struct Host(NodeGraphView, crate::io_flow::Projects, f32);
    impl App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.0.show(ui, &NodeGraphContext {
                theme: &SegalTheme::lilac(),
                projects: &self.1,
                voice: &VoiceState::default(),
                voice_ready: true,
                audience: &LiveAudienceSummary::default(),
                io: None,
                width: self.2,
                height: ui.window_size().1,
            });
        }
    }

    #[test]
    fn each_row_leads_to_its_node_and_the_words_never_say_that_an_estimate_is_measured() {
        let _lang = astarot_i18n::testing::use_language("ja");
        for width in [1280., 640.] {
            let mut host = Host(NodeGraphView::new(), sample_projects(), width);
            host.0.sidebar.show_resources();
            host.0.resources = crate::resources_page::ResourcesSnapshot {
                usage: UsageReading {
                    state: UsageState::Ready,
                    vram: Some(MeasuredMemory { app: AppUsage { speech: 0, conversion: 0, other: 92 * MIB }, size: Some(12 * GIB), used: Some(2 * GIB), line: Some(8 * GIB) }),
                    ..Default::default()
                },
                outlook: Some(outlook([false; 6])),
                safe_mode: true,
                deduction_gib: 4,
                ..Default::default()
            };
            let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(width, 900., 1.).unwrap();
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            let tree = ctx.accessibility();
            let texts: Vec<_> = tree.nodes.iter().flat_map(|(_, node)| [node.label(), node.value()]).flatten().map(str::to_owned).collect();
            assert!(!texts.contains(&words::PLUGIN_LIMITS_HEADING.to_string()));
            assert!(!texts.contains(&words::NO_GPU.to_string()));
            for words in [words::OFF_BADGE.to_string(), "92".to_owned(), "MiB / 8.0 GiB".to_owned()] {
                assert!(texts.iter().any(|said| *said == words), "{width} {words}: {texts:?}");
            }
            // The explanations are in the tooltip of the "i" beside the words, and not on the screen.
            let named = |words: &str| tree.nodes.iter().any(|(_, node)| node.description().is_some_and(|said| said.contains(words)));
            let drawn = |words: &str| tree.nodes.iter().any(|(_, node)| node.value().is_some_and(|said| said.contains(words)));
            for hint in [text::FORECAST_NOTE.to_string(), words::OFF_HINT.to_string()] {
                assert!(named(&hint) && !drawn(&hint), "{width} {hint}: {texts:?}");
            }
            assert!(!texts.contains(&words::RUNNING.to_string()));
            assert!(tree.nodes.iter().all(|(_, node)| node.bounds().is_none_or(|bounds| bounds.x1 <= f64::from(width) + 0.5)), "{width}");
            let rvc = host.1.default.graph.nodes.iter().find(|node| node.kind == "core.rvc").unwrap().id.clone();
            let label = tr!(words::OPEN_NODE, name = catalog::display_kind_name("core.rvc")).to_string();
            let (id, _) = tree.nodes.iter().find(|(_, node)| node.label() == Some(&label)).expect("a way to the node");
            assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
                action: cpui::accesskit::Action::Click,
                target_tree: cpui::accesskit::TreeId::ROOT,
                target_node: *id,
                data: None,
            }));
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut host);
            }
            assert!(!host.0.shows_resources());
            assert_eq!(host.0.drawer, DetailDrawer::Node(rvc));
        }
    }

    #[test]
    fn loading_the_workflow_keeps_the_catalog_button_in_place_and_focused() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut host = Host(NodeGraphView::new(), sample_projects(), 1280.);
        host.0.sidebar.show_resources();
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1280., 900., 1.).unwrap();
        let mut frames = |ctx: &mut Context, host: &mut Host| {
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, host);
            }
            let tree = ctx.accessibility();
            let catalog = tree.nodes.iter().find(|(_, node)| node.label() == Some(&sidebar::CATALOG.to_string())).expect("the button").clone();
            (catalog.0, catalog.1.bounds().expect("its place").y0, tree.focus)
        };
        let (button, before, _) = frames(&mut ctx, &mut host);
        assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
            action: cpui::accesskit::Action::Focus,
            target_tree: cpui::accesskit::TreeId::ROOT,
            target_node: button,
            data: None,
        }));
        for outlook in [Some(outlook([false; 6])), None] {
            host.0.resources.outlook = outlook;
            let (button, at, focus) = frames(&mut ctx, &mut host);
            assert_eq!((focus, at), (button, before));
        }
    }

    #[test]
    fn a_node_of_the_workflow_that_runs_opens_once_the_edits_of_another_are_decided() {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut host = Host(NodeGraphView::new(), sample_projects(), 1280.);
        host.0.open_plan(1, &host.1);
        host.0.rename_current_plan("Edited".into());
        host.0.sidebar.running = Some(host.1.saved[1].clone());
        host.0.sidebar.show_resources();
        host.0.resources.outlook = Some(outlook([false; 6]));
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(1280., 900., 1.).unwrap();
        let mut press = |host: &mut Host, label: Option<String>| {
            if let Some(label) = label {
                let tree = ctx.accessibility();
                let (id, _) = tree.nodes.iter().find(|(_, node)| node.label() == Some(&label)).unwrap_or_else(|| panic!("no {label}"));
                assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
                    action: cpui::accesskit::Action::Click,
                    target_tree: cpui::accesskit::TreeId::ROOT,
                    target_node: *id,
                    data: None,
                }));
            }
            for _ in 0..4 {
                let _ = ctx.frame(&mut target, host);
            }
        };
        press(&mut host, None);
        press(&mut host, Some(tr!(words::OPEN_NODE, name = catalog::display_kind_name("core.rvc")).to_string()));
        assert_eq!((host.0.current_plan_id(), host.0.shows_resources()), (1, true));
        assert_eq!(host.0.current_project(&host.1).name, "Edited");
        press(&mut host, Some(astarot_i18n::keys::node_graph::leave::discard::SWITCH.to_string()));
        assert_eq!((host.0.current_plan_id(), host.0.shows_resources()), (2, false));
        let rvc = host.1.saved[1].graph.nodes.iter().find(|node| node.kind == "core.rvc").unwrap().id.clone();
        assert_eq!(host.0.drawer, DetailDrawer::Node(rvc));
    }
}
