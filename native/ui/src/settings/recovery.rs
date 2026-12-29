//! Emergency stop belongs to the desktop host, independent of which window requested it.
use super::*;
use crate::node_graph::{RecoveryDisplay, feature_kinds};
use astarot_core::controller::messages::plan::{Project, free_graph::requires_consent_kind};
use astarot_i18n::keys::node_graph as ng;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
struct RouteState {
    selected: Option<Project>,
    default: Project,
    send: bool,
    receive: bool,
    destinations: Vec<Value>,
}

impl RouteState {
    fn current(projects: &Projects, config: &Config) -> Self {
        Self {
            selected: projects.active.clone(),
            default: projects.default.clone(),
            send: config.read(keys::SEND_MESSAGE_TO_VRC),
            receive: config.read(keys::SEND_RECEIVED_MESSAGE_TO_VRC),
            destinations: vec![
                config.read_json(keys::OSC_IP_ADDRESS),
                config.read_json(keys::OCR_WINDOW_TITLE),
                config.read_json(keys::OCR_CAPTURE_REGION),
                config.read_json(keys::OCR_VR_CAPTURE_REGION),
                config.read_json(keys::VOICE_SETTINGS),
                config.read_json(keys::DIRECT_VOICE_SETTINGS),
                config.read_json(keys::REALTIME_ASR_SETTINGS),
                config.read_json(keys::SPEECH_SERVER_SETTINGS),
                config.read_json(keys::CTRANSLATE2_WEIGHT_TYPE),
                config.read_json(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE),
                config.read_json(keys::LOGGER_FEATURE),
                config.read_json(keys::CONVERSATION_LOG_DIRECTORY),
            ],
        }
    }

    fn project(&self) -> &Project {
        self.selected.as_ref().unwrap_or(&self.default)
    }

    fn matches(&self, current: &Self) -> bool {
        // Project equality intentionally ignores transient device and model settings.
        let mut before = self.default.config_summary.clone();
        // A budget adjustment is safe to retry because each start reads fresh readiness.
        before.safe_mode = current.default.config_summary.safe_mode;
        before.resource_budget_deduction_gib =
            current.default.config_summary.resource_budget_deduction_gib;
        self == current && before == current.default.config_summary
    }

    fn hold(&self, feature: Feature, held: &mut BTreeSet<String>) -> bool {
        let project = self.project();
        let kinds = feature_kinds(feature);
        let legacy = match feature {
            Feature::MicInput => {
                self.send
                    && self.default.routes.get("mic_chatbox").on
                    && project.routes.get("mic_chatbox").on
            }
            Feature::Listening => self.receive,
            _ => false,
        };
        let mut blocked = legacy;
        for node in &project.graph.nodes {
            if !requires_consent_kind(&node.kind) {
                continue;
            }
            // The host also has legacy outputs independent of custom graph edges.
            let gated = node.kind == "core.chatbox";
            if gated
                && !legacy
                && (!self.send || matches!(feature, Feature::MicInput | Feature::Listening))
            {
                continue;
            }
            let path = project
                .graph
                .nodes_between_kinds(kinds, &[&node.kind], true);
            if (legacy && gated) || path.contains(&node.id) {
                held.extend(path);
                held.insert(node.id.clone());
                blocked = true;
            }
        }
        blocked
    }
}

#[derive(Default, Debug)]
struct Attempt {
    remaining: std::collections::VecDeque<Feature>,
    revision: u64,
    waiting: Option<Feature>,
    failed: bool,
    budget: bool,
    resumed: bool,
    deadline: Option<Instant>,
}

#[derive(Debug)]
pub(super) struct Recovery {
    routes: RouteState,
    active: [bool; 6],
    talk: bool,
    files: bool,
    chat: bool,
    epoch: u64,
    after: u64,
    confirmed: bool,
    attempt: Option<Attempt>,
}

impl Recovery {
    fn capture(saved: &mut Option<Box<Self>>, projects: &Projects, config: &Config, audience: &LiveAudienceSummary) {
        if audience.only_chat_or_phrase() && let Some(saved) = saved.as_mut() {
            saved.chat |= audience.manual_chat_live;
        } else if audience.any_live() {
            *saved = Some(Box::new(Recovery {
                routes: RouteState::current(projects, config),
                active: audience.running_switches(),
                talk: audience.talk_live,
                files: projects.saving.is_some(),
                chat: audience.manual_chat_live,
                epoch: projects.epoch,
                after: 0,
                confirmed: false,
                attempt: None,
            }));
        }
    }

