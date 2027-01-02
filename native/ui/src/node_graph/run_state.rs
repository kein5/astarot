//! What a workflow does now. The sidebar, the tools over the graph, the control panel and the panel
//! inside VR all say it from here, so that none of them tells another state than the rest.
use super::run_line::{Alert, RunLine};
use super::*;
use crate::feature_switches::{Block, Feature};
use crate::{RealtimeController, RealtimeSnapshot};
use astarot_core::controller::Core;
use astarot_core::controller::messages::plan::files::FileStatus;
use ng::sidebar as words;
use segal_cpui::ItemMark;

/// What a workflow does now, for its row and for the tools over the graph.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RunState {
    pub on: bool,
    pub mark: ItemMark,
    /// All there is to say of it, for the tooltip of its row and for a reader.
    pub detail: String,
    /// What its row draws under the name.
    pub line: RunLine,
    /// How much of it runs, or what keeps a part of it from running. None while it is off.
    pub short: Option<String>,
}

/// A workflow in a list of all of them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WorkflowRow {
    pub id: u64,
    pub name: String,
    pub run: RunState,
    /// Whether this version can turn it on and off now.
    pub can_switch: bool,
}

/// What is known of the core, for [`RunState`].
#[derive(Clone, Copy)]
pub(crate) struct Observed<'a> {
    pub default: &'a Project,
    pub applied: Option<&'a Project>,
    /// What runs, as the core has it. It goes before what is applied.
    pub running: Option<&'a Project>,
    pub audience: &'a LiveAudienceSummary,
    /// The core has ended, so nothing about it is known.
    pub offline: bool,
    /// Nothing confirmed that the last stop stopped everything.
    pub stop_failed: bool,
    /// A stop was confirmed and nothing ran since.
    pub just_stopped: bool,
}

/// What the core has now, read apart from any window: for the panel inside VR and for the tray.
pub(crate) struct CoreState {
    pub default: Project,
    pub applied: Option<Project>,
    pub running: Option<Project>,
    pub audience: LiveAudienceSummary,
    pub files: FileStatus,
    offline: bool,
    last_stop: Option<(u64, bool)>,
}

impl CoreState {
    /// `held` is what safe mode [holds back](held_back). It may have been read a moment before.
    pub fn read(controller: &RealtimeController, snap: &RealtimeSnapshot, held: &[Feature]) -> Self {
        let core = controller.backend().core();
        let (active, runs) = (core.active_features(), core.running_features());
        let (default, applied, running) = (core.default_project(), core.active_project(), core.running_workflow());
        let files = core.file_status();
        let mut audience = LiveAudienceSummary::read(controller, applied.as_ref().unwrap_or(&default), files.active);
        audience.tell_failures(snap);
        (audience.starting, audience.budget_holds) = not_running(active, runs, held);
        let last_stop = controller.last_stop().get();
        Self { default, applied, running, audience, files, offline: snap.backend_exit_code.is_some(), last_stop }
    }

    pub fn observed(&self) -> Observed<'_> {
        Observed {
            default: &self.default,
            applied: self.applied.as_ref(),
            running: self.running.as_ref(),
            audience: &self.audience,
            offline: self.offline,
            stop_failed: self.last_stop.is_some_and(|(_, confirmed)| !confirmed),
            just_stopped: self.last_stop.is_some_and(|(_, confirmed)| confirmed) && !self.audience.any_live(),
        }
    }
}

/// The features that safe mode holds back.
pub(crate) fn held_back(core: &Core) -> Vec<Feature> {
    let readiness = core.feature_readiness();
    let held = |feature: &Feature| Block::parse(&readiness[feature.id()]).is_some_and(|block| block.budget.is_some());
    Feature::ALL.into_iter().filter(held).collect()
}

/// The features that start, and those that safe mode holds back. `held` was read a moment before
/// the switches: a feature that is on by now is held no more.
fn not_running(active: [bool; 6], running: [bool; 6], held: &[Feature]) -> (Vec<Feature>, Vec<Feature>) {
    let which = |what: &dyn Fn(usize, Feature) -> bool| {
        Feature::ALL.into_iter().enumerate().filter(|&(index, feature)| what(index, feature)).map(|(_, feature)| feature).collect()
    };
    (which(&|index, _| active[index] && !running[index]), which(&|index, feature| !active[index] && held.contains(&feature)))
}

impl<'a> Observed<'a> {
    pub fn applied_id(&self) -> u64 {
        self.applied.map_or(0, |p| p.id)
    }

