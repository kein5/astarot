//! The open workflow at the upper left of the graph, before the tools over it: its mark and its
//! name, then Save and Apply, which keep their places, and a menu (decided on 2026-12-23). The step
//! that comes next has the accent, and one with nothing to do now is faint: save, then apply.
//! Applying also starts the microphone and Listening where the workflow turns them into text
//! (decided on 2026-12-24), and its hint says which.
use super::sidebar::Command;
use super::*;
use cpui::{Font, Response, accesskit::Role};
use segal_cpui::{IconTools, ItemEvent, island_cell, island_height};

/// The room of the name at 100%. It is as wide whatever the name is, so that the tools after it
/// stand still when another workflow is opened.
const NAME_WIDTH: f32 = 132.;
/// The least of it in a narrow graph.
const LEAST_NAME_WIDTH: f32 = 72.;
/// The side of the workflow's mark.
const MARK: f32 = 14.;
/// The side of the dot that stands for unsaved changes, and the gap before it.
const DOT: f32 = 6.;
/// The room before the mark, and between it and the name.
const LEAD: f32 = 8.;
/// The gap between the commands.
const GAP: f32 = 4.;

/// What is said and offered for the open workflow.
struct Standing {
    words: String,
    /// The changes that Save would keep.
    dirty: bool,
    steps: [Step; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum Do {
    Copy,
    Save,
    Apply,
}

struct Step {
    does: Do,
    icon: IconName,
    name: String,
    /// What a press does, or why it does nothing now.
    hint: String,
    ready: bool,
}

/// What the row of tools over the graph has room for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ToolsFit {
    /// The room of the workflow's name.
    pub name: f32,
    /// Whether the command that adds a node shows its words.
    pub add_labelled: bool,
}

impl ToolsFit {
    /// `room` is the width of the row, `add` that of the words of the command that adds a node, and
    /// `rest` that of what stands in every graph. The name is cut before the words go.
    fn new(room: f32, scale: f32, add: f32, rest: f32) -> Self {
        let least = LEAST_NAME_WIDTH * scale;
        let add_labelled = room >= rest + add + least;
        let left = room - rest - if add_labelled { add } else { 0. };
        Self { name: left.clamp(least, NAME_WIDTH * scale), add_labelled }
    }
}

impl NodeGraphViewState {
    /// What fits in a row of tools `room` wide with `least` left for what stands at its end.
    pub(super) fn tools_fit(ui: &Ui<'_>, theme: &SegalTheme, room: f32, least: f32) -> ToolsFit {
        let scale = (theme.ui_scaling_percent as f32 / 100.).clamp(1., 1.4);
        let words = ui.font_system().measure(Font::ui(ui.theme().font_size_sm), &ng::stage2::ADD_NODE.to_string());
        let (cell, gap) = (island_cell(theme), theme.spacing.small);
        // The three islands: the workflow with three commands, the command that adds a node as an
        // icon, and three tools. Each island has a cell's margin around it.
        let edges = 3. * (island_height(theme) - cell);
        let rest = LEAD + MARK + LEAD + 7. * cell + 5. * GAP + edges + 3. * gap + least;
        ToolsFit::new(room, scale, words + 2. * gap, rest)
    }

