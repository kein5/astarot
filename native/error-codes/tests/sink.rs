//! The process-wide sink for causes: a crate writes through it, the host decides where it goes.
//! One test, since the sink is the process's.

use astarot_error_codes::{CauseSink, Detail, DiagnosticCause, StderrSink, report_cause, set_cause_sink};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Lines(Mutex<Vec<String>>);

impl CauseSink for Lines {
    fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
        self.0.lock().unwrap().push(format!("{code}: {cause}"));
    }
}

#[test]
fn a_cause_goes_to_the_sink_the_host_set_last() {
    let cause = DiagnosticCause::new("speech_server.launch", "exited").with(Detail::ExitStatus(1));
    // Before the host sets one, a cause goes to standard error and nowhere else.
    report_cause("speech_server_exited", &cause);

    let first = Arc::new(Lines::default());
    set_cause_sink(first.clone());
    report_cause("speech_server_exited", &cause);
    let second = Arc::new(Lines::default());
    set_cause_sink(second.clone());
    report_cause("vc_worker_failed", &DiagnosticCause::new("voice_conversion.worker", "eof"));
    set_cause_sink(Arc::new(StderrSink));

    assert_eq!(*first.0.lock().unwrap(), ["speech_server_exited: speech_server.launch: exited (exit status 1)"]);
    assert_eq!(*second.0.lock().unwrap(), ["vc_worker_failed: voice_conversion.worker: eof"]);
}