    /// The workflow there is something to say of: the one that runs, or the applied one.
    pub fn current(&self) -> &'a Project {
        self.running.or(self.applied).unwrap_or(self.default)
    }

    /// Every workflow as its file has it: the default one, then the `saved` ones.
    pub fn rows(&self, saved: &[Project], default_deleted: bool) -> Vec<WorkflowRow> {
        let row = |project: &Project, missing| {
            let run = self.run_state(project.id, project, missing);
            WorkflowRow {
                id: project.id,
                name: if project.id == 0 { words::DEFAULT_NAME.to_string() } else { project.name.clone() },
                can_switch: !self.offline && project.unresolved.is_empty() && (run.on || !missing),
                run,
            }
        };
        // Keep the stop switch available when the settings route starts outside the list.
        let show_default = !default_deleted || self.running.is_some_and(|p| p.id == 0);
        let listed = show_default.then_some(self.default).into_iter().chain(saved);
        // The one that is on keeps its row, and its switch, when its file can no longer be read.
        let lost = self.running.or(self.applied).filter(|current| listed.clone().all(|project| project.id != current.id));
        listed.map(|project| row(project, false)).chain(lost.map(|project| row(project, true))).collect()
    }

    /// What the workflow `id` does, as `item` has it with the changes made to it. `missing` is
    /// whether its file cannot be read.
    pub fn run_state(&self, id: u64, item: &Project, missing: bool) -> RunState {
        let active = self.applied.unwrap_or(self.default);
        let applied = id == self.applied_id();
        // A runtime snapshot takes precedence over the applied workflow fallback.
        let current = self.running
            .or_else(|| self.audience.any_live().then_some(active))
            .filter(|current| current.id == id);
        let on = !self.offline && current.is_some();
        let live = if on { compute_live_node_ids(active, self.audience).len() } else { 0 };
        // A stop that nothing confirmed leaves open whether it still runs, unless parts of it are
        // seen to run.
        let unsure = self.offline || (applied && live == 0 && self.stop_failed);
        let problem = if missing {
            Some((words::MISSING_SOURCE, words::MISSING_SOURCE_SHORT, ItemMark::Attention))
        } else if on && current.is_some_and(|current| !current.is_run_of(item)) {
            Some((words::DIFFERENT, words::DIFFERENT_SHORT, ItemMark::Attention))
        } else if !item.unresolved.is_empty() {
            Some((ng::STATE_READ_ONLY, ng::STATE_READ_ONLY, ItemMark::Attention))
        } else {
            unsure.then_some((words::UNKNOWN_SHORT, words::UNKNOWN_SHORT, ItemMark::Failed))
        };
        let has = |feature: Feature| item.graph.nodes.iter().any(|node| feature_kinds(feature).contains(&node.kind.as_str()));
        // Just after a stop the reasons of the last start are over.
        let told = applied && !self.offline && !self.just_stopped;
        let trouble = if on && told && self.audience.failed.iter().any(|(feature, _)| has(*feature)) {
            Some((words::FAILED, Some(words::FAILED_SHORT), ItemMark::Failed))
        } else if told && self.audience.starting.iter().any(|feature| has(*feature)) {
            // Its icons take their color one after another, which says as much.
            Some((words::STARTING, None, ItemMark::Starting))
        } else if on && self.audience.budget_holds.iter().any(|feature| has(*feature)) {
            Some((words::HELD, Some(words::HELD_SHORT), ItemMark::Attention))
        } else {
            None
        };
        let count = active.graph.nodes.len();
        let mark = match problem.map(|(.., mark)| mark).or(trouble.map(|(.., mark)| mark)) {
            Some(mark) => mark,
            None if !on => ItemMark::Off,
            None if live == 0 => ItemMark::Stopped,
            None => ItemMark::Running,
        };
        let short = trouble.map(|(words, ..)| words.to_string())
            .or_else(|| (on && live > 0).then(|| tr!(ng::bar::LIVE, live = live, count = count).to_string()));
        let detail = match problem {
            Some((words, ..)) => words.to_string(),
            None => {
                let runs = if !on {
                    tr!(words::OFF, count = item.graph.nodes.len()).to_string()
                } else if applied && has_mic_recognition(active) {
                    capture_detail(active, self.audience, live)
                } else {
                    tr!(words::LIVE, live = live, count = count).to_string()
                };
                trouble.map_or(runs.clone(), |(words, ..)| format!("{words} · {runs}"))
            }
        };
        let alert = problem.map(|(_, words, _)| words).or(trouble.and_then(|(_, words, _)| words))
            .map(|words| Alert { words, failed: mark == ItemMark::Failed });
        let line = RunLine::of(current.filter(|_| on), self.audience, told, alert);
        let detail = std::iter::once(detail).chain(line.words()).collect::<Vec<_>>().join("\n");
        RunState { on, mark, detail, line, short }
    }
}

