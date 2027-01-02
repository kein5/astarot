//! The control panel: the small everyday screen beside the tray icon.
//!
//! It has what is pressed while the user talks, and nothing that is set up once (decided on
//! 2026-12-24): no language, model, device or folder. Mute and Stop all stay at the top
//! ([`crate::voice_controls`]). An open Talk AI conversation has its own controls below them. Then
//! comes the workflow that is on, with an icon for each input and output that its nodes use
//! ([`strip`]): each shows the state the core reports and, pressed while something it needs is
//! missing, says why it cannot turn on and where to set it up. The other workflows follow it. At
//! its foot, a row that opens the settings, closes the panel or quits the app.
//!
//! The panel is a screen and nothing else: it is drawn from the state it is given and says
//! what was pressed ([`PanelAction`]). The window that hosts it carries the presses out, so the
//! panel is the same in a window of its own, in a test, and wherever else it is put.

use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::{companion, main_page, studio};
use astarot_i18n::tr;
mod rows;
mod strip;
mod workflows;
pub use crate::settings::stop_question::{ArmedConfirm, ArmedKind};
pub use strip::ChatView;
pub use workflows::WorkflowsView;
pub(crate) use rows::{menu_field, menu_field_width};
use rows::{RowWords, Said, button_row, card, card_body, fold_row, icon_button, row_margin, switch_row};
use astarot_platform::TalkAction;
use crate::way_out::{open_page, told_with_link};
use crate::core_link::talk_ai::{Mode, Snapshot};
use cpui::{FontWeight, IconName, Key, Rect, Response, Style, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, ToastPlacement, group, place_toasts, progress, scaled_switch, status_readout};

use crate::feature_switches::{Feature, SwitchView};
use crate::message_box::{CHATBOX_MAX_LENGTH, SendRules, chatbox_length, is_too_long};
use crate::notices::STARTUP_STEPS;
use astarot_core::controller::messages::plan::Project;
pub use astarot_core::plugin::PluginActionInfo;
use crate::io_flow::is_failure;
use crate::settings_frame::PageId;
use crate::tab_stops::TabStops;
use crate::voice_controls::VoiceState;

/// The panel's name, which is the app's. Not translated, as in the shipping app's panel.
const PANEL_NAME: &str = "ASTAROT";

/// The lowest panel, in logical px at 100% UI scaling, whose switches scroll on their own.
const PINNED_MIN_HEIGHT: f32 = 380.0;

/// The room CPUI keeps for the scroll bar beside what scrolls. The panel's own margin holds it,
/// so that the cards end where the buttons over and under them do.
const SCROLLBAR_GUTTER: f32 = 14.0;

/// The narrowest panel, in logical px at 100% UI scaling, with its full margins and with the send
/// button beside the field.
const NARROW_WIDTH: f32 = 300.0;

/// The narrowest panel, in logical px at 100% UI scaling, with a workflow's buttons beside its name.
const PAIRED_MIN_WIDTH: f32 = 240.0;

/// What was pressed on the panel, for its host to carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelAction {
    /// Close the notice of a start or a stop.
    DismissNotice,
    ApplyProject(Box<Project>),
    /// Arm inline Stop all confirmation.
    StopAll,
    /// Confirm the armed inline Stop all button.
    ConfirmStopAll,
    Talk(TalkAction, astarot_platform::TalkTarget),
    /// Mute, or unmute while muted.
    ToggleMute,
    /// A feature was pressed: on, off, or, while it is blocked, to say why.
    Toggle(Feature),
    /// Clear the currently shown blocked-feature guidance when another icon takes over.
    DismissExplained,
    /// Open the settings on a page: where a blocked switch is set up.
    OpenSettingsPage(PageId),
    /// Open this workflow on the graph in the main window, by its id: 0 is the default. Unsaved
    /// edits are asked about first.
    OpenInGraph(u64),
    /// Turn the caption overlay on or off.
    ToggleCaptionOverlay,
    /// Turn sending to VRChat on or off. Never sent before the user agreed to it once.
    ToggleChat,
    /// Open the main window on what the workflow saves to files, where the folder is chosen.
    OpenFiles,
    /// Send what is typed in the message box: Enter or the send button.
    SendMessage,
    OpenHeld,
    ResumeDraft,
    /// The message box's text was edited.
    MessageEdited,
    /// Send a saved phrase, by its slot.
    SendPhrase(&'static str),
    /// Trigger one safe action declared by an active resident plugin node (ADR-034).
    TriggerPluginAction {
        node_id: String,
        action_id: String,
    },
    /// The keyboard left the message box.
    MessageLeft,
    OpenSettings,
    Restart,
    OpenStartupLogs,
    /// Close the panel only: the app goes on.
    Close,
    /// Arm inline Quit confirmation.
    Quit,
    /// Confirm the armed inline Quit button.
    ConfirmQuit,
}

