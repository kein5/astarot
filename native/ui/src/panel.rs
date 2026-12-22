//! The control panel: the small everyday screen beside the tray icon.
//!
//! Stop speech and Mute stay at the top ([`crate::voice_controls`]). An open Talk AI
//! conversation has its own controls below them. Then come the six
//! feature switches ([`crate::feature_switches`]): each shows the state the core reports, says
//! what it is doing, and, pressed while something it needs is missing, says why it cannot turn
//! on and where to set it up. At its foot, a row that opens the settings, closes the panel or
//! quits the app.
//!
//! The panel is a screen and nothing else: it is drawn from the state it is given and says
//! what was pressed ([`PanelAction`]). The window that hosts it carries the presses out, so the
//! panel is the same in a window of its own, in a test, and wherever else it is put.

use astarot_i18n::keys::config_page::others::vrc_mic_mute_sync as mute_sync_text;
use astarot_i18n::keys::cpui::settings::voice_route as route_text;
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::vr_panel::language as preset_text;
use astarot_i18n::keys::{companion, main_page, studio, voice_ui};
use astarot_i18n::tr;
mod plans;
mod rows;
pub(crate) use rows::{menu_field, menu_field_width};
use rows::{RowWords, button_row, card, card_body, field_group, fold_row, switch_row};
use astarot_platform::{PickKind, TalkAction};
use crate::core_link::talk_ai::{Mode, Snapshot};
use cpui::{FontWeight, Key, Rect, Response, Style, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, ToastPlacement, ToastTone, danger_theme, group, idle_danger_theme, place_toasts, progress, scaled_switch, status_readout, toast};

use crate::feature_switches::{Feature, SwitchView};
use crate::language_settings::LanguageView;
use crate::node_graph::catalog::{ConsentAction, PendingConsent, display_kind_name, show_consent_dialog};
use crate::message_box::{CHATBOX_MAX_LENGTH, SendRules, chatbox_length, is_too_long};
use crate::notices::STARTUP_STEPS;
use astarot_core::controller::messages::plan::Project;
use crate::io_flow::{FileAction, Projects, FlowView, GpuView, LaneView};
use crate::quick_settings::QuickView;
use crate::settings_frame::PageId;
use crate::tab_stops::TabStops;
use crate::voice_controls::{STOPPED_FOR, StopPhase, VoiceState};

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

/// The narrowest panel, in logical px at 100% UI scaling, with Stop speech and Mute side by side.
/// Narrower, their words would run into each other.
const PAIRED_MIN_WIDTH: f32 = 240.0;

/// What was pressed on the panel, for its host to carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelAction {
    Files(FileAction),
    SaveProject(Box<Project>),
    ApplyProject(Box<Project>),
    StopAll,
    /// Stop speech. Sent only while a press would do something.
    StopSpeech,
    Talk(TalkAction, astarot_platform::TalkTarget),
    /// Mute, or unmute while muted.
    ToggleMute,
    /// A feature switch was pressed: on, off, or, while it is blocked, to say why.
    Toggle(Feature),
    /// Open the settings on a page: where a blocked switch is set up.
    OpenSettingsPage(PageId),
    /// Open the node graph canvas in the main window.
    OpenRouteGraph,
    /// Choose a language preset, 0 to 2.
    SetPreset(usize),
    /// Choose your language, by its key.
    SetYourLanguage(String),
    /// Choose the language of a target, 0 to 2, by its key.
    SetTargetLanguage(usize, String),
    /// Add the next target language, or remove the last one.
    AddTarget,
    RemoveTarget,
    /// Exchange your language with the first target.
    SwapLanguages,
    /// Choose the translator of the preset in use, by its id.
    SetTranslator(String),
    /// Turn VRC mic mute sync on or off.
    ToggleMuteSync,
    /// Turn the caption overlay on or off.
    ToggleCaptionOverlay,
    /// Keep the app's windows above the others, or stop keeping them there.
    ToggleForeground,
    /// Send what is typed in the message box: Enter or the send button.
    SendMessage,
    /// The message box's text was edited.
    MessageEdited,
    /// Send a saved phrase, by its slot.
    SendPhrase(&'static str),
    /// The keyboard left the message box.
    MessageLeft,
    OpenSettings,
    /// Close the panel only: the app goes on.
    Close,
    /// End the app, as the tray menu's Quit does.
    Quit,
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
    /// What the core refused of the last press of a switch, in words.
    pub switch_refusal: Option<&'a str>,
    /// The settings page that resolves `switch_refusal`, when one applies.
    pub switch_refusal_page: Option<PageId>,
    /// The message box; none where the host has no core to send through.
    pub message: Option<MessageView<'a>>,
    /// The language settings; none until the core's choices are in.
    pub languages: Option<&'a LanguageView>,
    /// Why the last change of a language setting was refused, in words.
    pub language_refusal: Option<&'a str>,
    /// The quick settings; none where the host has no core to ask.
    pub quick: Option<QuickView>,
    /// Why the last change of a quick setting was refused, in words.
    pub quick_refusal: Option<&'a str>,
    /// Where the voice and the chat go and how long the latest took; none where the host has
    /// no core to read them from.
    pub flow: Option<&'a FlowView>,
    /// The saved phrases with words or audio, while their feature is on.
    pub phrases: &'a [PhraseButton],
}

/// A saved phrase's button on the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhraseButton {
    pub waiting_for_logs: bool,
    pub slot: &'static str,
    /// Its words, on one line and cut ([`crate::saved_phrases_page::label_of`]).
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
    /// The panel's controls, so that Tab goes through them also where they scroll.
    stops: TabStops,
    /// The stop last announced ([`VoiceState::stops`]).
    stop_announced: Option<u64>,
    /// Whether the message box had the keyboard in the last frame.
    message_focused: bool,
    /// Whether the quick settings are open.
    quick_open: bool,
    /// Whether the language settings are open.
    languages_open: bool,
    /// Whether the inputs and outputs are open.
    flow_open: bool,
    picker: plans::PlanPicker,
    setup_open: bool,
    reveal_preview: bool,
    folder: String,
    import_path: String,
    share_path: String,
    editing: Option<Project>,
    pending_consent: Option<PendingConsent>,
    project_source: Option<Project>,
}

impl Default for ControlPanel {
    fn default() -> Self {
        Self::new()
    }
}

const DISCARD: &str = "discard-plan";

impl ControlPanel {
    pub fn new() -> Self {
        // Every control of the panel is a stop: Tab goes round among them.
        Self {
            stops: TabStops::new().closed(),
            stop_announced: None,
            message_focused: false,
            quick_open: false,
            languages_open: false,
            flow_open: false,
            picker: plans::PlanPicker::default(),
            setup_open: false,
            reveal_preview: false,
            folder: String::new(),
            import_path: String::new(),
            share_path: String::new(),
            editing: None,
            pending_consent: None,
            project_source: None,
        }
    }

