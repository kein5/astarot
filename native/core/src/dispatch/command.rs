//! Typed in-process commands dispatched through [`super::Dispatcher`].
//!
//! Each variant carries the validated Rust input for one core operation (the same types decoded
//! at the legacy wire boundary by [`crate::protocol::input`]). Keeping endpoint metadata,
//! [`LockKey`], `WAIT` gating, CT-20 immediate classification, and safe log summaries on the enum
//! lets in-process callers (`CoreLink`, `DispatcherFeatureStarter`) skip Base64 + JSON framing
//! while sharing the exact same locks, queues, and serialization rules as legacy wire requests.

use super::LockKey;
use crate::protocol::input::{
    DirectStart, RealtimeSource, RealtimeStart, SpeechServerStop, TranscriptionOff, TranscriptionOn, TtsOn,
};
use serde_json::{Value, json};
use std::borrow::Cow;

/// A typed command handled by [`super::Dispatcher`].
#[derive(Clone, Debug, PartialEq)]
pub enum CoreCommand {
    // Feature toggles and starters
    EnableTranslation,
    DisableTranslation,
    EnableTranscriptionSend(TranscriptionOn),
    DisableTranscriptionSend(TranscriptionOff),
    EnableTranscriptionReceive(TranscriptionOn),
    DisableTranscriptionReceive(TranscriptionOff),
    EnableOcrCapture,
    DisableOcrCapture,
    EnableTts(TtsOn),
    StartDirectVoice(DirectStart),
    StartRealtimeAsr(RealtimeStart),

    // CT-20 immediate stop, mute, and resume controls
    StopVoice,
    DisableTts,
    MuteVoice,
    ResumeVoice,
    StopDirectVoice,
    StopRealtimeAsr(RealtimeSource),
    StopSpeechServer(SpeechServerStop),
    StopVoiceAudition,
    StopSavedPhrasesRecording,

    // Read queries
    GetVoiceStatus,
    GetVoiceRoute,
    GetDirectVoiceSources,
    GetDirectVoiceState,
    GetRealtimeAsrState,
}

