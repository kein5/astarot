//! The codes of the speech.cpp servers' own failures, in one table (#1350, #1796).
//!
//! A row gives the wire string a code goes by in a server's health, the core's answers, the
//! failure reports and the logs: the same strings the Python layer used. The convention's macro
//! (`astarot_error_codes::code_table!`) builds [`Code`] and the lookup by wire string from the
//! same rows, so a server cannot fail with a code that has no row, and two codes cannot share a
//! wire string (the lookup's `match` would get an unreachable arm, which the macro denies).
//!
//! A code never carries what the server printed, a model path, text or audio
//! (`docs/spec/error-convention.md`). Which file a run could not read is
//! [`crate::Health::unreadable`], beside [`Code::SpeechServerModelUnreadable`].

astarot_error_codes::code_table! {
    /// One of the speech.cpp servers' codes. The app maps it to a message; it never carries
    /// detail.
    pub enum Code {
        // A start that cannot begin: the bundle, the settings or the model files, a profile that
        // is not one, a server started twice.
        SpeechBundleMissingOrInvalid = "speech_bundle_missing_or_invalid";
        SpeechServerSettingsInvalid = "speech_server_settings_invalid";
        SpeechServerModelInvalid = "speech_server_model_invalid";
        SpeechServerProfileInvalid = "speech_server_profile_invalid";
        SpeechServerSingleUse = "speech_server_single_use";

        // A server that does not get ready: it does not answer in time or as speech.cpp answers,
        // its model does not do the profile's task, or it cannot read a model file.
        SpeechServerStartTimeout = "speech_server_start_timeout";
        SpeechServerReadiness = "speech_server_readiness";
        SpeechServerModelTasks = "speech_server_model_tasks";
        /// speech.cpp could not read one of the model files it was given (its `model_file`
        /// failure): the file is not GGUF, or is shorter than its header says (#517). Which file
        /// it was is [`crate::Health::unreadable`]; a download of the file again is the fix when
        /// it came from the catalog.
        SpeechServerModelUnreadable = "speech_server_model_unreadable";
        /// A `model_file` failure for a file that a later release of speech.cpp reads ("which
        /// speech.cpp 0.16.0 and later read"): a model for a newer version of the app, not a
        /// damaged file (#2006). A download of it again does not help; a newer version of the
        /// app or another file does. It names no file, and no download is marked for it.
        SpeechServerModelTooNew = "speech_server_model_too_new";
        /// A `model_file` failure for a kind of model this speech.cpp does not run: a model
        /// family this build does not have ("which this build of speech.cpp does not run"), or a
        /// GGUF file of another program ("speech.cpp reads only its own files") (#2006). Another
        /// file is the fix; a later version of the app helps only when its speech.cpp runs that
        /// family. It names no file, and no download is marked for it.
        SpeechServerModelUnsupported = "speech_server_model_unsupported";
        SpeechServerProtocol = "speech_server_protocol";

        // A server that ends or cannot run: it exits, runs out of memory, cannot use its device
        // or the Vulkan loader, or cannot be launched; its end is not confirmed, or its owner's
        // hook for the end failed.
        SpeechServerExited = "speech_server_exited";
        SpeechServerOutOfMemory = "speech_server_out_of_memory";
        SpeechServerDeviceFailed = "speech_server_device_failed";
        SpeechServerVulkanMissing = "speech_server_vulkan_missing";
        SpeechServerLaunchFailed = "speech_server_launch_failed";
        SpeechServerCleanupUnconfirmed = "speech_server_cleanup_unconfirmed";
        SpeechServerNotificationFailed = "speech_server_notification_failed";

        // Low latency speech: it needs Irodori on a GPU, its standby can fail, and a standby
        // starts once.
        SpeechServerLowLatencyRequiresGpuIrodori = "speech_server_low_latency_requires_gpu_irodori";
        SpeechServerLowLatencyFailed = "speech_server_low_latency_failed";
        LowLatencySingleUse = "low_latency_single_use";

        // A server that is not there to use, and the refusals of a start: the hub is closed, a
        // newer start or stop came first, or the server is still stopping.
        SpeechServerNotReady = "speech_server_not_ready";
        SpeechServerClosed = "speech_server_closed";
        SpeechServerStaleStart = "speech_server_stale_start";
        SpeechServerBusy = "speech_server_busy";

        /// A notice, not a failure: "auto" runs on the CPU build because the Vulkan build did not
        /// start on this PC (Linux, both builds bundled).
        SpeechServerCpuFallback = "speech_server_cpu_fallback";
    }
}

#[cfg(test)]
mod tests {
    use super::Code;

    #[test]
    fn every_code_comes_back_from_its_wire_string() {
        for &code in Code::ALL {
            assert_eq!(Code::from_wire(code.as_str()), Some(code), "{code}");
        }
        assert_eq!(Code::from_wire("speech_server_failed_other"), None);
    }
}
