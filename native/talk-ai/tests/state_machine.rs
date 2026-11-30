//! A Talk AI conversation against its definition, `tools/state_machines/talk-ai-conversation.toml`,
//! which `docs/spec/reference/state-machines.md` is drawn from (CT-05).
//!
//! Each transition of the definition has a driver here that takes a real `Conversation` from the
//! transition's `from` phase through its event, and answers the phases it saw before and after. The
//! test fails when the definition names a phase the code does not have or misses one it has, when a
//! transition has no driver or a driver no transition, and when a driver does not go from `from` to
//! `to`.

use std::collections::BTreeSet;

use astarot_talk_ai::conversation::{
    Answer, BYTES_PER_MS, Conversation, Effect, Event, Input, Phase, ProviderCommand, ProviderEvent, Status, TurnTaking,
};

const DEFINITION: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/state_machines/talk-ai-conversation.toml");
const ENDPOINT: &str = "[*]";

/// The name the definition gives each phase. The match makes a new phase fail to build until it is
/// named here and listed in `phases`.
fn name(phase: &Phase) -> &'static str {
    match phase {
        Phase::Opening { .. } => "Opening",
        Phase::Listening => "Listening",
        Phase::Answering(_) => "Answering",
        Phase::Stopped => "Stopped",
    }
}

fn phases() -> [Phase; 4] {
    [Phase::Opening { asked: false }, Phase::Listening, Phase::Answering(Answer::default()), Phase::Stopped]
}

/// The states, and (id, from, to) of each transition for each `from` it names.
fn definition() -> (BTreeSet<String>, Vec<(String, String, String)>) {
    let text = std::fs::read_to_string(DEFINITION).expect("the definition can be read");
    let table: toml::Table = text.parse().expect("the definition is TOML");
    let text_of = |value: &toml::Value| value.as_str().expect("a text").to_owned();
    let states = table["state"].as_array().expect("[[state]]").iter().map(|state| text_of(&state["id"])).collect();
    let mut transitions = Vec::new();
    for transition in table["transition"].as_array().expect("[[transition]]") {
        let sources = match &transition["from"] {
            toml::Value::Array(sources) => sources.iter().map(text_of).collect(),
            source => vec![text_of(source)],
        };
        for source in sources {
            transitions.push((text_of(&transition["id"]), source, text_of(&transition["to"])));
        }
    }
    (states, transitions)
}

fn event(event: ProviderEvent) -> Input {
    Input::Provider(event)
}

fn started(response: &str) -> Input {
    event(ProviderEvent::ResponseStarted { response_id: response.into() })
}

/// `ms` milliseconds of audio of `item` in `response`.
fn audio(response: &str, item: &str, ms: u64) -> Input {
    event(ProviderEvent::AudioDelta { response_id: response.into(), item_id: item.into(), pcm: vec![0; (ms * BYTES_PER_MS) as usize] })
}

fn opening() -> Conversation {
    Conversation::new(TurnTaking::App)
}

fn listening() -> Conversation {
    let mut conversation = opening();
    conversation.step(event(ProviderEvent::SessionOpened));
    conversation.step(event(ProviderEvent::SessionReady));
    assert_eq!(name(conversation.phase()), "Listening");
    conversation
}

/// Answering r1, of which 500 ms came and 100 ms were played.
fn answering() -> Conversation {
    let mut conversation = listening();
    conversation.step(started("r1"));
    conversation.step(audio("r1", "item_1", 500));
    conversation.step(Input::Played { item_id: "item_1".into(), ms: 100 });
    assert_eq!(name(conversation.phase()), "Answering");
    conversation
}

fn in_phase(name_of: &str) -> Conversation {
    match name_of {
        "Opening" => opening(),
        "Listening" => listening(),
        "Answering" => answering(),
        other => panic!("no conversation is set up in {other}"),
    }
}

fn phase(conversation: &Conversation) -> String {
    name(conversation.phase()).to_owned()
}

fn sent(effects: &[Effect]) -> Vec<ProviderCommand> {
    effects.iter().filter_map(|effect| if let Effect::Send(command) = effect { Some(command.clone()) } else { None }).collect()
}

type Driver = fn(&str) -> (String, String);

fn created(_: &str) -> (String, String) {
    (ENDPOINT.to_owned(), phase(&Conversation::new(TurnTaking::Service)))
}

fn send_settings(_: &str) -> (String, String) {
    let mut conversation = opening();
    let before = phase(&conversation);
    assert_eq!(conversation.step(event(ProviderEvent::SessionOpened)), vec![Effect::Send(ProviderCommand::UpdateSession)]);
    // The settings go once.
    assert!(conversation.step(event(ProviderEvent::SessionOpened)).is_empty());
    (before, phase(&conversation))
}

