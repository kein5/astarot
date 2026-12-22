//! The shown workflow at the left of the bottom bar: its name, what became of its changes, and the
//! steps that come next. The bar has one step at a time to press: save, then apply, then start.
use super::sidebar::{BAR_HEIGHT, Command};
use super::*;
use cpui::Font;
use segal_cpui::ItemEvent;

/// The most room the name takes in a bar that no open sidebar stands over.
const NAME_WIDTH: f32 = 240.;

/// The room a step leaves around its words, whatever the bar's own spacing is.
const STEP_PADDING: f32 = 10.;

/// What the bar says and offers for the shown workflow.
struct Standing {
    words: String,
    warning: bool,
    /// The changes that Save would keep.
    dirty: bool,
    steps: Vec<Step>,
}

#[derive(Clone, Copy, PartialEq)]
enum Do {
    Copy,
    Save,
    Apply,
    Start,
}

struct Step {
    does: Do,
    icon: IconName,
    label: String,
    /// The accessible name, which holds the label.
    name: String,
    /// What a press does, or why it does nothing now.
    hint: String,
    ready: bool,
    primary: bool,
}

/// How much of the bar's left part fits. The state of the capture and of Stop goes first.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fit {
    Words,
    /// Save is an icon, and the step after it keeps its words.
    SaveIcon,
    Icons,
    /// No name: the sidebar's list has it.
    StepsOnly,
}

impl NodeGraphViewState {
    fn standing(&self, cx: &NodeGraphContext<'_>, ui: &Ui<'_>) -> Standing {
        let projects = cx.projects;
        let project = self.current_project(projects);
        let (unlocked, base) = (!projects.busy, self.has_base(projects));
        let default = self.current_plan_id == 0;
        let read_only = !project.unresolved.is_empty();
        // What is typed into a node's setting is a change to save as well.
        let dirty = self.is_dirty(projects) || (!default && self.settings.has_draft());
        let applied = Self::is_applied(&project, projects);
        let runs_older = projects.active.as_ref().map_or(0, |active| active.id) == self.current_plan_id;

        let save_waits = if !unlocked { Some(ng::WAIT_OPERATION) }
            else if !base { Some(ng::RELOAD_MISSING) }
            else if read_only { Some(ng::STATE_READ_ONLY) }
            else if project.name.trim().is_empty() { Some(ng::NAME_FIRST) }
            else if !ui.input().preedit.is_empty() { Some(ng::FINISH_INPUT) }
            else { None };
        let apply_waits = if !unlocked { Some(ng::WAIT_OPERATION) }
            else if !base || project.id != self.current_plan_id { Some(ng::RELOAD_MISSING) }
            else if read_only { Some(ng::STATE_READ_ONLY) }
            else if !project.provider_matches(&projects.default) { Some(flow_text::PROVIDER_CHANGED) }
            else { None };

        let (words, warning) = if read_only {
            (ng::STATE_READ_ONLY, false)
        } else if dirty {
            // An answer to come changes nothing about the workflow: the words stay.
            (save_waits.filter(|_| unlocked && ui.input().preedit.is_empty()).unwrap_or(ng::bar::UNSAVED), true)
        } else if applied {
            (ng::bar::APPLIED, false)
        } else if runs_older {
            (ng::bar::CHANGED, true)
        } else {
            (ng::bar::UNAPPLIED, false)
        };

        let mut steps = Vec::new();
        if default {
            steps.push(Step {
                does: Do::Copy,
                icon: IconName::Copy,
                label: ng::bar::EDIT_COPY.to_string(),
                name: ng::bar::EDIT_COPY.to_string(),
                hint: if unlocked { ng::EDIT_NEEDS_DUPLICATE } else { ng::WAIT_OPERATION }.to_string(),
                ready: unlocked,
                primary: false,
            });
        } else if !read_only {
            let waits = if dirty { save_waits } else { Some(ng::bar::SAVED) };
            steps.push(Step {
                does: Do::Save,
                icon: IconName::Save,
                label: ng::sidebar::SAVE.to_string(),
                name: flow_text::SAVE_PLAN.to_string(),
                hint: waits.unwrap_or(ng::SAVE_FIRST).to_string(),
                ready: waits.is_none(),
                primary: waits.is_none(),
            });
        }
        if !dirty && !applied && !read_only {
            let label = if cx.audience.any_live() { ng::SWITCH_ROUTE } else { ng::APPLY_ROUTE }.to_string();
            steps.push(Step {
                does: Do::Apply,
                icon: IconName::Play,
                name: label.clone(),
                label,
                hint: apply_waits.unwrap_or(ng::APPLY_EFFECT).to_string(),
                ready: apply_waits.is_none(),
                primary: apply_waits.is_none(),
            });
        } else if !dirty && applied && !read_only && !cx.audience.mic_live && has_mic_recognition(&project) {
            let ready = unlocked && (!self.canvas.input_blocked || self.preset_menu_open);
            steps.push(Step {
                does: Do::Start,
                icon: IconName::Mic,
                label: ng::OPEN_START.to_string(),
                name: ng::OPEN_START.to_string(),
                hint: String::new(),
                ready,
                primary: ready,
            });
        }
        Standing { words: words.to_string(), warning, dirty, steps }
    }

