//! The control panel: the small everyday screen beside the tray icon.
//!
//! It is the shipping app's control panel (`src-ui/views/companion_panel/CompanionPanel.tsx`),
//! under the same names. At its top are Stop speech and Mute, so that the voice can be silenced
//! at once and apart from every switch ([`crate::voice_controls`]). At its foot, a row that
//! opens the settings, closes the panel or quits the app.
//!
//! The panel is a screen and nothing else: it is drawn from the state it is given and says
//! what was pressed ([`PanelAction`]). The window that hosts it carries the presses out, so the
//! panel is the same in a window of its own, in a test, and wherever else it is put.

use astarot_i18n::keys::{companion, voice_ui};
use astarot_i18n::tr;
use cpui::{FontWeight, Key, Style, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, ToastTone, focus_tooltip, group, status_readout, toast};

use crate::voice_controls::{STOPPED_FOR, StopPhase, VoiceState};

/// The panel's name, which is the app's. Not translated, as in the shipping app's panel.
const PANEL_NAME: &str = "ASTAROT";

/// What was pressed on the panel, for its host to carry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelAction {
    /// Stop speech. Sent only while a press would do something.
    StopSpeech,
    /// Mute, or unmute while muted.
    ToggleMute,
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
    pub voice: &'a VoiceState,
}

/// The control panel's screen.
#[derive(Debug, Default)]
pub struct ControlPanel {
    /// Whether the stop that is being answered was already announced.
    /// The stop last announced ([`VoiceState::stops`]).
    stop_announced: Option<u64>,
}

impl ControlPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draws the panel and returns what was pressed in this frame.
    pub fn show(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>) -> Vec<PanelAction> {
        let theme = cx.theme;
        let mut actions = Vec::new();
        ui.column()
            .fill()
            .p(theme.spacing.medium)
            .gap(theme.spacing.medium)
            .bg(theme.palette.canvas)
            .children(|ui| {
                self.header(ui, cx);
                self.voice_actions(ui, cx, &mut actions);
                ui.spacer();
                self.footer(ui, cx, &mut actions);
            });
        // Escape closes the panel, as in the shipping app.
        if ui.key_pressed(Key::Escape) {
            actions.push(PanelAction::Close);
        }
        actions
    }

    fn header(&self, ui: &mut Ui<'_>, cx: &PanelContext<'_>) {
        let theme = cx.theme;
        ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
            // i18n-exempt: the app's name
            ui.heading(PANEL_NAME).text_size(theme.typography.subheading).font_weight(FontWeight::SEMIBOLD);
            ui.spacer();
            if !cx.ready {
                ui.text(tr!(companion::STATE_STARTING))
                    .text_size(theme.typography.description)
                    .text_color(theme.palette.secondary_text);
            }
        });
    }

    /// Stop speech and Mute, side by side, as one group under the shipping app's name for it.
    fn voice_actions(&mut self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        let voice = cx.voice;
        let group_name = voice_ui::STOP_ACTIONS.to_string();
        // Half the panel's width each, as in the shipping app's panel.
        let style = Style::grid_cols(2).gap(theme.spacing.small);
        group(ui, style, &group_name, |ui| {
            // Stop speech keeps its place while there is nothing to stop: it stays in the Tab
            // order, a press then does nothing, and its tooltip says when it can be pressed.
            // The tooltips open on the pointer and on the keyboard's focus alike.
            let can_stop = cx.ready && voice.can_stop();
            let stop_scope = voice.stop_scope().to_string();
            // With nothing to stop, assistive technology reads when it can be pressed after its
            // name: CPUI has no way to say "unavailable" of a control that keeps the focus.
            let idle = !voice.stop_offered();
            let stop = ui
                .button(voice.stop_words())
                .small()
                .w_fill()
                .when(can_stop, |button| button.danger())
                .when(!can_stop, |button| button.outline())
                .aria_label(voice.stop_name())
                .when(idle, |button| button.aria_value(&stop_scope))
                .tooltip(&stop_scope)
                .response();
            focus_tooltip(ui, &stop, &stop_scope, theme.spacing.medium);
            if stop.clicked() && can_stop {
                actions.push(PanelAction::StopSpeech);
            }

            // Mute shows the mute the core reports and keeps no state of its own.
            let name = voice_ui::MUTE_ROW.to_string();
            let mute_scope = voice.mute_scope().to_string();
            let mut pressed = voice.muted();
            let words = if voice.muted() { voice_ui::TOPBAR_MUTED } else { voice_ui::MUTE_SHORT };
            let mute = ui
                .toggle(&mut pressed, words)
                .small()
                .outline()
                .self_stretch()
                .disabled(!cx.ready || voice.resume_blocked())
                .aria_label(&name)
                .tooltip(&mute_scope)
                .response();
            focus_tooltip(ui, &mute, &mute_scope, theme.spacing.medium);
            if mute.changed() {
                actions.push(PanelAction::ToggleMute);
            }
        });
        // Said once when the core has stopped the speech, as a notice that assistive technology
        // announces while the keyboard stays on the button.
        let stopped = voice.stop_phase() == StopPhase::Stopped;
        // Each stop is said once: a second stop answered before a frame showed the first one over
        // is another stop, and is said too.
        if stopped && self.stop_announced != Some(voice.stops()) {
            self.stop_announced = Some(voice.stops());
            toast(ui, ToastTone::Info, tr!(voice_ui::TOPBAR_STOPPED_ANNOUNCE)).duration(STOPPED_FOR);
        }
        if let Some(refusal) = voice.refusal() {
            status_readout(ui, theme, ReadoutTone::Failed, &refusal.words());
        }
    }

    fn footer(&self, ui: &mut Ui<'_>, cx: &PanelContext<'_>, actions: &mut Vec<PanelAction>) {
        let theme = cx.theme;
        ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
            if ui.button(tr!(companion::OPEN_SETTINGS)).small().outline().clicked() {
                actions.push(PanelAction::OpenSettings);
            }
            if ui.button(tr!(companion::CLOSE)).small().outline().clicked() {
                actions.push(PanelAction::Close);
            }
            if ui.button(tr!(companion::QUIT)).small().outline().clicked() {
                actions.push(PanelAction::Quit);
            }
        });
    }
}