/// What the panel is drawn from.
pub struct PanelContext<'a> {
    pub theme: &'a SegalTheme,
    /// Whether the core has started and takes requests. Before that nothing can be pressed
    /// but the foot's row.
    pub ready: bool,
    /// Whether the core has ended: it will not be ready again in this run.
    pub ended: bool,
    /// The start-up's step, 1 to 4, while the core starts; none before its first report.
    pub startup_step: Option<u8>,
    pub voice: &'a VoiceState,
    pub talk: Option<Snapshot>,
    /// The feature switches, in order. Empty where the host has none.
    pub switches: &'a [SwitchView],
    /// The blocked switch whose reason is shown.
    pub explained: Option<Feature>,
    /// What the core refused of the last press of a switch, or what a feature last failed with.
    pub switch_refusal: Option<&'a PanelRefusal>,
    /// The message box; none where the host has no core to send through.
    pub message: Option<MessageView<'a>>,
    /// Whether messages go to VRChat; none until the core is ready.
    pub chat: Option<ChatView<'a>>,
    /// Whether captions show on the desktop; none where this PC cannot show them.
    pub caption_overlay: Option<bool>,
    /// The workflows and what runs of them; none until the core is ready.
    pub workflows: Option<&'a WorkflowsView>,
    /// The saved phrases with words or audio, while their feature is on.
    pub phrases: &'a [PhraseButton],
    /// Safe actions declared by active, non-faulted resident plugin nodes (ADR-034).
    pub plugin_actions: &'a [PluginActionInfo],
    /// Inline 5-second confirmation state armed on the panel's Stop all or Quit button.
    pub armed_confirm: Option<crate::settings::stop_question::ArmedConfirm>,
    /// True when Escape was already consumed this frame to cancel an armed confirmation.
    pub escape_consumed: bool,
}

/// A refusal or a failure that the panel says among its switches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelRefusal {
    /// The feature it is about: it is said with its name under the icons. Above them without one.
    pub feature: Option<Feature>,
    pub words: String,
    /// The settings page that resolves it, when one applies.
    pub page: Option<PageId>,
}

/// A saved phrase's button on the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhraseButton {
    pub draft: bool,
    pub waiting_for_logs: bool,
    pub slot: &'static str,
    /// Its full words on one line ([`crate::saved_phrases_page::label_of`]).
    pub label: String,
    /// Whether its audio plays in place of reading it aloud.
    pub audio: bool,
}

/// What the message box is drawn from, beside its text.
#[derive(Debug, Clone, Copy)]
pub struct MessageView<'a> {
    pub rules: SendRules,
    /// A message waits for the core's answer: no other is sent meanwhile.
    pub sending: bool,
    pub waiting_for_logs: bool,
    /// Why the last message was not sent, in words.
    pub failure: Option<&'a str>,
}