    /// Draws the panel and returns what was pressed in this frame.
    /// `draft` is the message box's text, which the box edits in place.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, draft: &mut String) -> Vec<PanelAction> {
        let theme = cx.theme;
        let mut actions = Vec::new();
        let consent_open = self.pending_consent.is_some();
        let box_had_keyboard = self.message_focused;
        let confirming = ui.is_dialog_open(DISCARD);
        self.stops.begin();
        // A panel high enough keeps the stop, the mute and the foot in place while the switches
        // scroll between them. A lower one scrolls as a whole, so that no part of it is left
        // with no room at all.
        let (_, height) = ui.window_size();
        let scale = theme.ui_scaling_percent as f32 / 100.0;
        let whole = !consent_open && height < PINNED_MIN_HEIGHT * scale;
        // The scroll bar's room is a part of the margin on its side.
        let margin = if narrower_than(NARROW_WIDTH, ui.window_size().0, theme) { theme.spacing.small } else { theme.spacing.medium };
        let gutter = SCROLLBAR_GUTTER.min(margin);
        let end = if whole { margin - gutter } else { margin };
        let outer = if whole { ui.scroll().scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter() } else { ui.column() };
        let mut top_bars_height = 0.0f32;
        let mut inner = None;
        let gap = theme.spacing.small + theme.spacing.xsmall;
        let (_, area) = outer.fill().p(margin).pr(end).gap(gap).bg(theme.palette.canvas).children_with_response(|ui| {
            self.header(ui, cx);
            self.startup(ui, cx);
            let (_, voice_resp) = ui.column().w_fill().gap(theme.spacing.small).children_with_response(|ui| {
                self.voice_actions(ui, cx, &mut actions);
                if let Some(view) = cx.flow.and_then(|v| v.projects.as_ref()) {
                    if let Some(run) = view.saving {
                        ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                            ui.text(tr!(flow_text::FILE_LIVE)).w_fill().text_color(theme.palette.state_active);
                            let stop = ui.key(("stop-files", run), |ui| ui.button(tr!(flow_text::FILE_STOP)).small().outline().response());
                            self.stops.add(&stop);
                            if stop.clicked() { actions.push(PanelAction::Files(FileAction::Stop(run))); }
                        });
                    }
                    ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                        let name = view.active.as_ref().map_or_else(|| flow_text::PROJECT_DEFAULT.to_string(), |p| p.name.clone());
                        let (label, focusable) = segal_cpui::compact_text::identifier_label_with_focus(ui, "active-project", &tr!(flow_text::ACTIVE_PROJECT, name = name).to_string(), cpui::Font::ui(ui.theme().font_size),theme.palette.text);
                        if focusable { self.stops.add(&label); }
                        let active = view.recording || view.saving.is_some() || cx.voice.stop_offered()
                            || cx.switches.iter().any(|s| s.on || s.pending)
                            || cx.talk.as_ref().is_some_and(crate::settings::talk_ai::visible);
                        let stop = ui.key("stop-all", |ui| {
                            let button = ui.button(tr!(flow_text::STOP_ALL)).small().outline().disabled(!active);
                            if active { button.response() } else { button.tooltip(astarot_i18n::keys::cpui::settings::translation::IDLE).response() }
                        });
                        if active { self.stops.add(&stop); }
                        if active && stop.clicked() { actions.push(PanelAction::StopAll); }
                    });
                    if view.recording { ui.text(tr!(flow_text::RECORDING_NOW)).w_fill(); }
                    if view.incomplete {
                        ui.text(flow_text::FILE_INCOMPLETE).w_fill().text_color(theme.palette.state_warning);
                    }
                    if let Some(line) = view.file_updates.first() { ui.text(line).w_fill(); }
                }
            });
            let voice_rect = voice_resp.rect();
            if voice_rect.h > 0.0 {
                top_bars_height = voice_rect.y + voice_rect.h;
            }
            // Keep Stop and Mute available, but don't let the draft change under the prompt.
            if let Some(mut pending) = self.pending_consent.take() {
                if !ui.take_key(Key::Escape) && actions.is_empty()
                    && cx.flow.and_then(|v| v.projects.as_ref()).is_some_and(|p| !p.busy)
                    && let Some(item) = &mut self.editing
                {
                    match show_consent_dialog(ui, theme, &mut pending) {
                        None => self.pending_consent = Some(pending),
                        Some(ConsentAction::Approved { node_id }) if node_id == pending.node_id => {
                            let mut candidate = item.clone();
                            candidate.sync_graph();
                            if pending.approve(&mut candidate).is_ok() {
                                *item = candidate;
                            } else {
                                toast(ui, ToastTone::Warning, tr!(astarot_i18n::keys::node_graph::stage2::TOAST_UPSTREAM_UNAVAILABLE));
                            }
                        }
                        _ => {}
                    }
                }
                return;
            }
            // The saved phrases scroll with the switches, so that the message box and the foot
            // stay in reach however many there are.
            if whole {
                self.switches(ui, cx, &mut actions);
                self.phrases(ui, cx, &mut actions);
            } else {
                let (_, switches) = ui.scroll().scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter().fill().mr(-gutter).children_with_response(|ui| {
                    ui.column().w_fill().gap(gap).children(|ui| {
                        self.switches(ui, cx, &mut actions);
                        self.phrases(ui, cx, &mut actions);
                    });
                });
                inner = Some(switches);
            }
            self.message_box(ui, cx, draft, &mut actions);
            self.footer(ui, margin, &mut actions);
        });
        self.picker.pump(ui, &mut self.folder, &mut self.import_path, &mut self.share_path);
        place_toasts(ui, theme, ToastPlacement::Conversation, 0.0, top_bars_height);
        if consent_open { return actions; }
        // Tab goes through every control, also the ones scrolled out of view.
        self.stops.end_in(ui, inner.as_ref().unwrap_or(&area));
        // Keep the question outside the scrolling editor and its tab order.
        if ui.is_dialog_open(DISCARD) {
            if let Some(projects) = cx.flow.and_then(|view| view.projects.as_ref())
                && let Some(item) = &self.editing
                && !projects.busy && !projects.saved.contains(item) && item != &projects.default
            {
                if crate::confirm::ask(ui, theme, DISCARD, &astarot_i18n::keys::cpui::safeguard::DISCARD.to_string(), None, &flow_text::DISCARD.to_string()) {
                    self.editing = projects.saved.iter().find(|p| p.id == item.id).cloned();
                    self.project_source = None;
                }
            } else {
                ui.close_dialog(DISCARD);
            }
        }
        // Escape closes the panel, as in the shipping app. In the message box it is the
        // field's own key: CPUI takes the keyboard out of the field on it, and the box had it
        // in the frame before.
        if !confirming && ui.key_pressed(Key::Escape) && !self.message_focused && !box_had_keyboard {
            actions.push(PanelAction::Close);
        }
        actions
    }

    fn header(&self, ui: &mut Ui<'_>, cx: &PanelContext<'_>) {
        let theme = cx.theme;
        // The state goes under the name where the two do not fit side by side.
        ui.flow().w_fill().gap(theme.spacing.small).items_center().justify_between().children(|ui| {
            // i18n-exempt: the app's name
            ui.heading(PANEL_NAME).text_size(theme.typography.subheading).font_weight(FontWeight::SEMIBOLD);
            // The panel's state: starting, how many of the switches are on, or all off.
            let on = cx.switches.iter().filter(|switch| switch.on).count();
            let state = if cx.ended {
                // Not "starting": a core that ended does not come back in this run.
                main_page::BACKEND_DISCONNECTED.to_string()
            } else if !cx.ready {
                companion::STATE_STARTING.to_string()
            } else if on > 0 {
                tr!(companion::STATE_ACTIVE, count = on).to_string()
            } else if cx.switches.is_empty() || cx.talk.as_ref().is_some_and(crate::settings::talk_ai::visible) {
                // The switches do not include Talk AI. Its own controls show what is being sent.
                String::new()
            } else {
                companion::STATE_IDLE.to_string()
            };
            if !state.is_empty() {
                ui.text(state).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
            }
        });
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
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            ui.text(tr!(studio::STARTUP_STATUS)).text_size(theme.typography.description);
            // Nothing is said of the steps before the core's first report.
            if let Some(step) = cx.startup_step {
                ui.text(tr!(studio::STARTUP_STEP, step = step, total = STARTUP_STEPS))
                    .text_size(theme.typography.description)
                    .text_color(theme.palette.secondary_text);
                let fraction = f64::from(step) / f64::from(STARTUP_STEPS);
                progress(ui, theme, ReadoutTone::Info, &tr!(studio::STARTUP_LABEL).to_string(), Some(fraction));
            }
        });
    }

    /// Stop speech and Mute, side by side, as one group under the shipping app's name for it.
    fn voice_actions(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let voice = cx.voice;
        let group_name = voice_ui::STOP_ACTIONS.to_string();
        // Half the panel's width each, as in the shipping app's panel.
        let columns = if narrower_than(PAIRED_MIN_WIDTH, ui.window_size().0, theme) { 1 } else { 2 };
        let style = Style::grid_cols(columns).gap(theme.spacing.small);
        group(ui, style, &group_name, |ui| {
            // Stop speech keeps its place while there is nothing to stop: it stays in the Tab
            // order, a press then does nothing, and its tooltip says when it can be pressed.
            // CPUI's tooltips open on the pointer and on the keyboard's focus alike.
            let can_stop = cx.ready && voice.can_stop();
            let stop_scope = voice.stop_scope().to_string();
            // With nothing to stop, assistive technology reads when it can be pressed after its
            // name: CPUI has no way to say "unavailable" of a control that keeps the focus.
            let idle = !voice.stop_offered();
            // It is the danger button: red words on no fill (`DESIGN.md` "Components"). While a
            // press would do nothing, with nothing to stop or while a stop is answered, it is
            // drawn at half strength and still takes the keyboard, as the shipping app's panel
            // draws it.
            let scoped = if can_stop { danger_theme(&ui.theme(), theme) } else { idle_danger_theme(&ui.theme(), theme) };
            let stop = ui.with_theme(scoped, |ui| {
                ui.button(voice.stop_words())
                    .small()
                    .w_fill()
                    .outline()
                    .aria_label(voice.stop_name())
                    .when(idle, |button| button.aria_value(&stop_scope))
                    .tooltip(&stop_scope)
                    .response()
            });
            self.stops.add(&stop);
            if stop.clicked() && can_stop {
                actions.push(PanelAction::StopSpeech);
            }

            // Mute shows the mute the core reports and keeps no state of its own.
            let name = voice_ui::MUTE_ROW.to_string();
            let mute_scope = voice.mute_scope().to_string();
            let mut pressed = voice.muted();
            let words = if voice.muted() { voice_ui::TOPBAR_MUTED } else { voice_ui::MUTE_SHORT };
            let mut colors = ui.theme();
            if pressed {
                colors.foreground = theme.palette.state_warning;
                colors.secondary = theme.palette.surface;
            }
            let mute = ui.with_theme(colors, |ui| ui
                .toggle(&mut pressed, words)
                .small()
                .outline()
                .self_stretch()
                .disabled(!cx.ready || voice.resume_blocked())
                .aria_label(&name)
                .tooltip(&mute_scope)
                .response());
            if cx.ready && !voice.resume_blocked() {
                self.stops.add(&mute);
            }
            if mute.changed() {
                actions.push(PanelAction::ToggleMute);
            }
        });
        if voice.speech_active() {
            ui.text(voice_ui::SPEECH_ACTIVE).w_fill();
        }
        // Said once when the core has stopped the speech, as a notice that assistive technology
        // announces while the keyboard stays on the button.
        let stopped = voice.stop_phase() == StopPhase::Stopped;
        // Each stop is said once: a second stop answered before a frame showed the first one over
        // is another stop, and is said too.
        if stopped && self.stop_announced != Some(voice.stops()) {
            self.stop_announced = Some(voice.stops());
            // A notice of its own for each stop: a stop answered while the last one's notice
            // still shows is announced too, where the same notice would only be kept.
            toast(ui, ToastTone::Info, tr!(voice_ui::TOPBAR_STOPPED_ANNOUNCE)).key(("voice-stop", voice.stops())).duration(STOPPED_FOR);
        }
        if let Some(refusal) = voice.refusal() {
            status_readout(ui, theme, ReadoutTone::Failed, &refusal.words());
        }
    }

    fn talk_controls(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &Snapshot, actions: &mut Vec<PanelAction>) {
        use astarot_i18n::keys::talk_ai as words;
        let theme = cx.theme;
        let proxy = view.mode == Some(Mode::Proxy);
        for line in crate::settings::talk_ai::lines(view) {
            ui.text(line).text_size(theme.typography.description);
        }
        if let Some(reason) = crate::settings::talk_ai::control_error(view) {
            status_readout(ui, theme, ReadoutTone::Failed, &reason);
        }
        if !cx.ready {
            return;
        }
        ui.row().w_fill().flex_wrap().gap(theme.spacing.xsmall).children(|ui| {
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
        });
    }

    /// The feature switches, one row each on a card: the name and what it is doing on the left,
    /// the switch on the right. Then a card of what opens: the languages, the quick settings, and
    /// the inputs and outputs.
    fn switches(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
            if let Some(view) = cx.talk.as_ref().filter(|v| crate::settings::talk_ai::visible(v)) {
                ui.key(("talk", view.generation), |ui| {
                    card(ui, theme, |ui| card_body(ui, theme, theme.spacing.small, |ui| self.talk_controls(ui, cx, view, actions)));
                });
            }
            if !cx.switches.is_empty() {
                card(ui, theme, |ui| {
                    for switch in cx.switches {
                        // Each row by its feature: a reason that opens or closes under one switch
                        // leaves the identity of the others, and the keyboard on the switch it was on.
                        ui.key(("switch", switch.feature.id()), |ui| self.switch_row(ui, cx, switch, actions));
                    }
                });
            }
            if let Some(refusal) = cx.switch_refusal {
                status_readout(ui, theme, ReadoutTone::Failed, refusal);
                if let Some(page) = cx.switch_refusal_page {
                    let open = tr!(main_page::feature_settings::OPEN_PAGE, page = page.label().to_string()).to_string();
                    let open = ui.button(open).small().outline().response();
                    self.stops.add(&open);
                    if open.clicked() {
                        actions.push(PanelAction::OpenSettingsPage(page));
                    }
                }
            }
            if cx.languages.is_some() || cx.quick.is_some() || cx.flow.is_some() {
                card(ui, theme, |ui| {
                    self.language_settings(ui, cx, actions);
                    self.quick_settings(ui, cx, actions);
                    self.io_flow(ui, cx, actions);
                });
            }
        });
    }

    /// Whether the inputs and outputs are open: their host reads them from the core only then.
    pub fn is_flow_open(&self) -> bool {
        self.flow_open
    }

    pub(crate) fn saved_project(&mut self, project: Project) {
        self.project_source = None;
        self.pending_consent = None;
        self.editing = Some(project);
    }

    fn project_editor(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, view: &Projects, actions: &mut Vec<PanelAction>) {
        use flow_text as words;
        let default = words::PROJECT_DEFAULT.to_string();
        let name = |p: &Project| {
            if p.name.is_empty() {
                default.clone()
            } else if p.id != 0 && view.saved.iter().any(|other| other.id != p.id && other.name == p.name) {
                format!("{} · {}", p.name, p.id)
            } else { p.name.clone() }
        };
        let routes = plans::ROUTES;
        let mut copy = self.editing.is_some();
        let mut item = self.editing.clone().unwrap_or_else(|| view.default.clone());
        let saved = |p: &Project| p == &view.default || view.saved.contains(p);
        let button = |ui: &mut Ui<'_>, stops: &mut TabStops, label: String, enabled: bool| {
            let response = ui.button(&label).small().outline().self_stretch().disabled(!enabled).response();
            if enabled { stops.add(&response); }
            response.clicked()
        };
        let destination = |ui: &mut Ui<'_>, stops: &mut TabStops, action: FileAction, label: String, ready: bool| {
            if let Some((_, path, id)) = view.prepared.as_ref().filter(|(pending, ..)| pending == &action) {
                ui.text(tr!(words::FILE_DESTINATION, path = path.clone())).w_fill();
                if ui.key(("confirm-folder", *id), |ui| button(ui, stops, label, ready)) {
                    return Some(FileAction::Confirm(*id));
                }
                if button(ui, stops, words::FILE_CANCEL.to_string(), ready) {
                    return Some(FileAction::CancelDestination);
                }
            } else if button(ui, stops, words::FILE_CHECK.to_string(), ready) {
                return Some(action);
            }
            None
        };
        let unlocked = !view.busy;
        if saved(&item) || !item.unresolved.is_empty() {
            for p in std::iter::once(&view.default).chain(&view.saved) {
                let mut chosen = *p == item;
                let field = ui.key(("plan", p.id), |ui| ui.toggle(&mut chosen, name(p)).small().outline().self_stretch().disabled(!unlocked).response());
                if unlocked { self.stops.add(&field); }
                if field.changed() && chosen {
                    copy = p.id != 0;
                    item = p.clone();
                    self.project_source = None;
                }
            }
        }
        ui.text(tr!(words::EDIT_PROJECT, name = name(&item))).w_fill();
        if !item.unresolved.is_empty() {
            for kind in &item.unresolved { ui.text(tr!(words::UNRESOLVED, name = kind)).w_fill(); }
            self.editing = Some(item);
            return;
        }
        if !copy { ui.text(words::DUPLICATE_HINT).w_fill(); }
        if saved(&item) && button(ui, &mut self.stops, words::DUPLICATE.to_string(), unlocked) {
            self.project_source = (item.id == 0).then(|| item.clone());
            copy = true;
            item = item.duplicate(tr!(words::COPY_NAME, name = name(&item)).to_string());
        }
        if copy {
            ui.text(words::PLAN_NAME).w_fill();
            let field = ui.text_input(&mut item.name).w_fill().aria_label(tr!(words::PLAN_NAME))
                .placeholder(tr!(words::PLAN_NAME)).disabled(!unlocked).response();
            if unlocked { self.stops.add(&field); }
            if let Some(source) = self.project_source.as_ref().filter(|p| **p != view.default) {
                ui.text(tr!(words::SOURCE_CHANGED)).w_fill();
                for tab in source.changed_presets(&view.default) {
                    ui.text(tr!(preset_text::PRESET_NUMBER, n = tab)).w_fill();
                }
                for (id, label) in routes {
                    if source.routes.get(id) != view.default.routes.get(id) {
                        ui.text(label.to_string()).w_fill();
                    }
                }
            }
            ui.text(words::LANGUAGE_PRESET).w_fill();
            ui.row().w_fill().gap(theme.spacing.small).children(|ui| {
                for tab in astarot_core::config::TABS {
                    let mut current = item.tab == tab;
                    let field = ui.toggle(&mut current, tab).small().outline()
                        .aria_label(tr!(preset_text::PRESET_NUMBER, n = tab)).disabled(!unlocked).response();
                    if unlocked { self.stops.add(&field); }
                    if field.changed() && current { item.tab = tab.into(); }
                }
            });
            if item.has_node_presets() { ui.text(words::NODE_PRESETS_STAY).w_fill(); }
        }
        ui.text(item.languages()).w_fill();
        ui.text(tr!(words::PLAN_IMPACT)).w_fill();
        if !item.provider_matches(&view.default) || view.active.as_ref().is_some_and(|p| !p.provider_matches(&view.default)) { ui.text(tr!(words::PROVIDER_CHANGED)).w_fill(); }
        for (id, label) in routes {
            let mut on = item.routes.get(id).on;
            let route = label.to_string();
            ui.key(("edge", id), |ui| {
                plans::plan_switch(ui, theme, &mut self.stops, &mut on, &route, &route, copy && unlocked);
                if on && item.needs_chatbox_consent(id) {
                    self.pending_consent = Some(PendingConsent {
                        plugin: None,
                        route: Some(id),
                        node_id: "out.chatbox".into(),
                        node_kind: "core.chatbox".into(),
                        node_name: display_kind_name("core.chatbox"),
                        plan_name: name(&item),
                        checks: [false; 3],
                    });
                    on = false;
                }
                let Some(edge) = item.routes.get_mut(id) else { return };
                edge.on = on;
                let text = tr!(words::TRANSLATE_EDGE, route = route).to_string();
                plans::plan_switch(ui, theme, &mut self.stops, &mut edge.translate,
                    &words::WITH_TRANSLATION.to_string(), &text, copy && unlocked && edge.on);
            });
        }
        if copy {
            ui.text(words::FILE_OPTIONS).w_fill();
            for (index, source) in plans::SOURCES.into_iter().enumerate() {
                ui.text(source).w_fill().text_color(theme.palette.secondary_text);
                for (flag, label) in plans::FORMATS {
                    if index >= 2 && flag == astarot_core::controller::messages::plan::files::WAV { continue; }
                    let mut on = item.files[index] & flag != 0;
                    let accessible = tr!(words::FILE_LABEL, source = source.to_string(), format = label.to_string()).to_string();
                    ui.key(("file", index, flag), |ui| {
                        plans::plan_switch(ui, theme, &mut self.stops, &mut on, &label.to_string(), &accessible, unlocked);
                    });
                    if on { item.files[index] |= flag; } else { item.files[index] &= !flag; }
                }
                if source == words::FILE_CHAT {
                    ui.text(words::FILE_CHAT_SCOPE).w_fill();
                }
            }
        }
        if copy && !saved(&item) {
            ui.text(tr!(words::UNSAVED)).w_fill();
            if button(ui, &mut self.stops, words::SAVE_PLAN.to_string(), unlocked && !item.name.trim().is_empty() && ui.input().preedit.is_empty()) {
                actions.push(PanelAction::SaveProject(Box::new(item.clone())));
            }
            if button(ui, &mut self.stops, words::DISCARD.to_string(), unlocked) {
                ui.open_dialog(DISCARD);
            }
        } else {
            if item.has_files() && view.active.as_ref() == Some(&item) && view.saving.is_none() {
                let field = ui
                    .text_input(&mut self.folder)
                    .w_fill()
                    .aria_label(tr!(words::FILE_FOLDER))
                    .placeholder(tr!(words::FILE_FOLDER))
                    .response();
                self.stops.add(&field);
                self.picker.button(ui, &mut self.stops, PickKind::Folder, unlocked);
                let ready = unlocked && !self.folder.trim().is_empty() && ui.input().preedit.is_empty();
                let start = FileAction::Start(Box::new(item.clone()), self.folder.clone(), view.epoch);
                if let Some(action) = destination(ui, &mut self.stops, start, words::FILE_START.to_string(), ready) {
                    actions.push(PanelAction::Files(action));
                }
                if button(ui, &mut self.stops, words::FILE_RECOVER.to_string(), ready) {
                    actions.push(PanelAction::Files(FileAction::Recover(self.folder.clone())));
                }
            }
            ui.text(words::SHARE_PLAN).w_fill();
            let field = ui
                .text_input(&mut self.import_path)
                .w_fill()
                .aria_label(tr!(words::SHARE_PATH))
                .placeholder(tr!(words::SHARE_PATH))
                .response();
            self.stops.add(&field);
            self.picker.button(ui, &mut self.stops, PickKind::File, unlocked);
            let ready = unlocked && !self.import_path.trim().is_empty() && ui.input().preedit.is_empty();
            if button(ui, &mut self.stops, words::SHARE_IMPORT.to_string(), ready) {
                actions.push(PanelAction::Files(FileAction::Import(self.import_path.clone())));
            }
            if button(ui, &mut self.stops, words::SHARE_PREVIEW.to_string(), unlocked) {
                self.reveal_preview = true;
                actions.push(PanelAction::Files(FileAction::Preview(Box::new(item.clone()))));
            }
            if view.preview.as_ref().is_some_and(|(p, _)| p == &item) {
                plans::preview(ui, theme, &item, std::mem::take(&mut self.reveal_preview));
                ui.text(words::SHARE_EXPORT).w_fill();
                let field = ui.text_input(&mut self.share_path).w_fill()
                    .aria_label(tr!(words::SHARE_EXPORT)).placeholder(tr!(words::SHARE_PATH)).response();
                self.stops.add(&field);
                self.picker.button(ui, &mut self.stops, PickKind::Save, unlocked);
                let ready = unlocked && !self.share_path.trim().is_empty() && ui.input().preedit.is_empty();
                let export = FileAction::Export(self.share_path.clone());
                if let Some(action) = destination(ui, &mut self.stops, export, words::SHARE_EXPORT.to_string(), ready) {
                    actions.push(PanelAction::Files(action));
                }
            }
            for line in &view.forecast { ui.text(line).w_fill(); }
            if button(ui, &mut self.stops, words::APPLY_PLAN.to_string(), unlocked && item.provider_matches(&view.default) && view.active.as_ref().unwrap_or(&view.default) != &item) {
                actions.push(PanelAction::ApplyProject(Box::new(item.clone())));
            }
        }
        self.editing = copy.then_some(item);
    }

    /// The inputs and outputs, under a button that opens them: for each of the voice and the
    /// chat, the outputs in use and what they carry, the outputs not in use and why, and the
    /// times of the latest message; then the GPUs' memory. The editor uses the same routes.
    fn io_flow(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let Some(view) = cx.flow else { return };
        let theme = cx.theme;
        let name = flow_text::OPEN.to_string();
        let words = RowWords { name: &name, note: None, level: None };
        fold_row(ui, theme, &mut self.stops, words, &name, Some(&flow_text::OPEN_HINT.to_string()), &mut self.flow_open);
        if !self.flow_open {
            self.reveal_preview = false;
            return;
        }
        card_body(ui, theme, theme.spacing.small, |ui| self.flow_body(ui, cx, view, actions));
    }

    fn flow_body(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &FlowView, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let small = theme.typography.description;
        let quiet = theme.palette.secondary_text;
        if let Some(projects) = &view.projects {
            let open_graph = ui
                .button(tr!(astarot_i18n::keys::node_graph::OPEN_ROUTE_GRAPH))
                .small()
                .primary()
                .self_stretch()
                .response();
            self.stops.add(&open_graph);
            if open_graph.clicked() {
                actions.push(PanelAction::OpenRouteGraph);
            }
            if projects.notice == Some(flow_text::SHARE_FAILED) { self.reveal_preview = false; }
            for line in projects.file_updates.iter().skip(1) {
                status_readout(ui, theme, ReadoutTone::Info, line);
            }
            for line in &projects.problems {
                status_readout(ui, theme, ReadoutTone::Warning, line);
            }
            if !projects.warning_ids.is_empty() {
                let ack = ui.key(("file-warnings", &projects.warning_ids), |ui| {
                    ui.button(tr!(flow_text::FILE_ACK)).small().outline().self_stretch().response()
                });
                self.stops.add(&ack);
                if ack.clicked() {
                    actions.push(PanelAction::Files(FileAction::Acknowledge(projects.warning_ids.clone())));
                }
            }
            if let Some(note) = projects.notice.filter(|key| {
                !cx.switches.iter().any(|s| s.on) || !matches!(*key, flow_text::STOPPED | flow_text::APPLIED)
            }) {
                let tone = match note {
                    flow_text::STOP_FAILED | flow_text::SAVE_FAILED | flow_text::INVALID_PROJECT |
                    flow_text::FILE_ERROR | flow_text::SHARE_FAILED | flow_text::IMPORT_FAILED |
                    flow_text::RECOVERY_FAILED => ReadoutTone::Failed,
                    _ => ReadoutTone::Info,
                };
                status_readout(ui, theme, tone, &note.to_string());
                if note != flow_text::STOPPING {
                    let dismiss = ui.button(flow_text::DISMISS_NOTICE).small().outline().self_stretch().response();
                    self.stops.add(&dismiss);
                    if dismiss.clicked() { actions.push(PanelAction::Files(FileAction::DismissNotice)); }
                }
            }
            if !projects.setup.is_empty() || cx.switches.iter().any(|s| s.block.is_some()) {
                let name = flow_text::SETUP_DETAILS.to_string();
                // In line with the fields around it: a row has margins of its own.
                let margin = rows::row_margin(ui, theme);
                ui.column().w_fill().mx(-margin).children(|ui| {
                    fold_row(ui, theme, &mut self.stops, RowWords { name: &name, note: None, level: None }, &name, None, &mut self.setup_open);
                });
                if self.setup_open {
                    for line in &projects.setup { status_readout(ui, theme, ReadoutTone::Warning, line); }
                    if !projects.setup.is_empty() {
                        let open = tr!(main_page::feature_settings::OPEN_PAGE, page = PageId::Device.label().to_string()).to_string();
                        let open = ui.button(open).small().outline().response();
                        self.stops.add(&open);
                        if open.clicked() {
                            actions.push(PanelAction::OpenSettingsPage(PageId::Device));
                        }
                    }
                    for block in cx.switches.iter().filter_map(|switch| switch.block.as_ref()) {
                        status_readout(ui, theme, ReadoutTone::Warning, &block.words());
                    }
                }
            }
            self.project_editor(ui, theme, projects, actions);
        }
        ui.text(tr!(flow_text::HINT)).w_fill().text_size(small).text_color(quiet);
        if view.lanes.is_empty() {
            status_readout(ui, theme, ReadoutTone::Info, &flow_text::LOADING.to_string());
        }
        // More room between the inputs than inside one, so that each reads as one block.
        ui.column().w_fill().pt(theme.spacing.xsmall).pb(theme.spacing.small).gap(theme.spacing.medium).children(|ui| {
            for lane in &view.lanes {
                flow_lane(ui, theme, lane);
            }
            if let Some(round_trip) = &view.round_trip {
                ui.text(round_trip).w_fill().text_size(small).text_color(quiet);
            }
        });
        group(ui, Style::default().w_fill().gap(theme.spacing.xsmall), &flow_text::gpu::TITLE.to_string(), |ui| {
            ui.text(tr!(flow_text::gpu::TITLE)).text_size(theme.typography.body).font_weight(FontWeight::SEMIBOLD);
            match &view.gpu {
                GpuView::Words(words) => {
                    ui.text(words).w_fill().text_size(small).text_color(quiet);
                }
                GpuView::Rows(rows) => {
                    for gpu in rows {
                        let (label, focusable) = segal_cpui::compact_text::identifier_label_with_focus(ui, ("gpu",&gpu.name), &gpu.name, cpui::Font::ui(small),theme.palette.text);
                        if focusable { self.stops.add(&label); }
                        if let Some(share) = gpu.share {
                            level_meter(ui, theme, share);
                        }
                        ui.text(&gpu.app).w_fill().text_size(small);
                        for part in &gpu.parts {
                            ui.text(part).w_fill().text_size(small).text_color(quiet);
                        }
                        if let Some(whole) = &gpu.whole {
                            ui.text(whole).w_fill().text_size(small).text_color(quiet);
                        }
                    }
                }
            }
            ui.text(tr!(flow_text::gpu::NOTE)).w_fill().text_size(small).text_color(quiet);
        });
    }

    /// The language settings, under a button that names the pair in use and opens them: the
    /// presets, your language, the targets and the translator.
    fn language_settings(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let Some(view) = cx.languages else { return };
        let theme = cx.theme;
        let (from, to) = view.pair();
        let pair = tr!(main_page::LANGUAGE_PAIR, from = from, to = to).to_string();
        let name = format!("{} · {pair}", main_page::LANGUAGE_SETTINGS);
        let words = RowWords { name: &main_page::LANGUAGE_SETTINGS.to_string(), note: Some(&pair), level: None };
        fold_row(ui, theme, &mut self.stops, words, &name, None, &mut self.languages_open);
        if self.languages_open {
            card_body(ui, theme, theme.spacing.small + theme.spacing.xsmall, |ui| self.language_fields(ui, cx, view, actions));
        }
    }

    fn language_fields(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, view: &LanguageView, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        // One change at a time: while one waits for its answer, the controls take no other.
        let locked = !cx.ready || view.busy;
        let small = theme.typography.description;
        let quiet = theme.palette.secondary_text;
        ui.row().w_fill().gap(theme.spacing.xsmall).items_center().children(|ui| {
            ui.text(flow_text::LANGUAGE_PRESET).w_fill().text_size(small).text_color(quiet);
            for preset in 0..3 {
                let mut pressed = view.preset == preset;
                let said = tr!(preset_text::PRESET_NUMBER, n = preset + 1).to_string();
                // i18n-exempt: the preset's number
                let shown = (preset + 1).to_string();
                let response = ui.toggle(&mut pressed, shown).small().outline().disabled(locked).aria_label(&said).response();
                if !locked {
                    self.stops.add(&response);
                }
                if response.changed() && view.preset != preset {
                    actions.push(PanelAction::SetPreset(preset));
                }
            }
        });
        field_group(ui, theme, |ui| {
            ui.text(tr!(main_page::YOUR_LANGUAGE)).text_size(small).text_color(quiet);
            let mut yours = view.yours.clone();
            let field = ui.select(&mut yours, &view.languages).w_fill().disabled(locked).aria_label(tr!(main_page::YOUR_LANGUAGE)).response();
            if !locked {
                self.stops.add(&field);
            }
            if yours != view.yours {
                actions.push(PanelAction::SetYourLanguage(yours));
            }
        });
        field_group(ui, theme, |ui| {
            // The swap stands between the two sides that it swaps.
            ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                ui.text(tr!(main_page::TARGET_LANGUAGE)).w_fill().text_size(small).text_color(quiet);
                let swap = ui.button(tr!(main_page::SWAP_BUTTON_LABEL)).small().outline().disabled(locked).response();
                if !locked {
                    self.stops.add(&swap);
                }
                if swap.clicked() {
                    actions.push(PanelAction::SwapLanguages);
                }
            });
            for (index, (key, _)) in view.targets.iter().enumerate().filter(|(_, (_, used))| *used) {
                let mut chosen = key.clone();
                let said = [main_page::TARGET_LANGUAGE.to_string(), (index + 1).to_string()].join(" ");
                let field = ui.key(("target-language", index), |ui| ui.select(&mut chosen, &view.languages).w_fill().disabled(locked).aria_label(&said).response());
                if !locked {
                    self.stops.add(&field);
                }
                if chosen != *key {
                    actions.push(PanelAction::SetTargetLanguage(index, chosen));
                }
            }
            ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                let counts = [
                    (main_page::ADD_TARGET_LANGUAGE, view.can_add_target(), PanelAction::AddTarget),
                    (main_page::REMOVE_TARGET_LANGUAGE, view.can_remove_target(), PanelAction::RemoveTarget),
                ];
                for (words, possible, action) in counts {
                    let off = locked || !possible;
                    let button = ui.button(words.to_string()).small().outline().disabled(off).response();
                    if !off {
                        self.stops.add(&button);
                    }
                    if button.clicked() {
                        actions.push(action);
                    }
                }
            });
        });
        field_group(ui, theme, |ui| {
            ui.text(tr!(main_page::TRANSLATOR)).text_size(small).text_color(quiet);
            // A button that lists every translator under it: the one in use is checked, and the
            // ones that cannot be chosen now are greyed and take no press, as in the shipping app.
            // A select cannot grey one of its options, so this is a menu.
            let in_use = view.engine_name();
            let said = [main_page::TRANSLATOR.to_string(), in_use.clone()].join(": ");
            let field = menu_field(ui, theme, &in_use, &said, !locked);
            if !locked {
                self.stops.add(&field);
            }
            ui.dropdown_menu(&field).children(|ui| {
                for choice in &view.engines {
                    let chosen = choice.id == view.engine;
                    let item = ui.menu_item(&choice.name).checked(chosen).disabled(!choice.available).response();
                    if item.clicked() && choice.available && !chosen {
                        actions.push(PanelAction::SetTranslator(choice.id.clone()));
                    }
                }
            });
            if view.some_engines_unavailable() {
                // Why the greyed ones cannot be chosen, and where that is set up.
                ui.text(tr!(main_page::translator_selector::UNAVAILABLE_HINT)).text_size(small).text_color(quiet);
            }
        });
        if let Some(refusal) = cx.language_refusal {
            status_readout(ui, theme, ReadoutTone::Failed, refusal);
        }
    }

    /// The quick settings, under a button that says how many are on and opens them.
    fn quick_settings(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let Some(quick) = cx.quick else { return };
        let theme = cx.theme;
        let count = match quick.on_count() {
            0 => main_page::QUICK_SETTINGS_ALL_OFF.to_string(),
            on => tr!(main_page::QUICK_SETTINGS_ON, count = on).to_string(),
        };
        let name = [main_page::QUICK_SETTINGS.to_string(), count.clone()].join(" · ");
        let words = RowWords { name: &main_page::QUICK_SETTINGS.to_string(), note: Some(&count), level: None };
        fold_row(ui, theme, &mut self.stops, words, &name, None, &mut self.quick_open);
        if !self.quick_open {
            return;
        }
        let mut row = |ui: &mut Ui<'_>, stops: &mut TabStops, name: String, on: bool, disabled: bool, action: PanelAction| {
            let mut shown = on;
            let words = RowWords { name: &name, note: None, level: None };
            let response = switch_row(ui, theme, words, &mut shown, &name, disabled);
            if !disabled {
                stops.add(&response);
            }
            if response.changed() {
                actions.push(action);
            }
        };
        let mute_sync = mute_sync_text::LABEL.to_string();
        row(ui, &mut self.stops, mute_sync, quick.mute_sync, !cx.ready || quick.mute_sync_pending, PanelAction::ToggleMuteSync);
        // Not offered where this PC cannot show a caption overlay.
        if let Some(on) = quick.caption_overlay {
            row(ui, &mut self.stops, route_text::CAPTION_OVERLAY.to_string(), on, !cx.ready, PanelAction::ToggleCaptionOverlay);
        }
        row(ui, &mut self.stops, main_page::FOREGROUND.to_string(), quick.foreground, false, PanelAction::ToggleForeground);
        if let Some(refusal) = cx.quick_refusal {
            status_readout(ui, theme, ReadoutTone::Failed, refusal);
        }
    }

    fn switch_row(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, switch: &SwitchView, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let name = switch.feature.label().to_string();
        let blocked = switch.block.is_some();
        // What assistive technology reads: the name, and that it needs setting up while blocked.
        let said = if blocked {
            let needs = companion::UNAVAILABLE.to_string();
            let separator = companion::LIST_SEPARATOR.to_string();
            [name.as_str(), needs.as_str()].join(&separator)
        } else {
            name.clone()
        };
        let waiting_for_logs = cx.message.is_some_and(|message| message.waiting_for_logs) && switch.starts_capture();
        let status = if waiting_for_logs {
            Some(astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string())
        } else if blocked {
            Some(companion::UNAVAILABLE.to_string())
        } else {
            switch.status.map(|key| key.to_string())
        };
        // The switch shows the core's state. A blocked one stays pressable: its press says why it
        // cannot turn on.
        let mut shown = switch.on;
        let disabled = !cx.ready || waiting_for_logs || !switch.pressable();
        let words = RowWords { name: &name, note: status.as_deref(), level: switch.level };
        let response = switch_row(ui, theme, words, &mut shown, &said, disabled);
        // A switch that takes no press takes no keyboard either: Tab's next stop is the control
        // after it.
        if !disabled {
            self.stops.add(&response);
        }
        if response.changed() {
            actions.push(PanelAction::Toggle(switch.feature));
        }
        if let Some(block) = switch.block.as_ref().filter(|_| cx.explained == Some(switch.feature)) {
            card_body(ui, theme, theme.spacing.small, |ui| {
                status_readout(ui, theme, ReadoutTone::Warning, &block.words());
                let page = block.page(switch.feature);
                let open = tr!(main_page::feature_settings::OPEN_PAGE, page = page.label().to_string()).to_string();
                let open = ui.button(open).small().outline().response();
                self.stops.add(&open);
                if open.clicked() {
                    actions.push(PanelAction::OpenSettingsPage(page));
                }
            });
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
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            if is_too_long(draft) {
                // Said above the box; it does not hold the send back.
                status_readout(ui, theme, ReadoutTone::Warning, &tr!(studio::CHATBOX_TOO_LONG, max = CHATBOX_MAX_LENGTH).to_string());
                ui.text(tr!(studio::CHATBOX_LENGTH, length = chatbox_length(draft), max = CHATBOX_MAX_LENGTH))
                    .text_size(theme.typography.description)
                    .text_color(theme.palette.secondary_text);
            }
            if message.waiting_for_logs {
                status_readout(ui, theme, ReadoutTone::Info, &astarot_i18n::keys::cpui::LOG_FOLDER_PENDING.to_string());
            } else if let Some(failure) = message.failure {
                status_readout(ui, theme, ReadoutTone::Failed, failure);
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
                let can_send = cx.ready && !message.waiting_for_logs && !message.sending && !draft.trim().is_empty();
                if message.rules.show_button {
                    let button = ui.with_theme(crate::message_box::send_theme(ui.theme()), |ui| ui
                        .button(tr!(astarot_i18n::keys::quick_chat::SEND))
                        .primary()
                        .aria_label(tr!(studio::SEND_MESSAGE))
                        .when(narrow, |button| button.w_fill())
                        .disabled(!can_send)
                        .response());
                    if can_send {
                        self.stops.add(&button);
                    }
                    send |= button.clicked();
                }
                if send && can_send {
                    actions.push(PanelAction::SendMessage);
                }
            });
            });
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
            group(ui, Style::default().w_fill().gap(theme.spacing.xsmall), &heading, |ui| {
                ui.text(&heading).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                card(ui, theme, |ui| {
                    for phrase in cx.phrases {
                        let number = crate::saved_phrases_page::slot_number(phrase.slot).unwrap_or(0);
                        let name = if phrase.audio {
                            tr!(companion::SAVED_PHRASE_SEND_AUDIO, number = number, text = phrase.label.as_str())
                        } else {
                            tr!(companion::SAVED_PHRASE_SEND, number = number, text = phrase.label.as_str())
                        }
                        .to_string();
                        // Keyed by its slot: a slot that comes or goes before it does not move the
                        // keyboard to another phrase.
                        ui.key(phrase.slot, |ui| {
                            let enabled = cx.ready && !phrase.waiting_for_logs;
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

    fn footer(&mut self, ui: &mut Ui<'_>, margin: f32, actions: &mut Vec<PanelAction>) {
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
                let button = ui.button(name.to_string()).small().ghost().response();
                self.stops.add(&button);
                if button.clicked() {
                    actions.push(action);
                }
            }
        });
    }
}

/// Mic input's small meter: how loud the microphone is while it is heard, `level` 0 to 1. The
/// words beside it say that the microphone is heard, so the meter itself is for the eye only.
/// One input of the flow: its name, the outputs in use, the outputs not in use, and the times
/// of its latest message.
fn flow_lane(ui: &mut Ui<'_>, theme: &SegalTheme, lane: &LaneView) {
    let small = theme.typography.description;
    let quiet = theme.palette.secondary_text;
    group(ui, Style::default().w_fill().gap(theme.spacing.xsmall), &lane.name, |ui| {
        ui.text(&lane.name).text_size(theme.typography.body).font_weight(FontWeight::SEMIBOLD);
        if let Some(note) = &lane.note {
            ui.text(note).w_fill().text_size(small).text_color(quiet);
        }
        for output in &lane.used {
            ui.text(&output.name).w_fill().text_size(small);
            ui.text(&output.detail).w_fill().text_size(small).text_color(quiet);
        }
        for unused in &lane.unused {
            ui.text(unused).w_fill().text_size(small).text_color(quiet);
        }
        let Some(total) = &lane.total else {
            ui.text(tr!(flow_text::NO_TRACE)).w_fill().text_size(small).text_color(quiet);
            return;
        };
        if let Some(latest) = &lane.latest {
            ui.text(latest).w_fill().text_size(small);
        }
        let time = |ui: &mut Ui<'_>, label: &str, value: &str| {
            ui.row().w_fill().gap(theme.spacing.small).children(|ui| {
                ui.text(label).w_fill().text_size(small);
                ui.text(value).text_size(small);
            });
        };
        for row in &lane.rows {
            time(ui, &row.label, &row.value);
        }
        time(ui, &flow_text::TOTAL.to_string(), total);
        if let Some(median) = &lane.median {
            ui.text(median).w_fill().text_size(small).text_color(quiet);
        }
        if let Some(origin) = &lane.origin {
            ui.text(origin).w_fill().text_size(small).text_color(quiet);
        }
    });
}

/// Whether the panel, `width` logical px wide, is narrower than `limit` at its UI scaling.
fn narrower_than(limit: f32, width: f32, theme: &SegalTheme) -> bool {
    width < limit * theme.ui_scaling_percent as f32 / 100.0
}

fn level_meter(ui: &mut Ui<'_>, theme: &SegalTheme, level: f32) {
    const WIDTH: f32 = 40.0;
    const HEIGHT: f32 = 4.0;
    let (track, fill) = (theme.palette.track, theme.palette.state_active);
    ui.canvas(WIDTH, HEIGHT).rounded(HEIGHT / 2.0).paint(|painter| {
        painter.rounded(Rect::new(0.0, 0.0, WIDTH, HEIGHT), HEIGHT / 2.0, track);
        let lit = (WIDTH * level.clamp(0.0, 1.0)).round();
        if lit > 0.0 {
            painter.rounded(Rect::new(0.0, 0.0, lit, HEIGHT), HEIGHT / 2.0, fill);
        }
    });
}
