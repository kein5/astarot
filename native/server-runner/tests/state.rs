//! The names of the server states, which the core reports to the screens.

use astarot_server_runner::State;

#[test]
fn every_state_has_the_name_the_python_layer_used() {
    let names = [State::Stopped, State::Preparing, State::Ready, State::Stopping, State::Failed].map(State::name);
    assert_eq!(names, ["stopped", "preparing", "ready", "stopping", "failed"]);
}