    fn result(&self, attempt: &Attempt, held: bool) -> String {
        let mut messages = Vec::new();
        if attempt.resumed && !attempt.failed {
            messages.push(ng::RESTORE_DONE);
        }
        if held {
            messages.push(ng::RESTORE_CONSENT);
        }
        if self.files {
            messages.push(ng::RESTORE_FILES);
        }
        if self.chat {
            messages.push(ng::RESTORE_CHAT);
        }
        if attempt.failed {
            messages.push(if attempt.budget {
                ng::RESTORE_BUDGET
            } else {
                ng::RESTORE_FAILED
            });
        }
        messages
            .into_iter()
            .map(|key| key.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl SettingsApp {
    pub(super) fn stop_from_desktop(&mut self) {
        let Some(controller) = &self.realtime else {
            return;
        };
        let projects = self.io_flow.projects(controller, false);
        let audience = self.build_live_audience(Some(&projects));
        let core = controller.backend().core();
        self.node_graph.begin_stop(&projects, &audience);
        Recovery::capture(&mut self.recovery, &projects, &self.config, &audience);
        self.io_flow.switch(controller, ProjectAction::StopAll);
        if let Some(saved) = &mut self.recovery {
            if saved.epoch == projects.epoch {
                saved.epoch = core.delivery_epoch();
            }
            saved.after = projects.last_stop.map_or(0, |s| s.0);
            saved.confirmed = false;
            saved.attempt = None;
        }
    }

    pub(super) fn restore_previous(&mut self) {
        let (Some(saved), Some(controller), Some(link)) =
            (&self.recovery, &self.realtime, self.core_link.clone())
        else {
            return;
        };
        if !saved.confirmed || saved.attempt.is_some() || !self.node_graph.recovery.available {
            return;
        }
        let projects = self.io_flow.projects(controller, false);
        if projects.busy {
            return;
        }
        let core = controller.backend().core();
        if saved.epoch != projects.epoch
            || !saved
                .routes
                .matches(&RouteState::current(&projects, &self.config))
        {
            self.restore_overtaken();
            return;
        }
        let now = Instant::now();
        let mut attempt = Attempt {
            deadline: Some(now + Duration::from_secs(10)),
            ..Default::default()
        };
        let mut held = BTreeSet::new();
        if saved.talk && !core.talk_ai_active() {
            held.extend(
                saved
                    .routes
                    .project()
                    .graph
                    .nodes
                    .iter()
                    .filter(|n| n.kind == "core.talk_ai" && requires_consent_kind(&n.kind))
                    .map(|n| n.id.clone()),
            );
        }
        let mut consent = saved.talk && !core.talk_ai_active();

        let current = core.active_features();
        for (i, feature) in Feature::ALL.into_iter().enumerate() {
            if !saved.active[i] || current[i] {
                continue;
            }
            if saved.routes.hold(feature, &mut held) {
                consent = true;
                continue;
            }
            attempt.remaining.push_back(feature);
        }
        self.node_graph.recovery = RecoveryDisplay {
            plan: saved.routes.project().id,
            held,
            pending: true,
            consent,
            ..Default::default()
        };
        if !attempt.remaining.is_empty() {
            attempt.revision = self.switches.refresh_for_restore(&link);
        }
        self.recovery.as_mut().unwrap().attempt = Some(attempt);
        // The user has gone on from the stop: what comes of it is what there is to say.
        self.node_graph.say_stopped(false);
    }

    /// Says that there is no way back: what it would bring back is no longer what was stopped.
    fn restore_overtaken(&mut self) {
        let message = ng::RESTORE_CHANGED.to_string();
        self.node_graph.recovery = RecoveryDisplay { message: message.clone(), ..Default::default() };
        self.notices.add(Notice {
            tone: NoticeTone::Warning, text: message, key: RECOVERY_NOTICE.into(), sticky: false, replaces: None,
        });
    }

    pub(super) fn poll_recovery(&mut self) {
        let Some(controller) = self.realtime.clone() else {
            return;
        };
        let controller = &controller;
        let now = Instant::now();
        let snap = controller.snapshot();
        let inputs = SwitchInputs {
            realtime: Some(&snap),
            muted: self.voice.state().muted(),
        };
        // The sidebar says what runs beside every screen.
        self.switches.poll(controller.link(), now, &inputs);
        if self.node_graph.stop_pending
            && let Some(result) = controller.last_stop().get()
        {
            // A panel-only frame can receive the acknowledgement before the graph reopens.
            let projects = self.io_flow.projects(controller, false);
            let audience = self.build_live_audience(Some(&projects));
            self.node_graph.observe_stop(self.io_flow.stopping_all(), Some(result), &audience);
        }
        let Some(saved) = &mut self.recovery else {
            return;
        };
        if !saved.confirmed {
            // The end of a stop inside VR meanwhile is not the answer to this one.
            if self.io_flow.stopping_all() {
                return;
            }
            let Some((seq, ok)) = controller.last_stop().get() else {
                return;
            };
            if seq <= saved.after {
                return;
            }
            if !ok {
                self.recovery = None;
                return;
            }
            saved.confirmed = true;
            self.node_graph.recovery.available = true;
            // Preview the same consent boundaries as restore_previous, without changing any routes.
            let display = &mut self.node_graph.recovery;
            for (i, feature) in Feature::ALL.into_iter().enumerate() {
                if saved.active[i] {
                    let targets = if saved.routes.hold(feature, &mut BTreeSet::new()) {
                        &mut display.guarded
                    } else {
                        &mut display.restorable
                    };
                    targets.push(feature.label().to_string());
                }
            }
        }
        if saved.attempt.is_none() && !self.node_graph.recovery.available {
            if saved.epoch != controller.backend().core().delivery_epoch() {
                self.node_graph.recovery = RecoveryDisplay::default();
                self.recovery = None;
            }
            return;
        }
        let Some(attempt) = &mut saved.attempt else {
            // The way back is told apart before the press, and holds again once the change is undone.
            let projects = self.io_flow.projects(controller, false);
            self.node_graph.recovery.changed =
                saved.epoch != projects.epoch || !saved.routes.matches(&RouteState::current(&projects, &self.config));
            return;
        };
        // A stop from inside VR comes before this check or after what is started below, never
        // between them.
        let _no_stop = controller.hold_stops();
        let core = controller.backend().core();
        let active = core.active_features();
        if saved.epoch != core.delivery_epoch() {
            self.restore_overtaken();
            self.recovery = None;
            return;
        }
        let expired = attempt.deadline.is_none_or(|d| now >= d);
        if let Some(feature) = attempt.waiting {
            let view = self.switches.view(feature, &inputs, now);
            if view.pending && !expired {
                return;
            }
            let i = Feature::ALL.iter().position(|&f| f == feature).unwrap();
            if !view.pending && view.on && core.running_features()[i] {
                attempt.resumed = true;
            } else {
                attempt.failed = true;
                attempt.budget |= view.block.is_some_and(|b| b.budget.is_some());
            }
            attempt.waiting = None;
            if !attempt.remaining.is_empty() {
                attempt.revision = self.switches.refresh_for_restore(controller.link());
                return;
            }
        }
        if !attempt.remaining.is_empty() && !expired {
            if !self.switches.refreshed_since(attempt.revision) {
                return;
            }
            let projects = self.io_flow.projects(controller, false);
            if !saved
                .routes
                .matches(&RouteState::current(&projects, &self.config))
            {
                self.restore_overtaken();
                self.recovery = None;
                return;
            }
            while let Some(feature) = attempt.remaining.pop_front() {
                let i = Feature::ALL.iter().position(|&f| f == feature).unwrap();
                if active[i] {
                    continue;
                }
                let view = self.switches.view(feature, &inputs, now);
                if view.on || view.pending || view.block.is_some() {
                    attempt.failed = true;
                    attempt.budget |= view.block.is_some_and(|b| b.budget.is_some());
                    continue;
                }
                // A press is a toggle. Only send it after both host and panel report off.
                attempt.waiting = Some(feature);
                let link = controller.link().clone();
                if !self.press_switch_with(feature, &link, &inputs, now) {
                    let attempt = self.recovery.as_mut().unwrap().attempt.as_mut().unwrap();
                    attempt.waiting = None;
                    attempt.failed = true;
                }
                return;
            }
        }
        attempt.failed |= !attempt.remaining.is_empty();
        let attempt = saved.attempt.take().unwrap();
        let display = &mut self.node_graph.recovery;
        display.pending = false;
        display.available = attempt.failed;
        display.budget = attempt.budget;
        display.message = saved.result(&attempt, display.consent);
        if !display.message.is_empty() {
            self.notices.add(Notice {
                tone: if attempt.failed || display.consent || saved.files || saved.chat {
                    NoticeTone::Warning
                } else {
                    NoticeTone::Success
                },
                text: display.message.clone(),
                key: RECOVERY_NOTICE.into(),
                sticky: false,
                replaces: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_only_stop_keeps_routes_without_adding_chat() {
        let (_dir, app) = super::super::tests::settings_for_test();
        let projects = crate::node_graph::tests::sample_projects();
        let mut saved = None;
        let live = LiveAudienceSummary { listening_live: true, ..Default::default() };
        Recovery::capture(&mut saved, &projects, &app.config, &live);
        let phrase = LiveAudienceSummary { recording_phrase: true, ..Default::default() };
        Recovery::capture(&mut saved, &projects, &app.config, &phrase);
        let original = saved.unwrap();
        assert_eq!(original.active, live.running_switches());
        assert!(!original.chat);
    }

    #[test]
    fn unfinished_chat_does_not_replace_switches_routes_or_epoch() {
        let (_dir, app) = super::super::tests::settings_for_test();
        let mut projects = crate::node_graph::tests::sample_projects();
        let mut saved = None;
        let mut audience = LiveAudienceSummary {
            translation_live: true, manual_chat_live: true, ..Default::default()
        };
        Recovery::capture(&mut saved, &projects, &app.config, &audience);
        audience.translation_live = false;
        projects.epoch += 1;
        projects.active = Some(projects.saved[0].clone());
        Recovery::capture(&mut saved, &projects, &app.config, &audience);
        let original = saved.as_ref().unwrap();
        assert_eq!(original.active, [true, false, false, false, false, false]);
        assert!(original.chat);
        assert_ne!(original.epoch, projects.epoch);
        assert!(!original.routes.matches(&RouteState::current(&projects, &app.config)));

        // A genuinely new switch still replaces the old snapshot.
        audience.tts_live = true;
        Recovery::capture(&mut saved, &projects, &app.config, &audience);
        assert_eq!(saved.unwrap().active, [false, false, false, false, true, false]);
    }
}