    /// Draws the shown workflow in the bottom bar, `room` wide at most. `start` is how far the open
    /// sidebar reaches: the name takes that room, so that the steps start where the graph does.
    pub(super) fn workflow_bar(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        room: f32,
        start: Option<f32>,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let t = cx.theme;
        let bar = ui.theme();
        let gap = t.spacing.small.min(8.);
        let standing = self.standing(cx, ui);
        let project = self.current_project(cx.projects);
        let name = if project.name.trim().is_empty() { ng::sidebar::DEFAULT_NAME.to_string() } else { project.name.clone() };
        let default = self.current_plan_id == 0;

        let (name_size, words_size) = (t.typography.body.min(18.), t.typography.description.clamp(11., 16.));
        // The state stands under the name while both lines fit the height of the bar.
        let two_lines = (name_size + words_size) * 1.35 <= BAR_HEIGHT - 6.;
        let fonts = ui.font_system().clone();
        let measure = |size: f32, text: &str| fonts.measure(Font::ui(size), text);
        let (name_w, words_w) = (measure(name_size, &name) * 1.06, measure(words_size, &standing.words));
        let natural = if two_lines { name_w.max(words_w) } else { name_w + gap + words_w };
        let menu = if default { 0. } else { bar.control_height_sm + gap };
        let block = start.map(|start| start - gap).unwrap_or_else(|| (natural + menu + 4.).min(NAME_WIDTH * (t.ui_scaling_percent as f32 / 100.).max(1.)));
        let side = bar.control_height_sm;
        let words_of = |step: &Step| measure(bar.font_size_sm, &step.label) + bar.font_size_sm * 1.5 + 4. * STEP_PADDING;
        let width = |fit: Fit| {
            let steps: f32 = standing.steps.iter().map(|step| match fit {
                Fit::SaveIcon if step.does == Do::Save => side,
                Fit::Icons | Fit::StepsOnly => side,
                _ => words_of(step),
            } + gap).sum();
            steps + if fit == Fit::StepsOnly { menu } else { block + gap }
        };
        let fit = [Fit::Words, Fit::SaveIcon, Fit::Icons].into_iter().find(|fit| width(*fit) <= room).unwrap_or(Fit::StepsOnly);

        let mut pressed = None;
        ui.row().items_center().gap(gap).children(|ui| {
            if fit != Fit::StepsOnly {
                let mut heading = |ui: &mut Ui<'_>| {
                    let (_, said) = {
                        let lines = |ui: &mut Ui<'_>| {
                            ui.text(&name).text_size(name_size).font_weight(FontWeight::SEMIBOLD).truncate();
                            let color = if standing.warning { t.palette.state_warning } else { t.palette.secondary_text };
                            ui.text(&standing.words).text_size(words_size).text_color(color).truncate();
                        };
                        if two_lines {
                            ui.column().w_fill().gap(1.).children_with_response(lines)
                        } else {
                            ui.row().w_fill().gap(gap).items_center().children_with_response(lines)
                        }
                    };
                    ui.tooltip_with(&said, format!("{name}\n{}", standing.words)).side(Side::Top);
                    if !default {
                        self.workflow_menu(ui, cx, standing.dirty, blocked, actions);
                    }
                };
                ui.row().w(block).items_center().gap(gap).children(&mut heading);
            }
            for step in &standing.steps {
                // Without room for the name, a step that waits gives way to the one that does not.
                if fit == Fit::StepsOnly && !step.ready && standing.steps.iter().any(|step| step.ready) {
                    continue;
                }
                let labelled = match fit {
                    Fit::Words => true,
                    Fit::SaveIcon => step.does != Do::Save,
                    Fit::Icons | Fit::StepsOnly => false,
                };
                if step_button(ui, step, labelled) && !blocked {
                    pressed = Some(step.does);
                }
            }
            if fit == Fit::StepsOnly && !default {
                self.workflow_menu(ui, cx, standing.dirty, blocked, actions);
            }
        });
        match pressed {
            Some(Do::Copy) => self.promote_default_to_draft(cx.projects),
            Some(Do::Save) => {
                self.settings.settle();
                self.apply_node_edits(cx.projects);
                actions.push(NodeGraphAction::SaveProject {
                    draft_id: self.current_plan_id, project: Box::new(self.current_project(cx.projects)),
                });
            }
            Some(Do::Apply) => actions.push(NodeGraphAction::ApplyProject(Box::new(project))),
            Some(Do::Start) => actions.push(NodeGraphAction::OpenSetting("voice_route.start_stop")),
            None => {}
        }
    }

    /// What the row of the workflow offers with a right click, and the way back to what is saved.
    fn workflow_menu(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, dirty: bool, blocked: bool, actions: &mut Vec<NodeGraphAction>) {
        let label = ng::bar::MENU.to_string();
        let icons = super::sidebar::icon_buttons(ui.theme(), super::sidebar::icon_side(cx.theme));
        let more = ui.with_theme(icons, |ui| {
            ui.button("").icon(IconName::More).icon_only().small().ghost().aria_label(&label).tooltip(&label).response()
        });
        let can_discard = dirty && !cx.projects.busy && self.has_base(cx.projects);
        let mut command = None;
        let mut discard = false;
        let shown = ui.with_theme(cx.theme.to_cpui_theme(), |ui| {
            ui.dropdown_menu(&more).side(Side::Top).align(Align::End).children(|ui| {
                if ui.menu_item(ng::sidebar::RENAME.to_string()).icon(IconName::Edit).clicked() {
                    command = Some(Command::Rename);
                }
                if ui.menu_item(ng::DUPLICATE_PLAN.to_string()).icon(IconName::Copy).clicked() {
                    command = Some(Command::Duplicate);
                }
                ui.menu_separator();
                discard = ui.menu_item(flow_text::DISCARD.to_string()).icon(IconName::RotateCcw).danger()
                    .disabled(!can_discard).clicked();
            })
        });
        self.canvas.menu_open |= shown.is_some();
        if blocked {
            return;
        }
        if let Some(action) = command {
            let id = self.current_plan_id;
            self.handle_row(ui, cx.projects, ItemEvent::Command { id, action }, actions);
            ui.request_repaint();
        }
        if discard && can_discard {
            ui.open_dialog(DISCARD_DIALOG);
        }
    }
}