    fn standing(&self, cx: &NodeGraphContext<'_>, ui: &Ui<'_>) -> Standing {
        let projects = cx.projects;
        let project = self.current_project(projects);
        let (unlocked, missing) = (!projects.busy, self.file_missing());
        let default = self.session.is_none();
        let read_only = !project.unresolved.is_empty();
        // What is typed into a node's setting is a change to save as well.
        let dirty = self.has_unsaved_edits() || (!default && self.settings.has_draft());
        let applied = Self::is_applied(&project, projects);
        let runs_older = projects.active.as_ref().map_or(0, |active| active.id) == self.current_plan_id();
        let save_waits = self.save_refusal(ui, unlocked);

        let words = if read_only {
            ng::STATE_READ_ONLY
        } else if dirty {
            // An answer to come changes nothing about the workflow: the words stay. The bottom bar
            // says why a file saved elsewhere cannot be saved over.
            let said = |key: &_| unlocked && ui.input().preedit.is_empty() && *key != ng::CHANGED_ELSEWHERE;
            save_waits.filter(said).unwrap_or(ng::bar::UNSAVED)
        } else if applied {
            ng::bar::APPLIED
        } else if runs_older {
            ng::bar::CHANGED
        } else {
            ng::bar::UNAPPLIED
        };

        let step = |does, icon, name: astarot_i18n::Key, waits: Option<astarot_i18n::Key>, effect: astarot_i18n::Key| Step {
            does, icon, name: name.to_string(), hint: waits.unwrap_or(effect).to_string(), ready: waits.is_none(),
        };
        let keep = if default {
            step(Do::Copy, IconName::Copy, ng::bar::EDIT_COPY, (!unlocked).then_some(ng::WAIT_OPERATION), ng::EDIT_NEEDS_DUPLICATE)
        } else {
            let waits = if read_only { Some(ng::STATE_READ_ONLY) } else if dirty { save_waits } else { Some(ng::bar::SAVED) };
            step(Do::Save, IconName::Save, flow_text::SAVE_PLAN, waits, ng::SAVE_FIRST)
        };
        let waits = if read_only { Some(ng::STATE_READ_ONLY) }
            else if dirty { Some(ng::SAVE_FIRST) }
            else if applied && !self.plugins.failed(&project) { Some(ng::bar::APPLIED) }
            else if !unlocked { Some(ng::WAIT_OPERATION) }
            else if missing || project.id != self.current_plan_id() { Some(ng::RELOAD_MISSING) }
            else if !project.provider_matches(&projects.default) { Some(flow_text::PROVIDER_CHANGED) }
            else { None };
        let name = if !applied && cx.audience.any_live() { ng::SWITCH_ROUTE } else { ng::APPLY_ROUTE };
        let mut apply = step(Do::Apply, IconName::Play, name, waits, ng::APPLY_EFFECT);
        let starts = recorded_inputs(&project).iter().map(|input| input.label().to_string()).collect::<Vec<_>>();
        if apply.ready && !starts.is_empty() {
            let inputs = starts.join(&flow_text::LIST_SEPARATOR.to_string());
            apply.hint = tr!(ng::APPLY_STARTS, inputs = inputs).to_string();
        }
        Standing { words: words.to_string(), dirty, steps: [keep, apply] }
    }

    /// Draws the island with `name_room` for the name. Answers what its menu opens from: the
    /// default workflow has none.
    pub(super) fn workflow_island(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        name_room: f32,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) -> Option<Response> {
        let theme = cx.theme;
        let standing = self.standing(cx, ui);
        let default = self.session.is_none();
        // Without the menu the name has its room: the island is as wide.
        let room = name_room + if default { island_cell(theme) + GAP } else { 0. };
        let (mut pressed, mut menu) = (None, None);
        tool_island(ui, theme, |ui, tools| {
            tools.lock(blocked);
            ui.row().pl(LEAD).items_center().gap(GAP).children(|ui| {
                self.workflow_title(ui, cx, &standing, room);
                for step in &standing.steps {
                    if step_command(ui, tools, step) && !blocked {
                        pressed = Some(step.does);
                    }
                }
                if !default {
                    menu = Some(tools.command(ui, IconName::More, &ng::bar::MENU.to_string(), None));
                }
            });
        });
        match pressed {
            Some(Do::Copy) => self.ask_to_leave(Leaving::Duplicate(None)),
            Some(Do::Save) => {
                self.settings.settle();
                self.apply_node_edits(cx.projects);
                actions.push(NodeGraphAction::SaveProject {
                    draft_id: self.current_plan_id(), project: Box::new(self.current_project(cx.projects)),
                });
            }
            Some(Do::Apply) => actions.push(NodeGraphAction::ApplyProject(Box::new(self.current_project(cx.projects)))),
            None => {}
        }
        menu
    }

    /// The mark, the name and a dot for unsaved changes. The hint has the whole name and the state
    /// in words, which stay with the mark for a reader.
    fn workflow_title(&self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, standing: &Standing, room: f32) {
        let theme = cx.theme;
        let project = self.current_project(cx.projects);
        let name = if project.name.trim().is_empty() { ng::sidebar::DEFAULT_NAME.to_string() } else { project.name.clone() };
        let run = self.run_state(cx, self.current_plan_id(), &project, self.file_missing());
        let words = [Some(standing.words.clone()), run.short].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let size = theme.typography.body.min(16.);
        let whole = ui.font_system().measure(Font::ui(size).weight(FontWeight::SEMIBOLD), &name).ceil() + 1.;
        let width = whole.min(room - if standing.dirty { 2. * DOT } else { 0. });
        let turn = segal_cpui::mark_turn(ui, theme, run.mark);
        let (colors, mark) = (*theme, run.mark);
        let (_, said) = ui.row().w(MARK + LEAD + room).gap(LEAD).items_center().children_with_response(|ui| {
            ui.canvas(MARK, MARK).aria_role(Role::Image).aria_label(&words)
                .paint(move |p| segal_cpui::paint_item_mark(p, &colors, mark, (0., 0.), MARK, turn));
            ui.row().gap(DOT).items_center().children(|ui| {
                ui.text(&name).w(width).text_size(size).font_weight(FontWeight::SEMIBOLD).truncate();
                if standing.dirty {
                    ui.column().w(DOT).h(DOT).rounded(DOT / 2.).bg(theme.palette.secondary_text).children(|_| {});
                }
            });
        });
        segal_cpui::tooltip(ui, theme, &said, format!("{name}\n{words}")).side(Side::Bottom);
    }