/// The control panel's screen.
#[derive(Debug)]
pub struct ControlPanel {
    pub(crate) destinations: String,
    details: bool,
    previous: Option<(std::time::Instant, String, String)>,
    correction_targets: Option<String>,
    pub(crate) held_count: usize,
    pub(crate) overflow: bool,
    pub(crate) recovery: Option<String>,
    /// The panel's controls, so that Tab goes through them also where they scroll.
    stops: TabStops,
    /// Whether the message box had the keyboard in the last frame.
    message_focused: bool,
    composing: bool,
    /// Whether it says why messages do not go to VRChat.
    chat_told: bool,
    pub(crate) logs_failed: bool,
    kept: workflows::Kept,
}

impl Default for ControlPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlPanel {
    pub(crate) fn remember(&mut self, last: (std::time::Instant, String, String)) {
        if self.previous.as_ref().is_none_or(|old| old.0 < last.0) {
            self.previous = Some(last);
        }
    }

    pub fn new() -> Self {
        // Every control of the panel is a stop: Tab goes round among them.
        Self {
            destinations: String::new(),
            details: false,
            previous: None,
            correction_targets: None,
            held_count: 0,
            overflow: false,
            recovery: None,
            stops: TabStops::new().closed(),
            message_focused: false,
            composing: false,
            chat_told: false,
            logs_failed: false,
            kept: workflows::Kept::default(),
        }
    }

