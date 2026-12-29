//! Proposal to switch real-time speech recognition to the bundled server after applying an ASR
//! model while `REALTIME_ASR_SETTINGS.server` is `"external"` (Decision 417-3).
//!
//! Applying a catalog or user-registered ASR model never switches `server` on its own. Instead,
//! when an ASR model apply succeeds while `server == "external"`, this dialog explains the current
//! external-server setting, reassures the user that their external URL and model stay saved, and
//! offers to switch to `"bundled"` or keep `"external"`.
//!
//! - Accepting sends `/set/data/realtime_asr_settings` `{ "server": "bundled" }` once (double
//!   presses while in flight are ignored) and closes only once the core confirms `"bundled"`.
//! - Declining, clicking outside the dialog, or pressing Escape keeps `"external"` untouched.
//! - If saving `"bundled"` fails, the dialog stays open in a failed state that distinguishes the
//!   completed model apply from the failed server switch and offers retry, keeping external, or
//!   jumping to Settings → Speech recognition (ASR).

use std::time::Duration;

use astarot_core::config::Config;
use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::{FromRequest, RealtimeSettingsChange};
use astarot_i18n::keys::model_downloads::bundled_asr_proposal as text;
use astarot_i18n::tr;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, dialog, focus_when_shown, text_link};
use serde_json::{Value, json};

use crate::way_out::open_page;
use crate::core_link::{CoreError, CoreLink, RequestSlot};
use crate::notices;
use crate::settings_frame::PageId;

/// Default dialog key for standalone [`BundledAsrProposal`] instances.
/// Each owner mounted in the same window uses its own key via [`BundledAsrProposal::with_key`]
/// because `cpui` keys dialogs from the root rather than the current `Ui` scope.
pub const DIALOG_KEY: &str = "asr-bundled-server-proposal";

/// Dialog key for the Advanced settings model-downloads catalog owner.
pub const DOWNLOADS_DIALOG_KEY: &str = "asr-bundled-server-proposal-downloads";

/// Dialog key for the Speech recognition (ASR) page catalog owner.
pub const TRANSCRIPTION_DIALOG_KEY: &str = "asr-bundled-server-proposal-transcription";

/// Dialog key for the Advanced settings user-registered models owner.
pub const USER_MODELS_DIALOG_KEY: &str = "asr-bundled-server-proposal-user-models";

/// Dialog key for the Text to speech (TTS) page catalog owner.
pub const TTS_DIALOG_KEY: &str = "asr-bundled-server-proposal-tts";

/// Returns whether real-time speech recognition is currently configured to use an external server.
pub fn is_external_asr_server(config: Option<&Config>) -> bool {
    config.is_some_and(|cfg| cfg.get("REALTIME_ASR_SETTINGS")["server"].as_str() == Some("external"))
}

/// Active phase of the bundled-server proposal dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Proposal open, waiting for the user to accept or keep external.
    Ask,
    /// `/set/data/realtime_asr_settings` `{ "server": "bundled" }` is in flight.
    Switching,
    /// Switching failed while the model apply itself succeeded.
    Failed { message: String },
}

/// Last settled outcome shown as an inline status banner after the dialog closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Switched,
    KeptExternal,
}

/// State and rendering for the post-ASR-apply bundled-server proposal dialog.
pub struct BundledAsrProposal {
    dialog_key: &'static str,
    phase: Option<Phase>,
    pending_open: bool,
    slot: RequestSlot,
    outcome: Option<Outcome>,
    ready_override: Option<bool>,
}

impl Default for BundledAsrProposal {
    fn default() -> Self {
        Self::with_key(DIALOG_KEY)
    }
}

impl BundledAsrProposal {
    /// Creates a proposal dialog bound to a distinct `cpui` dialog key for its owner.
    pub fn with_key(dialog_key: &'static str) -> Self {
        Self {
            dialog_key,
            phase: None,
            pending_open: false,
            slot: RequestSlot::default(),
            outcome: None,
            ready_override: None,
        }
    }