fn ready(_: &str) -> (String, String) {
    let mut conversation = opening();
    conversation.step(event(ProviderEvent::SessionOpened));
    let before = phase(&conversation);
    assert_eq!(conversation.step(event(ProviderEvent::SessionReady)), vec![Effect::Tell(Event::Ready)]);
    (before, phase(&conversation))
}

fn answer(_: &str) -> (String, String) {
    let mut conversation = listening();
    let before = phase(&conversation);
    conversation.step(started("r1"));
    // An answer whose start was not seen begins with its audio.
    let mut without_start = listening();
    without_start.step(audio("r2", "item_2", 40));
    assert_eq!(phase(&without_start), phase(&conversation));
    (before, phase(&conversation))
}

fn replace(_: &str) -> (String, String) {
    let mut conversation = answering();
    let before = phase(&conversation);
    let effects = conversation.step(started("r2"));
    assert!(effects.contains(&Effect::Tell(Event::StopPlayback)));
    assert_eq!(sent(&effects), vec![ProviderCommand::Truncate { item_id: "item_1".into(), played_ms: 100 }]);
    assert!(matches!(conversation.phase(), Phase::Answering(Answer { response_id, .. }) if response_id == "r2"));
    (before, phase(&conversation))
}

fn done(_: &str) -> (String, String) {
    let mut conversation = answering();
    let before = phase(&conversation);
    let effects = conversation.step(event(ProviderEvent::ResponseDone { response_id: "r1".into(), status: Status::Completed }));
    assert_eq!(effects, vec![Effect::Tell(Event::AnswerDone { status: Status::Completed })]);
    // Made, but not all played yet.
    assert_eq!(phase(&conversation), "Answering");
    conversation.step(Input::Played { item_id: "item_1".into(), ms: 500 });
    (before, phase(&conversation))
}

fn interrupt(_: &str) -> (String, String) {
    // The service stopped the answer itself: only the cut goes back.
    let mut by_service = answering();
    let effects = by_service.step(event(ProviderEvent::Interrupted));
    assert_eq!(sent(&effects), vec![ProviderCommand::Truncate { item_id: "item_1".into(), played_ms: 100 }]);
    assert_eq!(phase(&by_service), "Listening");
    // The app stopped it: the service is asked to stop making it too.
    let mut conversation = answering();
    let before = phase(&conversation);
    let effects = conversation.step(Input::Interrupt);
    assert!(effects.contains(&Effect::Tell(Event::StopPlayback)));
    assert_eq!(sent(&effects), vec![
        ProviderCommand::CancelResponse { response_id: "r1".into() },
        ProviderCommand::Truncate { item_id: "item_1".into(), played_ms: 100 },
    ]);
    (before, phase(&conversation))
}

fn stop(from: &str) -> (String, String) {
    let mut conversation = in_phase(from);
    let before = phase(&conversation);
    assert!(conversation.step(Input::Stop).is_empty());
    (before, phase(&conversation))
}

fn finished(_: &str) -> (String, String) {
    let mut conversation = answering();
    conversation.step(Input::Stop);
    let before = phase(&conversation);
    for input in [Input::Audio(vec![1, 2]), Input::Interrupt, started("r2"), event(ProviderEvent::SessionReady), Input::Stop] {
        assert!(conversation.step(input).is_empty());
        assert_eq!(phase(&conversation), before, "a stopped conversation does not change");
    }
    (before, ENDPOINT.to_owned())
}

const DRIVERS: [(&str, Driver); 9] = [
    ("created", created),
    ("send_settings", send_settings),
    ("ready", ready),
    ("answer", answer),
    ("replace", replace),
    ("done", done),
    ("interrupt", interrupt),
    ("stop", stop),
    ("finished", finished),
];

#[test]
fn the_definition_names_every_phase_of_the_code_and_no_other() {
    let (states, _) = definition();
    let code: BTreeSet<String> = phases().iter().map(|phase| name(phase).to_owned()).collect();
    assert_eq!(states, code);
}

#[test]
fn each_transition_of_the_definition_is_what_the_code_does() {
    let (_, transitions) = definition();
    let defined: BTreeSet<&str> = transitions.iter().map(|(id, _, _)| id.as_str()).collect();
    let driven: BTreeSet<&str> = DRIVERS.iter().map(|(id, _)| *id).collect();
    assert_eq!(defined, driven, "each transition has a driver and each driver a transition");
    for (id, from, to) in &transitions {
        let driver = DRIVERS.iter().find(|(name, _)| name == id).unwrap().1;
        assert_eq!(driver(from), (from.clone(), to.clone()), "the transition {id} from {from}");
    }
}
