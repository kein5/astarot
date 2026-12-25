//! The codes of text to speech's own failures, in one table (#1350).
//!
//! A row gives the wire string a code goes by in the speech's status, the failure reports and the
//! logs. The convention's macro (`astarot_error_codes::code_table!`) builds [`Code`] and the lookup
//! by wire string from the same rows, so a failure cannot be raised by a code without a row, and
//! two codes cannot share a wire string (the lookup's `match` would get an unreachable arm, which
//! the macro denies).
//!
//! A server's HTTP status (`http_503`) is not a row: it is the number the server answered with
//! ([`crate::SpeechError::http_status`]). The codes another crate reports through a speech (an
//! output device's, the voice changer's) are that crate's, carried as they are
//! ([`crate::SpeechError::from_code`]).

astarot_error_codes::code_table! {
    /// One of text to speech's failure codes. Codes never carry server bodies, text, voice
    /// data or OS messages.
    pub enum Code {
        // A request that is not sent: its text, seed, instructions, voice caption or tag, or the
        // engine's voice or language.
        InvalidText = "invalid_text";
        InvalidSeed = "invalid_seed";
        InvalidInstructions = "invalid_instructions";
        InvalidVoiceCaption = "invalid_voice_caption";
        InvalidStyleTag = "invalid_style_tag";
        TtsSeedUnsupported = "tts_seed_unsupported";
        TtsSeedOutOfRange = "tts_seed_out_of_range";
        TtsInstructionsUnsupported = "tts_instructions_unsupported";
        TtsVoiceCaptionUnsupported = "tts_voice_caption_unsupported";
        TtsTagsUnsupported = "tts_tags_unsupported";
        TtsEngineVoiceUnset = "tts_engine_voice_unset";
        TtsEngineVoiceMissing = "tts_engine_voice_missing";
        TtsEngineLanguage = "tts_engine_language";

        // A request speech.cpp refused (400) by naming its voice caption, its instructions or its
        // text (`error.param`, #1998). The checks above have passed by then, and Irodori-TTS then
        // refuses one longer than it takes in tokens: v5 takes 256 of a caption or instructions and
        // 1024 of a text, and 500 characters of kanji can be 389 tokens (speech.cpp 0.15.0).
        TtsVoiceCaptionRefused = "tts_voice_caption_refused";
        TtsInstructionsRefused = "tts_instructions_refused";
        TtsTextRefused = "tts_text_refused";

        // A server or an engine that cannot answer. `transport_error` carries how its answer failed
        // to arrive (`SpeechError::detail`).
        SpeechServerNotReady = "speech_server_not_ready";
        TransportError = "transport_error";
        FirstAudioTimeout = "first_audio_timeout";
        ResponseTooLarge = "response_too_large";
        TtsModelOptionsUnavailable = "tts_model_options_unavailable";
        TtsEngineNotReady = "tts_engine_not_ready";
        TtsEngineQueryFailed = "tts_engine_query_failed";
        TtsEngineSynthesisFailed = "tts_engine_synthesis_failed";

        // In-app VOICEVOX's worker (ADR-019) that could not be started, ended, or did not answer in
        // time. The worker's own codes (`astarot_voicevox::protocol::codes`) are reported as they are.
        VoicevoxWorkerFailed = "voicevox_worker_failed";
        VoicevoxWorkerExited = "voicevox_worker_exited";
        VoicevoxWorkerStalled = "voicevox_worker_stalled";

        // In-app irodori-cpu's worker (ADR-031): Linux CPU-only Irodori-TTS v5 worker.
        IrodoriCpuWorkerFailed = "irodori_cpu_worker_failed";
        IrodoriCpuWorkerExited = "irodori_cpu_worker_exited";
        IrodoriCpuWorkerStalled = "irodori_cpu_worker_stalled";
        IrodoriCpuModelUnsupported = "irodori_cpu_model_unsupported";
        IrodoriCpuFastDecoderMissing = "irodori_cpu_fast_decoder_missing";
        IrodoriCpuPlatformUnsupported = "irodori_cpu_platform_unsupported";

        // An answer that is not audio the app can play.
        ExpectedPcm = "expected_pcm";
        TruncatedPcm = "truncated_pcm";
        TruncatedHttp = "truncated_http";
        EmptyPcm = "empty_pcm";
        InvalidWav = "invalid_wav";
        UnsupportedWav = "unsupported_wav";
        InvalidSampleRate = "invalid_sample_rate";
        AudioDurationLimit = "audio_duration_limit";

        // Audio that could not be played: the output's format changed, a write the output refused,
        // or no conversion to speak through.
        FormatChanged = "format_changed";
        OutputWriteInvalid = "output_write_invalid";
        ConversionUnavailable = "conversion_unavailable";

        // Why an utterance was cancelled (`CancelToken::cancel_with`).
        Cancelled = "cancelled";
        RequestTimeout = "request_timeout";
        SpeechExpired = "speech_expired";
        ServerUnavailable = "server_unavailable";

        // The status's codes of the failures that are not speech errors (`TtsError`).
        LanguageOrTextUnavailable = "language_or_text_unavailable";
        AudioOutputError = "audio_output_error";
    }
}

#[cfg(test)]
mod tests {
    use super::Code;

    #[test]
    fn every_code_is_found_by_its_wire_string() {
        for &code in Code::ALL {
            assert_eq!(Code::from_wire(code.as_str()), Some(code));
            assert_eq!(code.to_string(), code.as_str());
            assert!(!code.as_str().starts_with("http_"), "an HTTP status is not a row: {code}");
        }
        assert_eq!(Code::from_wire("http_503"), None);
        assert_eq!(Code::from_wire("anything"), None);
    }
}
