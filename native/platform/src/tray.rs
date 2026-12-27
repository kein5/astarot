//! System tray icon and companion menu boundary.

/// What the icon says of the workflow that is on, or that something keeps from running. The mark on
/// the icon says it without words, so there are few of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TrayState {
    /// Nothing is on: the icon has no mark.
    #[default]
    Off,
    /// It is on and none of it runs.
    Idle,
    /// It is on its way to run.
    Starting,
    Running,
    /// A part of it does not run for a reason that the user can put right.
    Attention,
    /// A part of it failed, or nothing is known of it.
    Failed,
}

impl TrayState {
    pub const ALL: [Self; 6] = [Self::Off, Self::Idle, Self::Starting, Self::Running, Self::Attention, Self::Failed];
}

/// The icon in one size, as the tray of the OS takes it: `size` by `size` pixels of red, green, blue
/// and how opaque they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayPicture {
    pub size: u32,
    pub rgba: Vec<u8>,
}

/// Draws the icon with the mark of a state, in every size there is of it.
pub type TrayPictures = fn(TrayState) -> Vec<TrayPicture>;

/// Maximum number of active resident plugin actions placed in the system tray menu (ADR-034).
pub const MAX_TRAY_PLUGIN_ACTIONS: usize = 8;

/// User actions emitted from the system tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    OpenMainWindow,
    OpenSettings,
    /// Open the control panel, or bring it to the front.
    OpenControlPanel,
    StopSpeech,
    StopTalk(crate::TalkTarget),
    ToggleMute,
    /// Turn Mic input on, and the workflow goes on as it is.
    TurnOnMic,
    /// Turn Mic input off, and the workflow goes on without it.
    TurnOffMic,
    /// Turn off the workflow of this number, which stops everything.
    TurnOffWorkflow(u64),
    /// Trigger one safe action declared by an active resident plugin node (ADR-034).
    PluginAction {
        node_id: String,
        action_id: String,
    },
    StopAll,
    Quit,
}

/// What became of a [`TrayAction`] handed to `Platform::tray_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayOutcome {
    /// The platform took it on. For "open" this means a live main window was asked to show
    /// itself, not that it is on screen yet: the window does so on its own thread. A window
    /// that is destroyed before it gets there was being closed, and closing the main window
    /// ends the application, so there is nothing left to recover.
    Done,
    /// The application has to: the action is handed back.
    ForApp(TrayAction),
}

/// What the tray menu's voice items can do now. The menu shows them only once the app says so
/// with [`TrayService::set_voice`]: an item that could do nothing is not offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrayVoice {
    /// Conversation generation and whether the proxy label applies.
    pub talk: Option<(crate::TalkTarget, bool)>,
    /// Whether there is a voice to silence.
    pub can_stop_speech: bool,
    /// Whether the route can be muted or unmuted.
    pub can_toggle_mute: bool,
    /// Whether the route is muted: the mute item carries a check mark.
    pub muted: bool,
}

/// Mic input in the tray menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayMic {
    pub on: bool,
    /// Whether it can be turned on now, or off while it is on.
    pub can_switch: bool,
}

/// The workflow that is on, in the tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayWorkflow {
    pub id: u64,
    pub name: String,
    /// None where it has no microphone.
    pub mic: Option<TrayMic>,
}

/// One safe action declared by an active resident plugin node, shown in the tray menu (ADR-034).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayPluginAction {
    pub node_id: String,
    pub action_id: String,
    pub label: String,
}

/// What runs, as the tray menu has it once the core is ready.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrayRun {
    /// One workflow is on at a time.
    pub workflow: Option<TrayWorkflow>,
    /// Whether there is anything to stop.
    pub can_stop_all: bool,
    /// Active resident plugin actions exposed in the tray menu (bounded by [`MAX_TRAY_PLUGIN_ACTIONS`]).
    pub plugin_actions: Vec<TrayPluginAction>,
}

/// The words of the tray menu, in the UI language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayLabels {
    pub open_main: String,
    pub open_settings: String,
    pub open_panel: String,
    pub stop_talk: String,
    pub stop_proxy: String,
    pub stop_speech: String,
    pub mute: String,
    pub mic: String,
    pub stop_all: String,
    /// Stands over the line of the workflow, which has only the name that the user gave it.
    pub workflow: String,
    /// Stands over active resident plugin actions when present.
    pub plugin_actions: String,
    pub quit: String,
    pub confirm_quit: String,
}

/// One line of the tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayMenuEntry {
    /// `checked` is none for a line that is no check box.
    Item { action: TrayAction, label: String, enabled: bool, checked: Option<bool> },
    /// Names the lines under it. It cannot be pressed.
    Heading(String),
    Separator,
}