/// The second line of a running workflow that has a microphone path. `live` is the number of
/// cards the canvas shows as running. A capture that no switched-on microphone path accounts
/// for is named as on the cards, and a count of zero is left out beside it.
pub(super) fn capture_detail(project: &Project, audience: &LiveAudienceSummary, live: usize) -> String {
    let nodes = tr!(words::LIVE, live = live, count = project.graph.nodes.len()).to_string();
    if !audience.mic_live {
        format!("{}  {nodes}", ng::MIC_IDLE)
    } else if mic_recognition_on(project) {
        format!("{}  {nodes}", ng::CAPTURING)
    } else if live == 0 {
        words::OUTSIDE_CAPTURE.to_string()
    } else {
        format!("{}  {nodes}", words::OUTSIDE_CAPTURE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_the_icons_of_what_is_on_and_few_words_for_what_needs_the_user() {
        let _language = astarot_i18n::testing::use_language("ja");
        let projects = super::super::tests::sample_projects();
        let (plan, other) = (&projects.saved[0], &projects.saved[1]);
        let quiet = LiveAudienceSummary::default();
        let live = LiveAudienceSummary { mic_live: true, ..quiet.clone() };
        let observed = Observed {
            default: &projects.default, applied: Some(plan), running: Some(plan), audience: &quiet,
            offline: false, stop_failed: false, just_stopped: false,
        };
        let line = |observed: &Observed<'_>, item: &Project, missing: bool| {
            let run = observed.run_state(item.id, item, missing);
            // Whatever is drawn is also said.
            for words in run.line.words() {
                assert!(run.detail.contains(&words), "{}", run.detail);
            }
            (run.on, !run.line.parts.is_empty(), run.line.alert.map(|alert| (alert.words, alert.failed)))
        };
        assert_eq!(line(&observed, plan, false), (true, true, None), "all of it waits");
        assert_eq!(line(&observed, other, false), (false, false, None));
        assert_eq!(line(&Observed { audience: &live, ..observed }, plan, false), (true, true, None));

        let mut edited = plan.clone();
        edited.graph.nodes.pop();
        assert_eq!(line(&observed, &edited, false), (true, true, Some((words::DIFFERENT_SHORT, false))));
        assert_eq!(line(&observed, plan, true), (true, true, Some((words::MISSING_SOURCE_SHORT, false))));
        let mut newer = other.clone();
        newer.unresolved.push("external".into());
        assert_eq!(line(&observed, &newer, false), (false, false, Some((ng::STATE_READ_ONLY, false))));
        assert_eq!(line(&Observed { stop_failed: true, ..observed }, plan, false), (true, true, Some((words::UNKNOWN_SHORT, true))));
        assert_eq!(line(&Observed { offline: true, ..observed }, plan, false), (false, false, Some((words::UNKNOWN_SHORT, true))));

        let failed = LiveAudienceSummary { failed: vec![(Feature::MicInput, "なし".into())], ..quiet.clone() };
        assert_eq!(line(&Observed { audience: &failed, ..observed }, plan, false), (true, true, Some((words::FAILED_SHORT, true))));
        let starting = LiveAudienceSummary { starting: vec![Feature::MicInput], ..quiet.clone() };
        assert_eq!(line(&Observed { audience: &starting, ..observed }, plan, false), (true, true, None), "the icons tell of a start");
        let held = LiveAudienceSummary { budget_holds: vec![Feature::MicInput], ..quiet.clone() };
        assert_eq!(line(&Observed { audience: &held, ..observed }, plan, false), (true, true, Some((words::HELD_SHORT, false))));
        // What is not known goes before what failed.
        let both = Observed { audience: &failed, ..observed };
        assert_eq!(line(&both, &edited, false).2, Some((words::DIFFERENT_SHORT, false)));
    }

    #[test]
    fn a_feature_that_is_on_starts_until_it_runs_and_is_held_only_while_off() {
        let [first, second, third, ..] = Feature::ALL;
        let active = [true, true, false, false, false, false];
        let running = [true, false, false, false, false, false];
        assert_eq!(not_running(active, running, &[first, third]), (vec![second], vec![third]));
    }
}