/// One step of the bar. Without room for its words it is an icon that gives them as a hint.
fn step_button(ui: &mut Ui<'_>, step: &Step, labelled: bool) -> bool {
    // Disabled widgets cannot receive hover events. Their parent can.
    let style = cpui::Theme { spacing: if labelled { STEP_PADDING } else { 0. }, ..ui.theme() };
    let (response, anchor) = ui.row().children_with_response(|ui| ui.with_theme(style, |ui| {
        let button = ui.button(if labelled { step.label.as_str() } else { "" }).icon(step.icon).small().aria_label(&step.name);
        // Set the square size explicitly: icon_only would add a hint of its own.
        let button = if labelled { button } else { button.w(style.control_height_sm) };
        let button = if step.primary { button.primary() } else { button.outline() };
        let button = if step.hint.is_empty() { button } else { button.aria_description(&step.hint) };
        // The keyboard keeps its place when the step is done.
        button.disabled(!step.ready).focusable_when_disabled(true).response()
    }));
    let hint = [(!labelled).then_some(step.label.as_str()), Some(step.hint.as_str())]
        .into_iter().flatten().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n");
    if !hint.is_empty() {
        ui.tooltip_with(if anchor.hovered() { &anchor } else { &response }, hint).side(Side::Top);
    }
    step.ready && response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::accesskit::Role;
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
                audience: &self.audience, width: self.size.0, height: self.size.1,
            };
            let actions = self.view.show(ui, &cx);
            self.actions.extend(actions);
        }
    }

    impl Host {
        /// The window with the state of the shown workflow that the bar has to tell.
        fn new(size: (f32, f32), scale: i64, state: &str) -> Self {
            let mut projects = super::super::tests::sample_projects();
            // Few enough nodes that their list in a narrow window ends above the bar.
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
                view.switch_plan(1, &projects);
            }
            if state == "dirty" {
                view.toggle_node_with_consent(&node, None, &projects);
                assert!(view.is_dirty(&projects));
            }
            Self {
                view, projects, size,
                theme: SegalTheme::dark_studio().with_ui_scaling(scale),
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

    /// The buttons of the bar from the left, and whether it says these words.
    fn bar(ctx: &Context, height: f32, words: &str) -> (Vec<cpui::accesskit::Node>, bool) {
        let tree = ctx.accessibility();
        let inside = tree.nodes.iter().map(|(_, n)| n)
            .filter(|n| n.bounds().is_some_and(|b| b.y0 >= f64::from(height - BAR_HEIGHT)));
        let said = inside.clone().any(|n| [n.label(), n.value()].contains(&Some(words)));
        let mut buttons: Vec<_> = inside.filter(|n| n.role() == Role::Button).cloned().collect();
        buttons.sort_by(|a, b| a.bounds().unwrap().x0.total_cmp(&b.bounds().unwrap().x0));
        (buttons, said)
    }

    #[test]
    fn the_bar_offers_one_step_at_a_time_in_every_window() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let (copy, save, apply, start) = (ng::bar::EDIT_COPY, flow_text::SAVE_PLAN, ng::APPLY_ROUTE, ng::OPEN_START);
        for (width, scale) in [(1280., 100), (1280., 200), (860., 100), (860., 200), (640., 100), (640., 200), (480., 100), (480., 200)] {
            for (state, words, steps) in [
                ("default", ng::bar::APPLIED, vec![(copy, true), (start, true)]),
                ("saved", ng::bar::UNAPPLIED, vec![(save, false), (apply, true)]),
                ("applied", ng::bar::APPLIED, vec![(save, false), (start, true)]),
                ("dirty", ng::bar::UNSAVED, vec![(save, true)]),
                ("behind", ng::bar::CHANGED, vec![(save, false), (apply, true)]),
                ("capturing", ng::bar::APPLIED, vec![(save, false)]),
            ] {
                let mut host = Host::new((width, 720.), scale, state);
                let (mut ctx, mut target) = host.window();
                for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
                let case = format!("{width} {scale} {state}");
                let (buttons, named) = bar(&ctx, 720., &words.to_string());
                let offered: Vec<_> = buttons.iter().filter_map(|n| {
                    [copy, save, apply, start].into_iter().find(|key| n.label() == Some(&key.to_string())).map(|key| (key.to_string(), !n.is_disabled()))
                }).collect();
                // Without room for the name, a step that waits gives its place to the one that does not.
                let shown: Vec<_> = steps.iter().filter(|(_, ready)| named || *ready || steps.len() == 1)
                    .map(|(key, ready)| (key.to_string(), *ready)).collect();
                assert_eq!(offered, shown, "{case}");
                assert!(named || scale == 200 || width == 480., "{case}: the name has room here");
                let places: Vec<_> = buttons.iter().map(|n| n.bounds().unwrap()).collect();
                assert!(places.windows(2).all(|pair| pair[0].x1 <= pair[1].x0), "{case} {places:?}");
                assert!(places[0].x0 >= 0. && places.last().unwrap().x1 <= f64::from(width), "{case} {places:?}");
            }
        }
    }

    #[test]
    fn save_and_the_menu_of_the_bar_act_on_the_shown_workflow() {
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