    /// The `cpui` dialog key owned by this proposal instance.
    pub fn dialog_key(&self) -> &'static str {
        self.dialog_key
    }
    /// Opens the proposal after an ASR model apply succeeds while `server == "external"`.
    /// Does nothing if a switch request is already in flight.
    pub fn propose(&mut self) {
        if self.slot.is_pending() {
            return;
        }
        self.outcome = None;
        self.phase = Some(Phase::Ask);
        self.pending_open = true;
    }

    /// Clears all state (e.g. when the core link resets or disconnects).
    pub fn reset(&mut self) {
        self.slot.cancel();
        self.phase = None;
        self.pending_open = false;
        self.outcome = None;
    }

    /// Whether the dialog is open or queued to open on the next frame.
    pub fn is_open_or_pending(&self) -> bool {
        self.phase.is_some() || self.pending_open
    }

    /// Whether a `/set/data/realtime_asr_settings` switch request is currently in flight.
    pub fn is_switching(&self) -> bool {
        self.slot.is_pending()
    }

    /// Current active dialog phase, if any.
    pub fn phase(&self) -> Option<&Phase> {
        self.phase.as_ref()
    }

    /// Last settled outcome banner, if any.
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome
    }

    /// Starts switching `REALTIME_ASR_SETTINGS.server` to `"bundled"`.
    /// Ignores duplicate calls while a request is already in flight or the core is not ready.
    pub fn accept(&mut self, link: &CoreLink) -> bool {
        if self.slot.is_pending() || !link.is_ready() {
            return false;
        }
        self.outcome = None;
        self.phase = Some(Phase::Switching);
        let change = Option::<RealtimeSettingsChange>::from_request(&json!({ "server": "bundled" }));
        self.slot.send_command(link, CoreCommand::SetRealtimeAsrSettings(change));
        true
    }

    /// Declines switching and keeps the external server untouched.
    /// Does nothing while a switch request is already in flight.
    pub fn decline(&mut self) {
        if self.slot.is_pending() {
            return;
        }
        self.phase = None;
        self.pending_open = false;
        self.outcome = Some(Outcome::KeptExternal);
    }

    /// Polls any in-flight switch request and reconciles with live config.
    /// Returns `true` while the switch request is still in flight.
    pub fn poll(&mut self, link: &CoreLink, config: Option<&Config>) -> bool {
        let ep = CoreCommand::SetRealtimeAsrSettings(None).endpoint();
        if let Some(reply) = self.slot.poll(link) {
            match reply.outcome {
                Ok(value) if value.get("server").and_then(Value::as_str) == Some("bundled") => {
                    self.phase = None;
                    self.pending_open = false;
                    self.outcome = Some(Outcome::Switched);
                }
                Ok(_) => {
                    let (message, _) = notices::resolve_error_text(Some("realtime_settings_invalid"), None, &Value::Null, ep);
                    self.phase = Some(Phase::Failed { message });
                    self.pending_open = true;
                    self.outcome = None;
                }
                Err(error) => {
                    let result = match &error {
                        CoreError::Refused { result, .. } => result,
                        _ => &Value::Null,
                    };
                    let (message, _) = notices::resolve_error_text(error.error_code(), error.reason(), result, ep);
                    self.phase = Some(Phase::Failed { message });
                    self.pending_open = true;
                    self.outcome = None;
                }
            }
        }
        if !self.slot.is_pending()
            && matches!(self.phase, Some(Phase::Ask))
            && config.is_some_and(|cfg| !is_external_asr_server(Some(cfg)))
        {
            self.phase = None;
            self.pending_open = false;
        }
        self.slot.is_pending()
    }

    /// Draws the settled outcome banner (switched or kept external) inline on the page.
    pub fn show_outcome(&self, ui: &mut Ui<'_>, theme: &SegalTheme) {
        match self.outcome {
            Some(Outcome::Switched) => {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Active} message={&tr!(text::SWITCHED).to_string()} />
                });
            }
            Some(Outcome::KeptExternal) => {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Info} message={&tr!(text::KEPT_EXTERNAL).to_string()} />
                });
            }
            None => {}
        }
    }

    /// Draws the modal proposal dialog while active and handles accept, decline, retry, close,
    /// Escape, and optional navigation to Settings → Speech recognition (ASR).
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        link: Option<&CoreLink>,
        config: Option<&Config>,
        mut on_open_transcription: Option<&mut dyn FnMut()>,
    ) {
        if let Some(link) = link
            && self.poll(link, config)
        {
            ui.request_repaint_after(Duration::from_millis(50));
        }

        let key = self.dialog_key;
        if self.pending_open && self.phase.is_some() {
            ui.open_dialog(key);
            self.pending_open = false;
        }

        let Some(phase) = self.phase.clone() else {
            if ui.is_dialog_open(key) {
                ui.close_dialog(key);
            }
            return;
        };

        if !ui.is_dialog_open(key) {
            // Dismissed via Escape or backdrop click.
            if !self.slot.is_pending() {
                self.decline();
            }
            return;
        }

        let ready = self.ready_override.unwrap_or_else(|| link.is_some_and(CoreLink::is_ready));
        let has_open_page = on_open_transcription.is_some();
        let mut accept_clicked = false;
        let mut decline_clicked = false;
        let mut open_page_clicked = false;

        let title = tr!(text::TITLE).to_string();
        dialog(ui, theme, key, &title, |ui| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| match &phase {
                Phase::Ask => {
                    use cpui::IconName;
                    let p = theme.palette;
                    let small = theme.typography.description;
                    let gap = theme.spacing.small;
                    let wide = ui.available_width() >= 410. * theme.ui_scaling_percent as f32 / 100.;
                    let pair = if wide { ui.row().items_center() } else { ui.column() };
                    pair.w_fill().gap(gap).children(|ui| {
                        for (next, icon, label, server, hint) in [
                            (false, IconName::Layers, text::CURRENT_SOURCE, text::EXTERNAL_SOURCE, text::KEEP_URL),
                            (true, IconName::Cpu, text::NEW_SOURCE, text::INTERNAL_SOURCE, text::USE_MODEL),
                        ] {
                            if next {
                                ui.icon(if wide { IconName::ChevronRight } else { IconName::ArrowDown }).size(small).text_color(p.primary);
                            }
                            let color = if next { p.primary } else { p.secondary_text };
                            ui.row().w_fill().items_center().p(gap).gap(gap).rounded(theme.radii.control)
                                .border(1., if next { color.alpha(0.5) } else { p.border })
                                .bg(if next { segal_cpui::tint_over(color.alpha(0.1), p.surface) } else { p.surface }).children(|ui| {
                                    ui.icon(icon).size(theme.typography.title).text_color(color);
                                    segal_cpui::view!(ui, theme, {
                                        <col class="w-full">
                                            {
                                                ui.text(label.to_string()).w_fill().text_size(small).text_color(color);
                                                segal_cpui::view!(ui, theme, {
                                                    <text class="w-full font-semibold">{server.to_string()}</text>
                                                });
                                                ui.text(hint.to_string()).w_fill().text_size(small).text_color(color);
                                            }
                                        </col>
                                    });
                                });
                        }
                    });
                    let warn = p.state_warning;
                    ui.flow().w_fill().items_center().gap(gap).p(gap).rounded(theme.radii.control)
                        .bg(segal_cpui::tint_over(warn.alpha(0.1), p.surface)).border(1., warn.alpha(0.4)).children(|ui| {
                            ui.icon(IconName::Warning).size(small).text_color(warn);
                            ui.text(text::STOP_THESE.to_string()).text_size(small).text_color(warn);
                            for (icon, label) in [(IconName::Mic, text::MIC_INPUT), (IconName::Headphones, text::LISTENING_INPUT)] {
                                ui.row().items_center().gap(4).px(gap).py(2).rounded(small).border(1., warn.alpha(0.5)).children(|ui| {
                                    ui.icon(icon).size(small).text_color(warn);
                                    ui.text(label.to_string()).text_size(small).text_color(warn);
                                });
                            }
                        });
                    ui.text(tr!(text::NOTE))
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full flex-wrap gap-sm justify-end">
                            {
                                let decline = ui.button(tr!(text::DECLINE)).outline().response();
                                focus_when_shown(ui, &decline);
                                decline_clicked = decline.clicked();
                                let accept = ui.button(tr!(text::ACCEPT)).outline().disabled(!ready).response();
                                accept_clicked = accept.clicked() && ready;
                            }
                        </row>
                    });
                }
                Phase::Switching => {
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{tr!(text::BODY)}</text>
                        <status_readout tone={ReadoutTone::Info} message={&tr!(text::SWITCHING).to_string()} />
                        <row class="w-full flex-wrap gap-sm justify-end">
                            {
                                let _ = ui.button(tr!(text::DECLINE)).outline().disabled(true).response();
                                let _ = ui.button(tr!(text::ACCEPT)).outline().disabled(true).response();
                            }
                        </row>
                    });
                }
                Phase::Failed { message } => {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Failed} message={&tr!(text::FAILED).to_string()} />
                    });
                    ui.text(message)
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                    if has_open_page {
                        open_page_clicked = text_link(ui, theme, &open_page(PageId::Transcription), None).clicked();
                    }
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full flex-wrap gap-sm justify-end">
                            {
                                let decline = ui.button(tr!(text::DECLINE)).outline().response();
                                if !ready {
                                    focus_when_shown(ui, &decline);
                                }
                                decline_clicked = decline.clicked();
                                let retry = ui.button(tr!(text::RETRY)).primary().disabled(!ready).response();
                                if ready {
                                    focus_when_shown(ui, &retry);
                                }
                                accept_clicked = retry.clicked() && ready;
                            }
                        </row>
                    });
                }
            });
        });

        if accept_clicked && let Some(link) = link {
            self.accept(link);
            ui.request_repaint();
        } else if open_page_clicked {
            self.decline();
            ui.close_dialog(key);
            if let Some(open) = on_open_transcription.as_mut() {
                open();
            }
            ui.request_repaint();
        } else if decline_clicked {
            self.decline();
            ui.close_dialog(key);
            ui.request_repaint();
        }
    }

    /// Sets a phase directly for headless visual/layout testing without a core.
    #[doc(hidden)]
    pub fn set_state_for_test(&mut self, phase: Option<Phase>, outcome: Option<Outcome>) {
        self.pending_open = phase.is_some();
        self.phase = phase;
        self.outcome = outcome;
    }

    /// Overrides core readiness for headless UI tests drawn without a live `CoreLink`.
    #[doc(hidden)]
    pub fn set_ready_for_test(&mut self, ready: bool) {
        self.ready_override = Some(ready);
    }
}
