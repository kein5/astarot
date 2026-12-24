//! The control panel: the small everyday screen beside the tray icon.
//!
//! Stop all, Stop speech and Mute stay at the top ([`crate::voice_controls`]). An open Talk AI
//! conversation has its own controls below them. Then comes the workflow that is on, with a switch
//! for each feature that its nodes use ([`crate::feature_switches`]): each shows the state the core
//! reports, says what it is doing, and, pressed while something it needs is missing, says why it
//! cannot turn on and where to set it up. The other workflows follow it. At its foot, a row that
//! opens the settings, closes the panel or quits the app.
//!
//! The panel is a screen and nothing else: it is drawn from the state it is given and says
//! what was pressed ([`PanelAction`]). The window that hosts it carries the presses out, so the
//! panel is the same in a window of its own, in a test, and wherever else it is put.

use astarot_i18n::keys::cpui::settings::voice_route as route_text;
use astarot_i18n::keys::io_flow as flow_text;
use astarot_i18n::keys::node_graph::workflow_preset;
use astarot_i18n::keys::vr_panel::language as preset_text;
use astarot_i18n::keys::{companion, main_page, studio, voice_ui};
use astarot_i18n::tr;
mod rows;
mod workflows;
pub use workflows::WorkflowsView;
pub(crate) use rows::{menu_field, menu_field_width};
use rows::{RowWords, Said, button_row, card, card_body, field_group, fold_row, icon_button, switch_row, words_row};
use astarot_platform::{PickKind, TalkAction};
use crate::way_out::{open_page, told_with_link};
use crate::core_link::talk_ai::{Mode, Snapshot};
use cpui::{FontWeight, IconName, Key, Rect, Response, Style, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, ToastPlacement, ToastTone, danger_theme, group, idle_danger_theme, place_toasts, progress, scaled_switch, status_readout, toast};

use crate::feature_switches::{Feature, SwitchView};
use crate::language_settings::LanguageView;
use crate::message_box::{CHATBOX_MAX_LENGTH, SendRules, chatbox_length, is_too_long};
use crate::notices::STARTUP_STEPS;
use astarot_core::controller::messages::plan::Project;
use crate::io_flow::{FileAction, is_failure};
use crate::setting_rows::combo_field;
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

/// The narrowest panel, in logical px at 100% UI scaling, with Stop speech and Mute side by side,
/// and a workflow's buttons beside its name. Narrower, their words would run into each other.
const PAIRED_MIN_WIDTH: f32 = 240.0;

/// What was pressed on the panel, for its host to carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelAction {
    Files(FileAction),
    ApplyProject(Box<Project>),
    /// Stop everything, once the host has asked.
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
    /// Open this workflow on the graph in the main window, by its id: 0 is the default. Unsaved
    /// edits are asked about first.
    OpenInGraph(u64),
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
    /// Turn the caption overlay on or off.
    ToggleCaptionOverlay,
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
    /// What the core refused of the last press of a switch, or what a feature last failed with.
    pub switch_refusal: Option<&'a PanelRefusal>,
    /// The message box; none where the host has no core to send through.
    pub message: Option<MessageView<'a>>,
    /// The language settings; none until the core's choices are in.
    pub languages: Option<&'a LanguageView>,
    /// Why the last change of a language setting was refused, in words.
    pub language_refusal: Option<&'a str>,
    /// Whether captions show on the desktop; none where this PC cannot show them.
    pub caption_overlay: Option<bool>,
    /// The workflows and what runs of them; none until the core is ready.
    pub workflows: Option<&'a WorkflowsView>,
    /// The saved phrases with words or audio, while their feature is on.
    pub phrases: &'a [PhraseButton],
}

/// A refusal or a failure that the panel says among its switches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelRefusal {
    /// The switch it is about: it is said right under that one. Above all of them without one.
    pub feature: Option<Feature>,
    pub words: String,
    /// The settings page that resolves it, when one applies.
    pub page: Option<PageId>,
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
    /// Whether the language settings are open.
    languages_open: bool,
    workflows: workflows::Workflows,
}