    /// Draws the panel and returns what was pressed in this frame.
    /// `draft` is the message box's text, which the box edits in place.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, draft: &mut String) -> Vec<PanelAction> {
        let theme = cx.theme;
        let mut actions = Vec::new();
        let box_had_keyboard = self.message_focused;
        let confirming = cx.armed_confirm.is_some() || cx.escape_consumed;
        self.stops.begin();
        // A panel high enough keeps the mute, the stop and the foot in place while the workflows
        // scroll between them. A lower one scrolls as a whole, so that no part of it is left
        // with no room at all.
        let (_, height) = ui.window_size();
        let scale = theme.ui_scaling_percent as f32 / 100.0;
        let whole = height < PINNED_MIN_HEIGHT * scale;
        // The scroll bar's room is a part of the margin on its side.
        let margin = panel_margin(ui, theme);
        let gutter = SCROLLBAR_GUTTER.min(margin);
        let end = if whole { margin - gutter } else { margin };
        let outer = if whole { ui.scroll().scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter() } else { ui.column() };
        let mut top_bars_height = 0.0f32;
        let mut inner = None;
        let gap = theme.spacing.small + theme.spacing.xsmall;
        let (_, area) = outer.fill().p(margin).pr(end).gap(gap).bg(theme.palette.canvas).children_with_response(|ui| {
            let (_, top) = ui.column().w_fill().gap(theme.spacing.small).children_with_response(|ui| {
                self.header(ui, cx, &mut actions);
                if let Some(refusal) = cx.voice.refusal() {
                    ui.key("voice-refusal", |ui| status_readout(ui, theme, ReadoutTone::Failed, &refusal.words()));
                }
                if cx.workflows.is_some_and(|view| view.projects.recording) {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{tr!(flow_text::RECORDING_NOW)}</text>
                    });
                }
            });
            top_bars_height = top.rect().y + top.rect().h;
            if cx.ended {
                segal_cpui::view!(ui, theme, {
                    <col class="size-full center">
                        {
                            ui.column().w_fill().max_w(410.).gap(theme.spacing.medium).p(theme.spacing.large)
                                .rounded(theme.radii.control).bg(theme.palette.surface).border(1., theme.palette.border).items_center().children(|ui| {
                                    segal_cpui::view!(ui, theme, {
                                        <status_readout tone={ReadoutTone::Failed} message={&main_page::BACKEND_DISCONNECTED.to_string()} />
                                        <text class="w-full text-description">{tr!(main_page::ENGINE_ENDED)}</text>
                                    });
                                    let restart = ui.button(tr!(main_page::RESTART_PANEL)).primary().response();
                                    self.stops.add(&restart);
                                    if restart.clicked() {
                                        actions.push(PanelAction::Restart);
                                    }
                                    let logs = ui.button(tr!(main_page::OPEN_STARTUP_LOGS)).outline().response();
                                    self.stops.add(&logs);
                                    if logs.clicked() {
                                        actions.push(PanelAction::OpenStartupLogs);
                                    }
                                    if self.logs_failed {
                                        segal_cpui::view!(ui, theme, {
                                            <status_readout tone={ReadoutTone::Warning} message={&main_page::NO_STARTUP_LOGS.to_string()} />
                                        });
                                    }
                                });
                        }
                    </col>
                });
                if !draft.is_empty() {
                    let copy = ui.text_input(draft).read_only().w_fill().aria_label(tr!(studio::MESSAGE_INPUT)).response();
                    self.stops.add(&copy);
                }
                self.footer(ui, cx, margin, &mut actions);
                return;
            }
            self.startup(ui, cx);
            // The saved phrases scroll with the switches, so that the message box and the foot
            // stay in reach however many there are.
            if whole {
                self.workflows(ui, cx, &mut actions);
                self.phrases(ui, cx, &mut actions);
                self.plugin_actions(ui, cx, &mut actions);
            } else {
                let (_, switches) = ui.scroll().scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter().fill().mr(-gutter).children_with_response(|ui| {
                    ui.column().w_fill().gap(gap).children(|ui| {
                        self.workflows(ui, cx, &mut actions);
                        self.phrases(ui, cx, &mut actions);
                        self.plugin_actions(ui, cx, &mut actions);
                    });
                });
                inner = Some(switches);
            }
            self.message_box(ui, cx, draft, &mut actions);
            self.footer(ui, cx, margin, &mut actions);
        });
        place_toasts(ui, theme, ToastPlacement::Conversation, 0.0, top_bars_height);
        // Tab goes through every control, also the ones scrolled out of view.
        self.stops.end_in(ui, inner.as_ref().unwrap_or(&area));
        self.kept.end(ui, self.stops.keyboard());
        // Escape closes the panel, as in the shipping app. In the message box it is the
        // field's own key: CPUI takes the keyboard out of the field on it, and the box had it
        // in the frame before.
        if !confirming && ui.key_pressed(Key::Escape) && !self.message_focused && !box_had_keyboard {
            actions.push(PanelAction::Close);
        }
        actions
    }

    /// The app's name, what the core does while it takes no press, then Mute and Stop all, as at
    /// the end of the main window's bottom bar.
    fn header(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        // What does not fit beside the name goes under it.
        ui.flow().w_fill().gap(theme.spacing.small).items_center().justify_between().children(|ui| {
            // i18n-exempt: the app's name
            segal_cpui::view!(ui, theme, {
                <heading class="text-subheading font-semibold">{PANEL_NAME}</heading>
            });
            let state = (!cx.ready && !cx.ended).then_some(companion::STATE_STARTING);
            if let Some(state) = state {
                segal_cpui::view!(ui, theme, {
                    <text class="text-description text-secondary">{state.to_string()}</text>
                });
            }
            ui.row().gap(theme.spacing.small).items_center().children(|ui| self.stops_at_the_top(ui, cx, actions));
        });
    }

    fn stops_at_the_top(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let can_mute = cx.ready && !cx.voice.resume_blocked();
        let mute = crate::node_graph::mute_button(ui, cx.theme, cx.voice, can_mute);
        if can_mute {
            self.stops.add(&mute);
        }
        if mute.changed() {
            actions.push(PanelAction::ToggleMute);
        }
        if let Some(armed) = cx.armed_confirm.as_ref().filter(|armed| armed.kind == crate::settings::stop_question::ArmedKind::StopAll) {
            let stop = crate::confirm::armed_button(
                ui,
                cx.theme,
                &flow_text::CONFIRM_STOP_ALL.to_string(),
                Some(&armed.detail),
                armed.remaining,
                true,
            );
            if armed.focus {
                ui.focus(&stop);
            }
            self.stops.add(&stop);
            if stop.clicked() && armed.confirmable {
                actions.push(PanelAction::ConfirmStopAll);
            }
            return;
        }
        let Some(view) = cx.workflows else { return };
        let active = cx.ready && (view.audience.any_live() || view.projects.recording || view.projects.saving.is_some() || cx.voice.stop_offered()
            || cx.switches.iter().any(|switch| switch.on || switch.pending)
            || cx.talk.as_ref().is_some_and(crate::settings::talk_ai::visible));
        let stop = ui.button(tr!(flow_text::STOP_ALL)).small().outline().disabled(!active).response();
        if !active {
            segal_cpui::tooltip(ui, cx.theme, &stop, astarot_i18n::keys::cpui::settings::translation::IDLE);
        }
        if active {
            self.stops.add(&stop);
            if stop.clicked() {
                actions.push(PanelAction::StopAll);
            }
        }
    }

    /// While the core starts: that it is starting, and how far it has come. The controls under
    /// it keep their places and take no press until it is ready.
    fn startup(&self, ui: &mut Ui<'_>, cx: &PanelContext<'_>) {
        let theme = cx.theme;
        // In a scope of its own: when it goes, the controls after it keep their identity, and
        // with it the keyboard.
        ui.key("panel-startup", |ui| {
            if cx.ready || cx.ended {
                return;
            }
            Self::startup_rows(ui, cx, theme);
        });
    }

    fn startup_rows(ui: &mut Ui<'_>, cx: &PanelContext<'_>, theme: &SegalTheme) {
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-xs">
                {
                    segal_cpui::view!(ui, theme, {
                        <text class="text-description">{tr!(studio::STARTUP_STATUS)}</text>
                    });
                    // Nothing is said of the steps before the core's first report.
                    if let Some(step) = cx.startup_step {
                        ui.text(tr!(studio::STARTUP_STEP, step = step, total = STARTUP_STEPS))
                            .text_size(theme.typography.description)
                            .text_color(theme.palette.secondary_text);
                        let fraction = f64::from(step) / f64::from(STARTUP_STEPS);
                        progress(ui, theme, ReadoutTone::Info, &tr!(studio::STARTUP_LABEL).to_string(), Some(fraction));
                    }
                }
            </col>
        });
    }

    fn talk_controls(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &Snapshot, actions: &mut Vec<PanelAction>) {
        use astarot_i18n::keys::talk_ai as words;
        let theme = cx.theme;
        let proxy = view.mode == Some(Mode::Proxy);
        for line in crate::settings::talk_ai::lines(view) {
            segal_cpui::view!(ui, theme, {
                <text class="text-description">{line}</text>
            });
        }
        if let Some(reason) = crate::settings::talk_ai::control_error(view) {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={&reason} />
            });
        }
        if !cx.ready {
            return;
        }
        segal_cpui::view!(ui, theme, {
            <row class="w-full flex-wrap gap-xs">
                {
                    for (action, label) in [
                        (TalkAction::Stop, if proxy { words::proxy::STOP } else { words::STOP }),
                        (TalkAction::Interrupt, if proxy { words::proxy::STOP_ANSWER } else { words::INTERRUPT }),
                        (TalkAction::EndTurn, words::END_TURN),
                        (TalkAction::Resume, astarot_i18n::keys::config_page::hotkeys::talk_ai_resume::LABEL),
                    ] {
                        if view.allows(action) {
                            let button = ui.key(action, |ui| ui.button(label.to_string()).small().outline().response());
                            self.stops.add(&button);
                            if button.clicked() {
                                actions.push(PanelAction::Talk(action, view.generation));
                            }
                        }
                    }
                }
            </row>
        });
    }

    /// What was refused and the way to the page that resolves it.
    fn refusal(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, refusal: &PanelRefusal, actions: &mut Vec<PanelAction>) {
        let Some(page) = refusal.page else {
            return status_readout(ui, theme, ReadoutTone::Failed, &refusal.words);
        };
        let open = told_with_link(ui, theme, ReadoutTone::Failed, &refusal.words, &open_page(page));
        self.stops.add(&open);
        if open.clicked() {
            actions.push(PanelAction::OpenSettingsPage(page));
        }
    }

    /// The message box: the notice when the text is longer than VRChat's chatbox shows, the
    /// field, and the send button.
    fn message_box(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, draft: &mut String, actions: &mut Vec<PanelAction>) {
        let Some(message) = cx.message else {
            self.message_focused = false;
            return;
        };
        let theme = cx.theme;
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-xs">
                {
                    if !self.destinations.is_empty() {
                        let hint = format!("{}\n{}", self.destinations, astarot_i18n::keys::message_outputs::REMOVE);
                        let targets = ui.button(&self.destinations).small().ghost().w_fill()
                            .aria_label(&self.destinations).aria_description(&astarot_i18n::keys::message_outputs::REMOVE.to_string()).response();
                        segal_cpui::tooltip(ui, theme, &targets, &hint);
                        self.stops.add(&targets);
                        if targets.clicked() { self.details = !self.details; }
                        if self.details {
                            ui.text(astarot_i18n::keys::message_outputs::REMOVE.to_string()).w_fill().text_size(theme.typography.description);
                        }
                    }
                    if let Some(reason) = &self.recovery {
                        status_readout(ui, theme, ReadoutTone::Warning, reason);
                        if cx.ready {
                            let resume = ui.button(astarot_i18n::keys::message_outputs::RESUME.to_string()).small().outline().response();
                            self.stops.add(&resume);
                            if resume.clicked() { actions.push(PanelAction::ResumeDraft); }
                        }
                    }
                    if self.overflow {
                        status_readout(ui, theme, ReadoutTone::Warning, &astarot_i18n::keys::message_outputs::OVERFLOW.to_string());
                    }
                    if self.previous.is_some() || self.held_count > 0 {
                        use astarot_i18n::keys::message_outputs as words;
                        let locked = !draft.is_empty() || message.sending || !cx.ready;
                        ui.row().w_fill().gap(theme.spacing.small).children(|ui| {
                            if let Some((_, text, targets)) = &self.previous {
                                let hint = if locked { words::CLEAR_FIRST.to_string() } else { format!("{} · {targets}", words::PREVIOUS) };
                                let edit = ui.button(words::CORRECT.to_string()).small().outline()
                                    .disabled(locked).aria_description(&hint).response();
                                segal_cpui::tooltip(ui, theme, &edit, &hint);
                                if !locked { self.stops.add(&edit); }
                                if edit.clicked() && !locked {
                                    *draft = format!("{}{text}", words::CORRECTION);
                                    self.correction_targets = Some(targets.clone());
                                }
                            }
                            if self.held_count > 0 {
                                let name = format!("{} ({})", words::HELD, self.held_count);
                                let open = ui.button(&name).small().outline().disabled(locked).response();
                                if locked {
                                    segal_cpui::tooltip(ui, theme, &open, words::CLEAR_FIRST.to_string());
                                }
                                if !locked { self.stops.add(&open); }
                                if open.clicked() && !locked { actions.push(PanelAction::OpenHeld); }
                            }
                        });
                        if draft.is_empty() {
                            self.correction_targets = None;
                        }
                        if let Some(targets) = &self.correction_targets {
                            ui.text(format!("{} · {targets}", words::PREVIOUS)).w_fill().text_size(theme.typography.description);
                        }
                    }
                    if is_too_long(draft) {
                        // Said above the box; it does not hold the send back.
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Warning} message={&tr!(studio::CHATBOX_TOO_LONG, max = CHATBOX_MAX_LENGTH).to_string()} />
                        });
                        ui.text(tr!(studio::CHATBOX_LENGTH, length = chatbox_length(draft), max = CHATBOX_MAX_LENGTH))
                            .text_size(theme.typography.description)
                            .text_color(theme.palette.secondary_text);
                    }
                    if message.waiting_for_logs {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&astarot_i18n::keys::cpui::LOG_FOLDER_PENDING.to_string()} />
                        });
                    } else if let Some(failure) = message.failure {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={failure} />
                        });
                    }
                    // The field keeps its identity, and with it the keyboard, when a notice comes or
                    // goes above it. A narrow panel puts the button under the field.
                    let (width, _) = ui.window_size();
                    let narrow = narrower_than(NARROW_WIDTH, width, theme);
                    ui.key("message-box", |ui| {
                    let line = if narrow { ui.column() } else { ui.row().items_center() };
                    line.w_fill().gap(theme.spacing.small).children(|ui| {
                        let field = ui
                            .text_input(draft)
                            .placeholder(tr!(studio::MESSAGE_PLACEHOLDER))
                            .when(message.sending, |field| field.read_only())
                            .w_fill()
                            .disabled(!cx.ready)
                            .aria_label(tr!(studio::MESSAGE_INPUT))
                            .response();
                        if cx.ready {
                            self.stops.add(&field);
                        }
                        if field.changed() {
                            actions.push(PanelAction::MessageEdited);
                        }
                        // Enter sends, unless the settings leave sending to the button. While a message
                        // is on its way, Enter sends no other.
                        let mut send = field.submitted() && message.rules.enter_sends;
                        // Leaving the window leaves the box too, although CPUI keeps the field's focus:
                        // the typing indicator must not stay while another app is used.
                        let focused = field.focused() && ui.window_focused();
                        if self.message_focused && !focused {
                            actions.push(PanelAction::MessageLeft);
                        }
                        self.message_focused = focused;
                        let preedit = !ui.input().preedit.is_empty();
                        let composing = std::mem::replace(&mut self.composing, preedit) || preedit;
                        let can_send = !composing && cx.ready && !message.waiting_for_logs && !message.sending && !draft.trim().is_empty();
                        if message.rules.show_button {
                            let button = ui.with_theme(crate::message_box::send_theme(ui.theme()), |ui| ui
                                .button(tr!(astarot_i18n::keys::quick_chat::SEND))
                                .primary()
                                .aria_label(tr!(studio::SEND_MESSAGE))
                                .when(narrow, |button| button.w_fill())
                                .disabled(!can_send || self.recovery.is_some())
                                .response());
                            if can_send {
                                self.stops.add(&button);
                            }
                            send |= button.clicked();
                        }
                        if send && can_send && self.recovery.is_none() {
                            actions.push(PanelAction::SendMessage);
                        }
                    });
                    });
                }
            </col>
        });
    }

    /// The saved phrases, each a button that sends it: its slot's number and its words. Its name
    /// says what a press does, with the whole label, and whether its audio plays.
    fn phrases(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        if cx.phrases.is_empty() {
            return;
        }
        let theme = cx.theme;
        ui.key("panel-phrases", |ui| {
            let heading = companion::SAVED_PHRASES.to_string();
            group(ui, segal_cpui::style!(theme, "w-full gap-xs"), &heading, |ui| {
                segal_cpui::view!(ui, theme, {
                    <text class="text-description text-secondary">{&heading}</text>
                });
                card(ui, theme, |ui| {
                    for phrase in cx.phrases {
                        let number = crate::saved_phrases_page::slot_number(phrase.slot).unwrap_or(0);
                        let name = if phrase.draft {
                            tr!(companion::SAVED_PHRASE_DRAFT, number = number, text = phrase.label.as_str())
                        } else if phrase.audio {
                            tr!(companion::SAVED_PHRASE_SEND_AUDIO, number = number, text = phrase.label.as_str())
                        } else {
                            tr!(companion::SAVED_PHRASE_SEND, number = number, text = phrase.label.as_str())
                        }
                        .to_string();
                        // Keyed by its slot: a slot that comes or goes before it does not move the
                        // keyboard to another phrase.
                        ui.key(phrase.slot, |ui| {
                            let enabled = cx.ready && self.recovery.is_none() && !phrase.waiting_for_logs;
                            let button = button_row(ui, theme, &number.to_string(), &phrase.label, &name, enabled);
                            if enabled {
                                self.stops.add(&button);
                            }
                            if button.clicked() && enabled {
                                actions.push(PanelAction::SendPhrase(phrase.slot));
                            }
                        });
                    }
                });
            });
        });
    }

    /// Safe actions declared by active resident plugin nodes in the applied workflow (ADR-034).
    fn plugin_actions(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        if cx.plugin_actions.is_empty() {
            return;
        }
        let theme = cx.theme;
        ui.key("panel-plugin-actions", |ui| {
            let heading = companion::PLUGIN_ACTIONS.to_string();
            group(ui, segal_cpui::style!(theme, "w-full gap-xs"), &heading, |ui| {
                segal_cpui::view!(ui, theme, {
                    <text class="text-description text-secondary">{&heading}</text>
                });
                card(ui, theme, |ui| {
                    for (idx, act) in cx.plugin_actions.iter().enumerate() {
                        ui.key(("plugin-action", &act.node_id, &act.action_id), |ui| {
                            let enabled = cx.ready;
                            let desc = act.description.trim();
                            let aria = if desc.is_empty() {
                                act.label.clone()
                            } else {
                                format!("{} — {desc}", act.label)
                            };
                            let badge = (idx + 1).to_string();
                            let button = button_row(ui, theme, &badge, &act.label, &aria, enabled);
                            if !desc.is_empty() {
                                segal_cpui::tooltip(ui, theme, &button, desc);
                            }
                            if enabled {
                                self.stops.add(&button);
                            }
                            if button.clicked() && enabled {
                                actions.push(PanelAction::TriggerPluginAction {
                                    node_id: act.node_id.clone(),
                                    action_id: act.action_id.clone(),
                                });
                            }
                        });
                    }
                });
            });
        });
    }

    fn footer(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, margin: f32, actions: &mut Vec<PanelAction>) {
        let buttons = [
            (companion::OPEN_SETTINGS, PanelAction::OpenSettings),
            (companion::CLOSE, PanelAction::Close),
            (companion::QUIT, PanelAction::Quit),
        ];
        // Words with no frame: they start and end in line with what stands over them, so their
        // own margins reach past it.
        let past = (ui.theme().spacing * 1.25).min(margin);
        ui.flow().w_fill().mx(-past).justify_between().children(|ui| {
            for (name, action) in buttons {
                if action == PanelAction::Quit
                    && let Some(armed) = cx.armed_confirm.as_ref().filter(|armed| armed.kind == crate::settings::stop_question::ArmedKind::Quit)
                {
                    let button = crate::confirm::armed_button(
                        ui,
                        cx.theme,
                        &astarot_i18n::keys::cpui::safeguard::CONFIRM_QUIT.to_string(),
                        Some(&armed.detail),
                        armed.remaining,
                        true,
                    );
                    if armed.focus {
                        ui.focus(&button);
                    }
                    self.stops.add(&button);
                    if button.clicked() && armed.confirmable {
                        actions.push(PanelAction::ConfirmQuit);
                    }
                    continue;
                }
                let button = ui.button(name.to_string()).small().ghost().response();
                self.stops.add(&button);
                if button.clicked() {
                    actions.push(action);
                }
            }
        });
    }
}

/// The room beside everything on the panel.
fn panel_margin(ui: &Ui<'_>, theme: &SegalTheme) -> f32 {
    if narrower_than(NARROW_WIDTH, ui.window_size().0, theme) { theme.spacing.small } else { theme.spacing.medium }
}

/// Whether the panel, `width` logical px wide, is narrower than `limit` at its UI scaling.
fn narrower_than(limit: f32, width: f32, theme: &SegalTheme) -> bool {
    width < limit * theme.ui_scaling_percent as f32 / 100.0
}
