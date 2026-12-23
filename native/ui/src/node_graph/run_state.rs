//! What a workflow does now. The sidebar, the tools over the graph and the panel inside VR all
//! say it from here, so that none of them tells another state than the rest.
use super::*;
use crate::feature_switches::Feature;
use ng::sidebar as words;
use segal_cpui::ItemMark;

/// What a workflow does now, for its row and for the tools over the graph.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RunState {
    pub on: bool,
    pub mark: ItemMark,
    /// The words of its row.
    pub detail: String,
    /// How much of it runs, or what keeps a part of it from running. None while it is off.
    pub short: Option<String>,
}

/// What is known of the core, for [`RunState`].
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

impl Observed<'_> {
    pub fn applied_id(&self) -> u64 {
        self.applied.map_or(0, |p| p.id)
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
            Some((words::MISSING_SOURCE, ItemMark::Attention))
        } else if on && current.is_some_and(|current| current != item) {
            Some((words::DIFFERENT, ItemMark::Attention))
        } else if !item.unresolved.is_empty() {
            Some((ng::STATE_READ_ONLY, ItemMark::Attention))
        } else {
            unsure.then_some((words::UNKNOWN_SHORT, ItemMark::Failed))
        };
        let has = |feature: Feature| item.graph.nodes.iter().any(|node| feature_kinds(feature).contains(&node.kind.as_str()));
        // Just after a stop the reasons of the last start are over.
        let told = applied && !self.offline && !self.just_stopped;
        let trouble = if on && told && self.audience.failed.iter().any(|(feature, _)| has(*feature)) {
            Some((words::FAILED, ItemMark::Failed))
        } else if told && self.audience.starting.iter().any(|feature| has(*feature)) {
            Some((words::STARTING, ItemMark::Starting))
        } else if on && self.audience.budget_holds.iter().any(|feature| has(*feature)) {
            Some((words::HELD, ItemMark::Attention))
        } else {
            None
        };
        let count = active.graph.nodes.len();
        let mark = match problem.or(trouble) {
            Some((_, mark)) => mark,
            None if !on => ItemMark::Off,
            None if live == 0 => ItemMark::Stopped,
            None => ItemMark::Running,
        };
        let short = trouble.map(|(words, _)| words.to_string())
            .or_else(|| (on && live > 0).then(|| tr!(ng::bar::LIVE, live = live, count = count).to_string()));
        let detail = match problem {
            Some((words, _)) => words.to_string(),
            None => {
                let runs = if !on {
                    tr!(words::OFF, count = item.graph.nodes.len()).to_string()
                } else if applied && has_mic_recognition(active) {
                    capture_detail(active, self.audience, live)
                } else {
                    tr!(words::LIVE, live = live, count = count).to_string()
                };
                trouble.map_or(runs.clone(), |(words, _)| format!("{words} · {runs}"))
            }
        };
        RunState { on, mark, detail, short }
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
