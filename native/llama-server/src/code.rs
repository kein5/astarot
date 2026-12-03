//! The codes of a llama.cpp server's own failures, in one table (#1350, #1796).
//!
//! A row gives the wire string a code goes by in a server's health and its end. The convention's
//! macro (`astarot_error_codes::code_table!`) builds [`Code`] and the lookup by wire string from
//! the same rows, so a server cannot fail with a code that has no row, and two codes cannot share
//! a wire string (the lookup's `match` would get an unreachable arm, which the macro denies).
//!
//! A code never carries what the server printed, the model's path, the key or any text
//! (`docs/spec/error-convention.md`).

astarot_error_codes::code_table! {
    /// One of a llama.cpp server's codes. The app maps it to a message; it never carries detail.
    pub enum Code {
        // A server that does not get ready: it cannot be launched, does not answer in time or as
        // llama.cpp answers, ends, cannot read its model, runs out of memory, or does not list
        // the device asked for.
        LlamaServerLaunchFailed = "llama_server_launch_failed";
        LlamaServerStartTimeout = "llama_server_start_timeout";
        LlamaServerReadiness = "llama_server_readiness";
        LlamaServerProtocol = "llama_server_protocol";
        LlamaServerExited = "llama_server_exited";
        /// The model file could not be read as a model.
        LlamaServerModelInvalid = "llama_server_model_invalid";
        LlamaServerOutOfMemory = "llama_server_out_of_memory";
        /// The device asked for is not one the server lists.
        LlamaServerDeviceMissing = "llama_server_device_missing";

        // A server that is not seen to end, and one started twice.
        LlamaServerCleanupUnconfirmed = "llama_server_cleanup_unconfirmed";
        LlamaServerSingleUse = "llama_server_single_use";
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
        assert_eq!(Code::from_wire("speech_server_exited"), None);
    }
}