    /// What the row of the workflow offers with a right click, and the way back to what is saved.
    /// Declared after what floats over the canvas, so that it opens over it.
    pub(super) fn workflow_menu(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, more: &Response, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        if blocked {
            return;
        }
        let dirty = self.has_unsaved_edits() || self.settings.has_draft();
        let can_discard = dirty && !cx.projects.busy && !self.file_missing();
        let mut command = None;
        let mut discard = false;
        let shown = ui.dropdown_menu(more).side(Side::Bottom).align(Align::Start).children(|ui| {
            if ui.menu_item(ng::sidebar::RENAME.to_string()).icon(IconName::Edit).clicked() {
                command = Some(Command::Rename);
            }
            if ui.menu_item(ng::DUPLICATE_PLAN.to_string()).icon(IconName::Copy).clicked() {
                command = Some(Command::Duplicate);
            }
            let saved = cx.projects.saved.iter().any(|p| p.id == self.current_plan_id());
            let export = ui.menu_item(ng::share::EXPORT_ITEM.to_string()).icon(IconName::Upload);
            let export = if saved { export } else { export.description(ng::sidebar::SAVE_TO_EXPORT).disabled(true) };
            if export.clicked() {
                command = Some(Command::Export);
            }
            ui.menu_separator();
            let item = ui.menu_item(flow_text::DISCARD.to_string()).icon(IconName::RotateCcw).danger();
            discard = if can_discard {
                item.clicked()
            } else {
                item.description(if dirty { ng::EDIT_LOCKED } else { ng::sidebar::NO_EDITS }).disabled(true).clicked()
            };
        });
        self.canvas.menu_open |= shown.is_some();
        if blocked {
            return;
        }
        if let Some(action) = command {
            let id = self.current_plan_id();
            self.handle_row(ui, cx.projects, ItemEvent::Command { id, action }, actions);
            ui.request_repaint();
        }
        if discard && can_discard {
            ui.open_dialog(DISCARD_DIALOG);
        }
    }
}

/// Draws a step as an icon and answers whether it was taken. The copy that the default workflow
/// needs is no step towards applying it, and stays without the accent.
fn step_command(ui: &mut Ui<'_>, tools: &mut IconTools, step: &Step) -> bool {
    let base = ui.theme();
    let next = step.ready && step.does != Do::Copy;
    let style = if next { cpui::Theme { foreground: base.accent, muted_foreground: base.accent, ..base } } else { base };
    let response = ui.with_theme(style, |ui| tools.told_command(ui, step.icon, &step.name, &step.hint, step.ready));
    step.ready && response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};
    use segal_cpui::{FontConfig, FontStrategy};

    struct Host {
        view: NodeGraphView,
        projects: Projects,
        theme: SegalTheme,
        voice: VoiceState,
        audience: LiveAudienceSummary,
        size: (f32, f32),
        actions: Vec<NodeGraphAction>,
    }