impl Default for ControlPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlPanel {
    pub fn new() -> Self {
        // Every control of the panel is a stop: Tab goes round among them.
        Self {
            stops: TabStops::new().closed(),
            stop_announced: None,
            message_focused: false,
            languages_open: false,
            workflows: workflows::Workflows::default(),
        }
    }

    /// Draws the panel and returns what was pressed in this frame.
    /// `draft` is the message box's text, which the box edits in place.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, draft: &mut String) -> Vec<PanelAction> {
        let theme = cx.theme;
        let mut actions = Vec::new();
        let box_had_keyboard = self.message_focused;
        let confirming = ui.is_dialog_open(crate::confirm::STOP_ALL);
        self.stops.begin();
        // A panel high enough keeps the stop, the mute and the foot in place while the switches
        // scroll between them. A lower one scrolls as a whole, so that no part of it is left
        // with no room at all.
        let (_, height) = ui.window_size();
        let scale = theme.ui_scaling_percent as f32 / 100.0;
        let whole = height < PINNED_MIN_HEIGHT * scale;
        // The scroll bar's room is a part of the margin on its side.
        let margin = if narrower_than(NARROW_WIDTH, ui.window_size().0, theme) { theme.spacing.small } else { theme.spacing.medium };
        let gutter = SCROLLBAR_GUTTER.min(margin);
        let end = if whole { margin - gutter } else { margin };
        let outer = if whole { ui.scroll().scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter() } else { ui.column() };
        let mut top_bars_height = 0.0f32;
        let mut inner = None;
        let gap = theme.spacing.small + theme.spacing.xsmall;
        let (_, area) = outer.fill().p(margin).pr(end).gap(gap).bg(theme.palette.canvas).children_with_response(|ui| {
            self.header(ui, cx, &mut actions);
            self.startup(ui, cx);
            let (_, voice_resp) = ui.column().w_fill().gap(theme.spacing.small).children_with_response(|ui| {
                self.voice_actions(ui, cx, &mut actions);
                if cx.workflows.is_some_and(|view| view.projects.recording) {
                    ui.text(tr!(flow_text::RECORDING_NOW)).w_fill();
                }
            });
            let voice_rect = voice_resp.rect();
            if voice_rect.h > 0.0 {
                top_bars_height = voice_rect.y + voice_rect.h;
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
        place_toasts(ui, theme, ToastPlacement::Conversation, 0.0, top_bars_height);
        // Tab goes through every control, also the ones scrolled out of view.
        self.stops.end_in(ui, inner.as_ref().unwrap_or(&area));
        self.workflows.end(ui, self.stops.keyboard());
        // Escape closes the panel, as in the shipping app. In the message box it is the
        // field's own key: CPUI takes the keyboard out of the field on it, and the box had it
        // in the frame before.
        if !confirming && ui.key_pressed(Key::Escape) && !self.message_focused && !box_had_keyboard {
            actions.push(PanelAction::Close);
        }
        actions
    }

    /// The app's name, what the core does while it takes no press, and Stop all.
    fn header(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        // What does not fit beside the name goes under it.
        ui.flow().w_fill().gap(theme.spacing.small).items_center().justify_between().children(|ui| {
            // i18n-exempt: the app's name
            ui.heading(PANEL_NAME).text_size(theme.typography.subheading).font_weight(FontWeight::SEMIBOLD);
            let state = if cx.ended {
                // Not "starting": a core that ended does not come back in this run.
                Some(main_page::BACKEND_DISCONNECTED)
            } else {
                (!cx.ready).then_some(companion::STATE_STARTING)
            };
            if let Some(state) = state {
                ui.text(state.to_string()).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
            }
            let Some(view) = cx.workflows else { return };
            let active = cx.ready && (view.audience.any_live() || view.projects.recording || view.projects.saving.is_some() || cx.voice.stop_offered()
                || cx.switches.iter().any(|switch| switch.on || switch.pending)
                || cx.talk.as_ref().is_some_and(crate::settings::talk_ai::visible));
            let stop = ui.button(tr!(flow_text::STOP_ALL)).small().outline().disabled(!active);
            let stop = if active { stop.response() } else { stop.tooltip(astarot_i18n::keys::cpui::settings::translation::IDLE).response() };
            if active {
                self.stops.add(&stop);
                if stop.clicked() {
                    actions.push(PanelAction::StopAll);
                }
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

    /// The language settings, under a button that names the pair in use and opens them: the
    /// presets, your language, the targets and the translator. The default workflow and new ones
    /// use them. `current` is whether that is the one that is on.
    fn language_settings(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, current: bool, actions: &mut Vec<PanelAction>) {
        let Some(view) = cx.languages else { return };
        let theme = cx.theme;
        let (from, to) = view.pair();
        let pair = tr!(main_page::LANGUAGE_PAIR, from = from, to = to).to_string();
        let heading = if current { main_page::LANGUAGE_SETTINGS } else { companion::DEFAULT_LANGUAGES }.to_string();
        let name = format!("{heading} · {pair}");
        let words = RowWords { note: Some(&pair), ..RowWords::new(&heading) };
        fold_row(ui, theme, &mut self.stops, words, &name, &mut self.languages_open);
        if self.languages_open {
            card_body(ui, theme, theme.spacing.small + theme.spacing.xsmall, |ui| {
                if !current {
                    ui.text(companion::NEW_WORKFLOW_LANGUAGES).w_fill().text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                }
                self.language_fields(ui, cx, view, actions);
            });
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
            let (field, yours) = combo_field(ui, &main_page::YOUR_LANGUAGE.to_string(), None, &view.yours, &view.languages, locked);
            if !locked {
                self.stops.add(&field);
            }
            actions.extend(yours.map(PanelAction::SetYourLanguage));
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
                let said = [main_page::TARGET_LANGUAGE.to_string(), (index + 1).to_string()].join(" ");
                let (field, chosen) = ui.key(("target-language", index), |ui| combo_field(ui, &said, None, key, &view.languages, locked));
                if !locked {
                    self.stops.add(&field);
                }
                actions.extend(chosen.map(|chosen| PanelAction::SetTargetLanguage(index, chosen)));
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

    /// A feature's switch, and what it is doing. `names` tells its nodes from others of their kind, and
    /// is shown while there is nothing else to say.
    fn switch_row(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, switch: &SwitchView, names: Option<String>, actions: &mut Vec<PanelAction>) {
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
            switch.status.map(|key| key.to_string()).or(names)
        };
        // The switch shows the core's state. A blocked one stays pressable: its press says why it
        // cannot turn on.
        let mut shown = switch.on;
        let disabled = !cx.ready || waiting_for_logs || !switch.pressable();
        let words = RowWords { note: status.as_deref(), level: switch.level, ..RowWords::new(&name) };
        let response = switch_row(ui, theme, words, &mut shown, Said { name: &said, detail: None }, disabled, |_| ());
        // A switch that takes no press takes no keyboard either: Tab's next stop is the control
        // after it.
        if !disabled {
            self.stops.add(&response);
        }
        if response.changed() {
            actions.push(PanelAction::Toggle(switch.feature));
        }
        if let Some(refusal) = cx.switch_refusal.filter(|refusal| refusal.feature == Some(switch.feature)) {
            card_body(ui, theme, theme.spacing.small, |ui| self.refusal(ui, theme, refusal, actions));
        } else if let Some(block) = switch.block.as_ref().filter(|_| cx.explained == Some(switch.feature)) {
            card_body(ui, theme, theme.spacing.small, |ui| {
                let page = block.page(switch.feature);
                let open = told_with_link(ui, theme, ReadoutTone::Warning, &block.words(), &open_page(page));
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

/// Whether the panel, `width` logical px wide, is narrower than `limit` at its UI scaling.
fn narrower_than(limit: f32, width: f32, theme: &SegalTheme) -> bool {
    width < limit * theme.ui_scaling_percent as f32 / 100.0
}

/// Mic input's small meter: how loud the microphone is while it is heard, `level` 0 to 1. The
/// words beside it say that the microphone is heard, so the meter itself is for the eye only.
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