/// The tray menu, top to bottom, as every tray backend shows it. What stops or silences something
/// comes first, so that it is at once at hand, then the workflow that is on, and then the windows.
/// The first two are there only while `voice` and `run` are known.
pub fn tray_menu(labels: &TrayLabels, voice: Option<TrayVoice>, run: Option<&TrayRun>) -> Vec<TrayMenuEntry> {
    let item = |action, label: &str, enabled, checked| TrayMenuEntry::Item {
        action,
        label: label.to_owned(),
        enabled,
        checked,
    };
    let mut menu = Vec::new();
    if let Some(voice) = voice {
        if let Some((generation, proxy)) = voice.talk.filter(|(id, _)| *id != crate::TalkTarget::default()) {
            let label = if proxy { &labels.stop_proxy } else { &labels.stop_talk };
            menu.push(item(TrayAction::StopTalk(generation), label, true, None));
        }
        menu.push(item(TrayAction::StopSpeech, &labels.stop_speech, voice.can_stop_speech, None));
        menu.push(item(TrayAction::ToggleMute, &labels.mute, voice.can_toggle_mute, Some(voice.muted)));
    }
    if let Some(run) = run {
        if let Some(mic) = run.workflow.as_ref().and_then(|workflow| workflow.mic) {
            let action = if mic.on { TrayAction::TurnOffMic } else { TrayAction::TurnOnMic };
            menu.push(item(action, &labels.mic, mic.can_switch, Some(mic.on)));
        }
        menu.push(item(TrayAction::StopAll, &labels.stop_all, run.can_stop_all, None));
        if let Some(workflow) = &run.workflow {
            menu.push(TrayMenuEntry::Separator);
            menu.push(TrayMenuEntry::Heading(labels.workflow.clone()));
            menu.push(item(TrayAction::TurnOffWorkflow(workflow.id), &workflow.name, run.can_stop_all, Some(true)));
        }
        if !run.plugin_actions.is_empty() {
            menu.push(TrayMenuEntry::Separator);
            menu.push(TrayMenuEntry::Heading(labels.plugin_actions.clone()));
            for action in run.plugin_actions.iter().take(MAX_TRAY_PLUGIN_ACTIONS) {
                menu.push(item(
                    TrayAction::PluginAction {
                        node_id: action.node_id.clone(),
                        action_id: action.action_id.clone(),
                    },
                    &action.label,
                    true,
                    None,
                ));
            }
        }
    }
    if !menu.is_empty() {
        menu.push(TrayMenuEntry::Separator);
    }
    menu.push(item(TrayAction::OpenMainWindow, &labels.open_main, true, None));
    menu.push(item(TrayAction::OpenSettings, &labels.open_settings, true, None));
    menu.push(item(TrayAction::OpenControlPanel, &labels.open_panel, true, None));
    menu.push(TrayMenuEntry::Separator);
    menu.push(item(TrayAction::Quit, &labels.quit, true, None));
    menu
}

/// Receives what the user picked in the tray, on the tray's own thread.
pub type TrayHandler = std::sync::Arc<dyn Fn(TrayAction) + Send + Sync>;