impl CoreCommand {
    /// The canonical endpoint name for logging, notifications, and wire compatibility.
    pub const fn endpoint(&self) -> &'static str {
        match self {
            Self::EnableTranslation => "/set/enable/translation",
            Self::DisableTranslation => "/set/disable/translation",
            Self::EnableTranscriptionSend(_) => "/set/enable/transcription_send",
            Self::DisableTranscriptionSend(_) => "/set/disable/transcription_send",
            Self::EnableTranscriptionReceive(_) => "/set/enable/transcription_receive",
            Self::DisableTranscriptionReceive(_) => "/set/disable/transcription_receive",
            Self::EnableOcrCapture => "/set/enable/ocr_capture",
            Self::DisableOcrCapture => "/set/disable/ocr_capture",
            Self::EnableTts(_) => "/run/enable_tts",
            Self::StartDirectVoice(_) => "/run/start_direct_voice",
            Self::StartRealtimeAsr(_) => "/run/start_realtime_asr",
            Self::StopVoice => "/run/stop_voice",
            Self::DisableTts => "/run/disable_tts",
            Self::MuteVoice => "/run/mute_voice",
            Self::ResumeVoice => "/run/resume_voice",
            Self::StopDirectVoice => "/run/stop_direct_voice",
            Self::StopRealtimeAsr(_) => "/run/stop_realtime_asr",
            Self::StopSpeechServer(_) => "/run/stop_speech_server",
            Self::StopVoiceAudition => "/run/stop_voice_audition",
            Self::StopSavedPhrasesRecording => "/run/stop_saved_phrases_recording",
            Self::GetVoiceStatus => "/get/data/voice_status",
            Self::GetVoiceRoute => "/get/data/voice_route",
            Self::GetDirectVoiceSources => "/get/data/direct_voice_sources",
            Self::GetDirectVoiceState => "/get/data/direct_voice_state",
            Self::GetRealtimeAsrState => "/get/data/realtime_asr_state",
        }
    }

    /// The typed [`LockKey`] this command serializes under.
    pub fn lock_key(&self) -> LockKey {
        match self {
            Self::EnableTranslation | Self::DisableTranslation => {
                LockKey::Toggle(Cow::Borrowed("translation"))
            }
            Self::EnableTranscriptionSend(_) | Self::DisableTranscriptionSend(_) => {
                LockKey::Toggle(Cow::Borrowed("transcription_send"))
            }
            Self::EnableTranscriptionReceive(_) | Self::DisableTranscriptionReceive(_) => {
                LockKey::Toggle(Cow::Borrowed("transcription_receive"))
            }
            Self::EnableOcrCapture | Self::DisableOcrCapture => {
                LockKey::Toggle(Cow::Borrowed("ocr_capture"))
            }
            other => LockKey::Endpoint(Cow::Borrowed(other.endpoint())),
        }
    }

    /// Whether this command waits for start-up (`WAIT`) before running.
    pub const fn wait_for_init(&self) -> bool {
        matches!(
            self,
            Self::EnableTranslation
                | Self::DisableTranslation
                | Self::EnableTranscriptionSend(_)
                | Self::DisableTranscriptionSend(_)
                | Self::EnableTranscriptionReceive(_)
                | Self::DisableTranscriptionReceive(_)
                | Self::EnableOcrCapture
                | Self::DisableOcrCapture
        )
    }

    /// Whether this command skips the worker queue and runs immediately on receipt (CT-20).
    pub const fn is_immediate(&self) -> bool {
        matches!(
            self,
            Self::StopVoice
                | Self::DisableTts
                | Self::MuteVoice
                | Self::ResumeVoice
                | Self::StopDirectVoice
                | Self::StopRealtimeAsr(_)
                | Self::StopSpeechServer(_)
                | Self::StopVoiceAudition
                | Self::StopSavedPhrasesRecording
        )
    }

    /// Whether this command is a main transcription disable that must preserve FIFO order
    /// without converting a long enable into a 423 busy refusal.
    pub const fn is_transcription_disable(&self) -> bool {
        matches!(self, Self::DisableTranscriptionSend(_) | Self::DisableTranscriptionReceive(_))
    }

    /// Optional row identity echoed in 404/423/500 error results without echoing private text.
    pub fn error_identity(&self) -> Option<Value> {
        None
    }

    /// Safe non-secret payload summary for `Output::received` (`process.log`).
    pub fn log_payload(&self) -> Value {
        match self {
            Self::EnableTranscriptionSend(on) | Self::EnableTranscriptionReceive(on) => {
                if on.settings_resume {
                    json!({ "reason": "settings_resume" })
                } else {
                    json!({})
                }
            }
            Self::DisableTranscriptionSend(off) | Self::DisableTranscriptionReceive(off) => {
                if off.settings_pause {
                    json!({ "reason": "settings_pause" })
                } else {
                    json!({})
                }
            }
            Self::EnableTts(on) => json!({ "generation": on.generation }),
            Self::StartDirectVoice(start) => json!({ "mode": start.mode.as_str() }),
            Self::StartRealtimeAsr(start) => json!({ "source": start.source.as_str() }),
            Self::StopRealtimeAsr(RealtimeSource(source)) => json!({ "source": source.as_str() }),
            Self::StopSpeechServer(SpeechServerStop(profile)) => json!({ "profile": profile.name() }),
            _ => Value::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::{IMMEDIATE_ENDPOINTS, LockKey};
    use crate::voice_settings::DirectMode;
    use astarot_audio_routing::graph::Endpoint;
    use astarot_audio_routing::selection::Source;
    use astarot_speech_server::Profile;
    use std::collections::HashSet;

    fn all_sample_commands() -> Vec<CoreCommand> {
        vec![
            CoreCommand::EnableTranslation,
            CoreCommand::DisableTranslation,
            CoreCommand::EnableTranscriptionSend(TranscriptionOn::plain()),
            CoreCommand::DisableTranscriptionSend(TranscriptionOff::default()),
            CoreCommand::EnableTranscriptionReceive(TranscriptionOn::plain()),
            CoreCommand::DisableTranscriptionReceive(TranscriptionOff::default()),
            CoreCommand::EnableOcrCapture,
            CoreCommand::DisableOcrCapture,
            CoreCommand::EnableTts(TtsOn { generation: 1 }),
            CoreCommand::StartDirectVoice(DirectStart {
                source: Endpoint {
                    cookie: 1,
                    serial: 2,
                    name: "mic".into(),
                    media_class: "Audio/Source".into(),
                },
                generation: 0,
                mode: DirectMode::Converted,
                options: json!({}),
            }),
            CoreCommand::StartRealtimeAsr(RealtimeStart {
                source: Source::Mic,
                generation: crate::protocol::input::RealtimeGeneration::Unstamped,
            }),
            CoreCommand::StopVoice,
            CoreCommand::DisableTts,
            CoreCommand::MuteVoice,
            CoreCommand::ResumeVoice,
            CoreCommand::StopDirectVoice,
            CoreCommand::StopRealtimeAsr(RealtimeSource(Source::Mic)),
            CoreCommand::StopSpeechServer(SpeechServerStop(Profile::Japanese)),
            CoreCommand::StopVoiceAudition,
            CoreCommand::StopSavedPhrasesRecording,
            CoreCommand::GetVoiceStatus,
            CoreCommand::GetVoiceRoute,
            CoreCommand::GetDirectVoiceSources,
            CoreCommand::GetDirectVoiceState,
            CoreCommand::GetRealtimeAsrState,
        ]
    }

    #[test]
    fn every_command_lock_key_matches_canonical_endpoint_lock_key() {
        for command in all_sample_commands() {
            assert_eq!(
                command.lock_key(),
                LockKey::for_endpoint(command.endpoint()),
                "lock key mismatch for {}",
                command.endpoint()
            );
        }
    }

    #[test]
    fn immediate_commands_match_immediate_endpoints_set() {
        let immediate: HashSet<&str> = all_sample_commands()
            .into_iter()
            .filter(CoreCommand::is_immediate)
            .map(|c| c.endpoint())
            .collect();
        let expected: HashSet<&str> = IMMEDIATE_ENDPOINTS.into_iter().collect();
        assert_eq!(immediate, expected);
    }
}
