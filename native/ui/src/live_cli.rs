//! UI bridge, toggle handling, and persistent unmute notice state for live CLI control (ADR-029).

use astarot_core::config::keys;
use astarot_core::controller::Core;
use astarot_core::controller::live::{
    LiveUiEvent, LiveUiSink, MuteOrigin, transport::LiveIpcHost,
};
use astarot_platform::{AppCommand, AppCommands, LiveCliUiCommand};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// Persistent banner entry kept across window minimize/restore until the user re-mutes or dismisses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnmuteNotice {
    pub request_id: u64,
    pub user_muted_before: bool,
}

/// Thread-safe UI sink connecting `Core`'s live control service to `AppCommands` and the persistent
/// voice-unmute banner.
///
/// Registration and commit never block on the UI thread (so voice locks are never held waiting on
/// rendering, and notices survive even while the main window is minimized or hidden in the tray).
pub struct LiveUiBridge {
    commands: Arc<AppCommands>,
    accepting: AtomicBool,
    pending_unmutes: Mutex<Vec<UnmuteNotice>>,
    active_unmute_banner: Mutex<Option<UnmuteNotice>>,
}

impl LiveUiBridge {
    pub fn new(commands: Arc<AppCommands>) -> Self {
        Self {
            commands,
            accepting: AtomicBool::new(true),
            pending_unmutes: Mutex::new(Vec::new()),
            active_unmute_banner: Mutex::new(None),
        }
    }

    pub fn set_accepting(&self, accepting: bool) {
        self.accepting.store(accepting, Ordering::Release);
    }

    pub fn active_unmute_banner(&self) -> Option<UnmuteNotice> {
        self.active_unmute_banner.lock().unwrap().clone()
    }

    pub fn dismiss_unmute_banner(&self) {
        *self.active_unmute_banner.lock().unwrap() = None;
    }

    pub fn pending_count(&self) -> usize {
        self.pending_unmutes.lock().unwrap().len()
    }
}

impl LiveUiSink for LiveUiBridge {
    fn notify(&self, event: LiveUiEvent) {
        let cmd = match event {
            LiveUiEvent::WorkflowsChanged => LiveCliUiCommand::WorkflowsChanged,
            LiveUiEvent::WorkflowApplied { id, revision } => {
                LiveCliUiCommand::WorkflowApplied { id, revision }
            }
            LiveUiEvent::FeatureStarted { feature } => LiveCliUiCommand::FeatureStarted {
                feature: feature.as_str().to_owned(),
            },
            LiveUiEvent::VoiceMutedByCli => LiveCliUiCommand::VoiceMuted,
            LiveUiEvent::VoiceUnmutePending { .. }
            | LiveUiEvent::VoiceUnmuteCommitted { .. }
            | LiveUiEvent::VoiceUnmuteAborted { .. } => return,
        };
        self.commands.send(AppCommand::LiveCli(cmd));
    }

    fn register_unmute_notice(
        &self,
        request_id: u64,
        previous_origin: MuteOrigin,
    ) -> Result<(), String> {
        if !self.accepting.load(Ordering::Acquire) {
            return Err("ui_notice_channel_closed".into());
        }
        let mut pending = self.pending_unmutes.lock().unwrap();
        pending.push(UnmuteNotice {
            request_id,
            user_muted_before: previous_origin == MuteOrigin::User,
        });
        Ok(())
    }

    fn commit_unmute_notice(
        &self,
        request_id: u64,
        previous_origin: MuteOrigin,
    ) -> Result<(), String> {
        if !self.accepting.load(Ordering::Acquire) {
            return Err("ui_notice_channel_closed".into());
        }
        let notice = {
            let mut pending = self.pending_unmutes.lock().unwrap();
            if let Some(pos) = pending.iter().position(|n| n.request_id == request_id) {
                pending.remove(pos)
            } else {
                UnmuteNotice {
                    request_id,
                    user_muted_before: previous_origin == MuteOrigin::User,
                }
            }
        };
        let user_muted_before = notice.user_muted_before;
        *self.active_unmute_banner.lock().unwrap() = Some(notice);
        self.commands
            .send(AppCommand::LiveCli(LiveCliUiCommand::VoiceUnmuted {
                request_id,
                user_muted_before,
            }));
        Ok(())
    }

    fn cancel_unmute_notice(&self, request_id: u64, _reason: &str) {
        let mut pending = self.pending_unmutes.lock().unwrap();
        pending.retain(|n| n.request_id != request_id);
    }
}

/// Applies a live CLI settings toggle directly to `Core` and synchronizes `LiveIpcHost`.
///
/// Turning `LIVE_CLI_ENABLED` off invokes `core.live().disable_from_ui(...)` so that temporary
/// `--enable-live-cli` acceptance is also overridden immediately and the IPC server stops.
pub fn apply_live_cli_toggle(
    core: &Core,
    host: Option<&LiveIpcHost>,
    key_name: &str,
    on: bool,
) -> Result<(), String> {
    let config = core.config();
    match key_name {
        "LIVE_CLI_ENABLED" => {
            if on {
                config
                    .write(keys::LIVE_CLI_ENABLED, true)
                    .map_err(|e| format!("{e:?}"))?;
                let _ = core.live().effective_policy(config);
            } else {
                core.live().disable_from_ui(config);
            }
        }
        "LIVE_CLI_ALLOW_WORKFLOW_WRITE" => {
            config
                .write(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE, on)
                .map_err(|e| format!("{e:?}"))?;
            let _ = core.live().effective_policy(config);
        }
        "LIVE_CLI_ALLOW_WORKFLOW_SWITCH" => {
            config
                .write(keys::LIVE_CLI_ALLOW_WORKFLOW_SWITCH, on)
                .map_err(|e| format!("{e:?}"))?;
            let _ = core.live().effective_policy(config);
        }
        "LIVE_CLI_ALLOW_START_PASSIVE" => {
            config
                .write(keys::LIVE_CLI_ALLOW_START_PASSIVE, on)
                .map_err(|e| format!("{e:?}"))?;
            let _ = core.live().effective_policy(config);
        }
        "LIVE_CLI_ALLOW_START_MIC" => {
            config
                .write(keys::LIVE_CLI_ALLOW_START_MIC, on)
                .map_err(|e| format!("{e:?}"))?;
            let _ = core.live().effective_policy(config);
        }
        "LIVE_CLI_ALLOW_START_VOICE_OUT" => {
            config
                .write(keys::LIVE_CLI_ALLOW_START_VOICE_OUT, on)
                .map_err(|e| format!("{e:?}"))?;
            let _ = core.live().effective_policy(config);
        }
        "LIVE_CLI_ALLOW_VOICE_MUTE" => {
            config
                .write(keys::LIVE_CLI_ALLOW_VOICE_MUTE, on)
                .map_err(|e| format!("{e:?}"))?;
            let _ = core.live().effective_policy(config);
        }
        "LIVE_CLI_ALLOW_VOICE_UNMUTE" => {
            config
                .write(keys::LIVE_CLI_ALLOW_VOICE_UNMUTE, on)
                .map_err(|e| format!("{e:?}"))?;
            let _ = core.live().effective_policy(config);
        }
        other => return Err(format!("unknown live CLI toggle: {other}")),
    }
    if let Some(host) = host {
        host.sync().map_err(|e| e.to_string())?;
    }
    Ok(())
}