/// OS tray icon integration boundary.
pub trait TrayService: Send + Sync {
    /// Whether an icon is in the tray. Closing the window keeps the app running only then.
    fn is_available(&self) -> bool;
    /// Puts the mark of `state` on the icon.
    fn set_state(&self, state: TrayState);
    /// What the icon says under the name of the app while the pointer is on it. Its lines are apart
    /// by a line break.
    fn set_tooltip(&self, tooltip: &str);
    fn set_visible(&self, visible: bool);
    /// Updates the menu language without replacing the icon or changing the voice state.
    fn set_labels(&self, _labels: TrayLabels) {}
    /// Tells the menu what its voice items can do; `None` takes them out of the menu.
    fn set_voice(&self, voice: Option<TrayVoice>) {
        let _ = voice;
    }
    /// Tells the menu what runs; `None` takes it out of the menu.
    fn set_run(&self, run: Option<TrayRun>) {
        let _ = run;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn labels() -> TrayLabels {
        TrayLabels {
            open_main: "Open ASTAROT".into(),
            open_settings: "Open settings".into(),
            open_panel: "Open the ASTAROT control panel".into(),
            stop_talk: "End Talk AI".into(),
            stop_proxy: "End proxy conversation".into(),
            stop_speech: "Stop speech".into(),
            mute: "Mute".into(),
            mic: "Mic input".into(),
            stop_all: "Stop all".into(),
            workflow: "Workflow".into(),
            plugin_actions: "Plugin actions".into(),
            quit: "Quit".into(),
            confirm_quit: "Confirm quit".into(),
        }
    }

    /// A workflow of the user's own is on, with its microphone.
    pub fn run() -> TrayRun {
        let mic = Some(TrayMic { on: true, can_switch: true });
        TrayRun { workflow: Some(TrayWorkflow { id: 3, name: "Captions".into(), mic }), can_stop_all: true, plugin_actions: Vec::new() }
    }

    /// The menu as it reads: each line with its check mark, those that cannot be pressed in
    /// parentheses, and an empty one between the groups.
    fn read(menu: &[TrayMenuEntry]) -> Vec<String> {
        menu.iter()
            .map(|entry| match entry {
                TrayMenuEntry::Item { label, enabled, checked, .. } => {
                    let mark = if *checked == Some(true) { "✓ " } else { "" };
                    if *enabled { format!("{mark}{label}") } else { format!("({mark}{label})") }
                }
                TrayMenuEntry::Heading(words) => format!("[{words}]"),
                TrayMenuEntry::Separator => String::new(),
            })
            .collect()
    }

    #[test]
    fn before_the_core_is_ready_the_menu_opens_the_windows_and_quits() {
        assert_eq!(read(&tray_menu(&labels(), None, None)), ["Open ASTAROT", "Open settings", "Open the ASTAROT control panel", "", "Quit"]);
    }

    #[test]
    fn active_plugin_actions_appear_in_the_tray_menu_bounded_to_limit() {
        let mut r = run();
        for i in 0..10 {
            r.plugin_actions.push(TrayPluginAction {
                node_id: "p1".into(),
                action_id: format!("act_{i}"),
                label: format!("Action {i}"),
            });
        }
        let menu = tray_menu(&labels(), None, Some(&r));
        let lines = read(&menu);
        assert!(lines.contains(&"[Plugin actions]".to_owned()), "{lines:?}");
        assert!(lines.contains(&"Action 0".to_owned()), "{lines:?}");
        assert!(lines.contains(&"Action 7".to_owned()), "{lines:?}");
        assert!(!lines.contains(&"Action 8".to_owned()), "must cap at MAX_TRAY_PLUGIN_ACTIONS: {lines:?}");
        let plugin_items: Vec<_> = menu
            .iter()
            .filter(|e| matches!(e, TrayMenuEntry::Item { action: TrayAction::PluginAction { .. }, .. }))
            .collect();
        assert_eq!(plugin_items.len(), MAX_TRAY_PLUGIN_ACTIONS);
    }

    #[test]
    fn what_stops_something_comes_first_and_then_the_workflow_that_is_on() {
        let voice = TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: true, muted: true };
        assert_eq!(read(&tray_menu(&labels(), Some(voice), Some(&run()))), [
            "(Stop speech)", "✓ Mute", "✓ Mic input", "Stop all", "",
            "[Workflow]", "✓ Captions", "",
            "Open ASTAROT", "Open settings", "Open the ASTAROT control panel", "",
            "Quit",
        ]);
    }

    #[test]
    fn mic_input_is_there_only_while_a_workflow_that_has_a_microphone_is_on() {
        let first = |run: &TrayRun| read(&tray_menu(&labels(), None, Some(run)))[..4].to_vec();
        let with_mic = |mic| TrayRun { workflow: run().workflow.map(|workflow| TrayWorkflow { mic, ..workflow }), ..run() };
        assert_eq!(first(&with_mic(Some(TrayMic { on: false, can_switch: true }))), ["Mic input", "Stop all", "", "[Workflow]"]);
        assert_eq!(first(&with_mic(Some(TrayMic { on: true, can_switch: false }))), ["(✓ Mic input)", "Stop all", "", "[Workflow]"]);
        assert_eq!(first(&with_mic(None)), ["Stop all", "", "[Workflow]", "✓ Captions"]);
        // Nothing stands in for a workflow while none is on.
        assert_eq!(first(&TrayRun::default()), ["(Stop all)", "", "Open ASTAROT", "Open settings"]);
    }

    #[test]
    fn the_line_of_mic_input_asks_for_what_its_check_mark_does_not_say_yet() {
        for (on, asked) in [(true, TrayAction::TurnOffMic), (false, TrayAction::TurnOnMic)] {
            let mut run = run();
            run.workflow.as_mut().unwrap().mic = Some(TrayMic { on, can_switch: true });
            let menu = tray_menu(&labels(), None, Some(&run));
            assert!(matches!(&menu[0], TrayMenuEntry::Item { action, .. } if *action == asked), "{menu:?}");
        }
    }
}
