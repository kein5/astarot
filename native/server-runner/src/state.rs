//! The states a server goes through.

/// The state of one server, as its health reports it. The names are the ones the Python layer
/// used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Preparing,
    Ready,
    Stopping,
    Failed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Stopped => "stopped",
            State::Preparing => "preparing",
            State::Ready => "ready",
            State::Stopping => "stopping",
            State::Failed => "failed",
        }
    }
}