    impl App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let cx = NodeGraphContext {
                theme: &self.theme, projects: &self.projects, voice: &self.voice, voice_ready: true,
                audience: &self.audience, io: None, width: self.size.0, height: self.size.1,
            };
            let actions = self.view.show(ui, &cx);
            self.actions.extend(actions);
        }
    }

    impl Host {
        /// The window with the state of the open workflow that the island has to tell.
        fn new(size: (f32, f32), scale: i64, state: &str) -> Self {
            let mut projects = super::super::tests::sample_projects();
            projects.default.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
            let node = projects.default.graph.nodes[0].id.clone();
            let mut named = projects.default.duplicate("配信中の字幕を日本語と英語で表示する".into());
            named.id = 1;
            let mut view = NodeGraphView::new();
            if state != "default" {
                let mut running = named.clone();
                if state == "behind" {
                    let on = running.graph.node_is_enabled_in_graph(&node);
                    assert!(running.graph.set_node_enabled(&node, !on).unwrap());
                }
                projects.active = (state != "saved").then_some(running);
                projects.saved = vec![named];
                view.open_plan(1, &projects);
            }
            if state == "dirty" {
                view.toggle_node_with_consent(&node, None, &projects);
                assert!(view.has_unsaved_edits());
            }
            Self {
                view, projects, size,
                theme: SegalTheme::lilac().with_ui_scaling(scale),
                voice: VoiceState::default(),
                audience: LiveAudienceSummary { mic_live: state == "capturing", ..Default::default() },
                actions: Vec::new(),
            }
        }

        fn window(&self) -> (Context, Offscreen) {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let fonts = FontConfig { strategy: FontStrategy::discover_bundled_in(&[&root]), ..Default::default() }.to_cpui_font_set();
            let mut ctx = Context::new(self.theme.to_cpui_theme());
            ctx.set_window_focused(true);
            (ctx, Offscreen::with_fonts(self.size.0, self.size.1, 1., &fonts).unwrap())
        }
    }

    /// The control with this name, which is drawn once.
    fn control(ctx: &Context, name: astarot_i18n::Key, case: &str) -> cpui::accesskit::Node {
        let name = name.to_string();
        let tree = ctx.accessibility();
        let mut found = tree.nodes.iter().map(|(_, n)| n).filter(|n| n.role() == Role::Button && n.label() == Some(&name));
        let node = found.next().unwrap_or_else(|| panic!("{case}: {name} is shown")).clone();
        assert!(found.next().is_none(), "{case}: {name} is shown once");
        node
    }

    #[test]
    fn the_name_is_cut_before_the_words_of_the_tool_after_it_go() {
        let fit = |room| ToolsFit::new(room, 1., 80., 300.);
        assert_eq!(fit(512.), ToolsFit { name: 132., add_labelled: true });
        assert_eq!(fit(511.), ToolsFit { name: 131., add_labelled: true });
        assert_eq!(fit(452.), ToolsFit { name: 72., add_labelled: true });
        assert_eq!(fit(451.), ToolsFit { name: 132., add_labelled: false });
        assert_eq!(fit(400.), ToolsFit { name: 100., add_labelled: false });
        // A window with less room than that keeps the least of it.
        assert_eq!(fit(-24.), ToolsFit { name: 72., add_labelled: false });
    }

    #[test]
    fn the_island_tells_the_state_and_keeps_its_steps_in_place_in_every_window() {
        let (copy, save, apply) = (ng::bar::EDIT_COPY, flow_text::SAVE_PLAN, ng::APPLY_ROUTE);
        for (lang, width, scale) in [
            ("ja", 1280., 100), ("en", 1280., 100), ("ja", 1280., 200), ("ja", 860., 100), ("en", 860., 100), ("ja", 860., 200),
            ("ja", 640., 100), ("en", 640., 100), ("ja", 640., 200), ("ja", 480., 100), ("ja", 480., 200),
        ] {
            let _lang = astarot_i18n::testing::use_language(lang);
            let mut places = Vec::new();
            for (state, words, keep, (saves, applies)) in [
                ("default", ng::bar::APPLIED, copy, (true, false)),
                ("saved", ng::bar::UNAPPLIED, save, (false, true)),
                ("applied", ng::bar::APPLIED, save, (false, false)),
                ("dirty", ng::bar::UNSAVED, save, (true, false)),
                ("behind", ng::bar::CHANGED, save, (false, true)),
                ("capturing", ng::bar::APPLIED, save, (false, false)),
            ] {
                let mut host = Host::new((width, 720.), scale, state);
                let (mut ctx, mut target) = host.window();
                for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
                let case = format!("{lang} {width} {scale} {state}");
                let steps = [control(&ctx, keep, &case), control(&ctx, apply, &case)];
                assert_eq!(steps.each_ref().map(|step| !step.is_disabled()), [saves, applies], "{case}");
                assert!(steps.iter().all(|step| step.description().is_some_and(|told| !told.is_empty())), "{case}: each says why");
                // A reader is told what became of the changes, and the name stands beside the mark.
                let tree = ctx.accessibility();
                let bounds: Vec<_> = steps.iter().map(|step| step.bounds().unwrap()).collect();
                let beside = |role: Role, text: &str| tree.nodes.iter().any(|(_, n)| n.role() == role
                    && [n.label(), n.value()].into_iter().flatten().any(|said| said.starts_with(text))
                    && n.bounds().is_some_and(|b| b.y1 > bounds[0].y0 && b.y0 < bounds[0].y1 && b.x1 <= bounds[0].x0));
                assert!(beside(Role::Image, &words.to_string()), "{case}");
                let name = if state == "default" { ng::sidebar::DEFAULT_NAME.to_string() } else { host.projects.saved[0].name.clone() };
                assert!(beside(Role::Label, &name), "{case}");
                // The bottom bar has nothing of it.
                let foot = f64::from(720. - super::super::sidebar::bar_height(&host.theme));
                let below: Vec<_> = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Button && n.bounds().is_some_and(|b| b.y0 >= foot))
                    .filter_map(|(_, n)| n.label().map(str::to_owned)).collect();
                assert_eq!(below.len(), 3, "{case}: {below:?}");
                // One beside the other, inside the window and over the canvas.
                let after = [ng::stage2::ADD_NODE, ng::UNDO, ng::REDO, ng::SEARCH_LIST].map(|key| control(&ctx, key, &case).bounds().unwrap());
                assert!(bounds[0].x1 <= bounds[1].x0 && (state == "default" || bounds[1].x1 <= control(&ctx, ng::bar::MENU, &case).bounds().unwrap().x0), "{case}");
                assert!(after.iter().chain(&bounds).all(|b| b.x0 >= 0. && b.x1 <= f64::from(width) && b.y1 <= f64::from(host.view.canvas.viewport.y)), "{case}: {bounds:?} {after:?}");
                // They share a line as long as the window has room for it.
                assert!(width < 640. || scale == 200 && width < 1280. || after.iter().all(|b| b.y0 < bounds[0].y1), "{case}: {bounds:?} {after:?}");
                places.push(after);
            }
            assert!(places.iter().all(|after| *after == places[0]), "{lang} {width} {scale}: the tools stand still {places:?}");
        }
    }

    #[test]
    fn save_and_the_menu_act_on_the_open_workflow() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut host = Host::new((1280., 720.), 100, "dirty");
        let before = host.projects.saved[0].graph.clone();
        let (mut ctx, mut target) = host.window();
        for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
        let press = |ctx: &mut Context, target: &mut Offscreen, host: &mut Host, label: String| {
            let at = ctx.accessibility().nodes.iter().find_map(|(_, n)| (n.label()? == label).then(|| n.bounds()).flatten())
                .unwrap_or_else(|| panic!("{label} is shown"));
            ctx.input.pointer = Some((((at.x0 + at.x1) * 0.5) as f32, ((at.y0 + at.y1) * 0.5) as f32));
            let _ = ctx.frame(target, host);
            (ctx.input.pressed, ctx.input.down) = (true, true);
            let _ = ctx.frame(target, host);
            (ctx.input.pressed, ctx.input.down, ctx.input.released) = (false, false, true);
            let _ = ctx.frame(target, host);
            ctx.input.released = false;
            for _ in 0..3 { let _ = ctx.frame(target, host); }
        };
        press(&mut ctx, &mut target, &mut host, flow_text::SAVE_PLAN.to_string());
        let mut saves = host.actions.iter().filter_map(|action| match action {
            NodeGraphAction::SaveProject { draft_id: 1, project } => Some(project),
            _ => None,
        });
        let project = saves.next().expect("Save asks to save the shown workflow");
        assert!(saves.next().is_none() && project.graph != before);
        // The answer makes it the saved one: nothing is left to save, and the keyboard keeps its place.
        let saved = (**project).clone();
        host.projects.saved = vec![saved.clone()];
        host.view.on_saved_project(1, saved);
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        let tree = ctx.accessibility();
        let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, n)| n.clone()).expect("a focused control");
        assert_eq!((focused.label(), focused.is_disabled()), (Some(flow_text::SAVE_PLAN.to_string().as_str()), true));
        // With nothing to go back to, the menu offers no way back. It leaves the view as it is.
        let camera = host.view.canvas.camera;
        press(&mut ctx, &mut target, &mut host, ng::bar::MENU.to_string());
        let tree = ctx.accessibility();
        let discard = tree.nodes.iter().find(|(_, n)| n.label() == Some(&flow_text::DISCARD.to_string())).expect("the menu is open");
        assert!(discard.1.is_disabled());
        press(&mut ctx, &mut target, &mut host, ng::DUPLICATE_PLAN.to_string());
        assert_eq!(host.view.canvas.camera, camera);
        assert!(is_unsaved_plan_id(host.view.current_plan_id()), "the copy is shown");
    }
}
