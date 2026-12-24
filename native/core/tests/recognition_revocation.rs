//! What recognition had heard but not yet delivered when it stopped (#278, carried over from
//! #285's message sending): a recognised utterance waits in translation, then the user turns the
//! switch off, a device is lost or its reads fail, the device moves, the settings pause
//! recognition or realtime recognition takes the microphone over. Turning off and a failure drop
//! it everywhere; a pause, a move and the hand-over keep it.
//!
//! The behaviours are those of [`src-python/test/test_message_delivery_revocation.py`]
//! (`disable_during_translation_drops_all_outputs_but_keeps_typed_chat`,
//! `user_off_while_settings_paused_revokes_inflight_delivery`,
//! `internal_pause_preserves_inflight_legacy_delivery`, `error_disable_revokes_before_cleanup`,
//! `realtime_toggle_off_revokes_source_but_settings_pause_keeps_epoch`,
//! `terminal_realtime_failure_only_revokes_its_current_owner`, and the VRChat mute:
//! `legacy_mute_during_translation_revokes_every_output`,
//! `realtime_mute_during_translation_revokes_every_late_output`,
//! `mic_mute_does_not_revoke_other_sources`, `vrc_mute_sync_off_leaves_mic_delivery_unchanged`,
//! `realtime_muted_captions_and_new_results_after_unmute`). Text admitted before a mute stays
//! undelivered once the mute is lifted (decision 55 of `docs/records/core-integration.md`), and
//! so is what the recognition service is asked about, or what waits to be asked about, when the
//! mute comes; what waits is not sent to the service at all (RR-02, #1999).
//! Closing Settings after mute sync was lost does not turn Mic input on again (#1999).
//! The translation is DeepL on `FakeProviders`, held until the test releases it; recognition is
//! `common::fake_asr` with the devices of `common::fake_capture`, and OSC is `common::fake_osc`.
//!
//! [`src-python/test/test_message_delivery_revocation.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_message_delivery_revocation.py

mod common;

use common::fake_asr::{FakeAsr, KEY, RealtimeFault};
use common::fake_audio::{FakeAudio, windows};
use common::fake_capture::{FakeCapture, quiet, speech};
use common::net::eventually;
use common::{Setup, Ui};
use serde_json::{Value, json};
use std::net::UdpSocket;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use astarot_adapters::osc::{OscArg, PARAMETER_MUTE_SELF, decode_packet};
use astarot_audio_routing::manager::Topology;
use astarot_core::config::Platform;
use astarot_core::controller::RealtimeLimits;
use astarot_translation::fake::FakeProviders;
use astarot_transcription::capture::Source;

/// VRChat on this PC: OSCQuery runs (the fake link has no mDNS), which mute sync needs.
const VRCHAT: &str = "127.0.0.1";
const TRANSLATE: &str = "/deepl-free/v2/translate";

fn deepl_key() -> String {
    format!("{}:fx", "d".repeat(36))
}

struct Run {
    ui: Ui,
    capture: FakeCapture,
    asr: FakeAsr,
    audio: FakeAudio,
    providers: FakeProviders,
    chatbox: UdpSocket,
    osc: common::fake_osc::Opened,
    /// Releases the translation the test holds.
    release: Mutex<Option<Sender<()>>>,
}

fn start(platform: Platform, saved: Value) -> Run {
    start_with(platform, saved, RealtimeLimits::default())
}

fn start_with(platform: Platform, saved: Value, realtime_limits: RealtimeLimits) -> Run {
    let asr = FakeAsr::start();
    let providers = FakeProviders::start();
    providers.key("/deepl-free", &deepl_key());
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let audio = FakeAudio::with(windows(&[("Mic A", "{a}"), ("Mic B", "{b}")], Some("{a}"), &[("Speakers", "{s}")], Some("{s}")));
    let chatbox = UdpSocket::bind((VRCHAT, 0)).unwrap();
    let mut saved = saved;
    for (key, value) in [
        ("OSC_IP_ADDRESS", json!(VRCHAT)),
        ("OSC_PORT", json!(chatbox.local_addr().unwrap().port())),
        ("LOGGER_FEATURE", json!(true)),
        // The user has turned "Send message to VRChat" on: what was heard is checked in the chat box.
        ("SEND_MESSAGE_TO_VRC", json!(true)),
        // Received speech goes to the chat box too, so that both sources can be checked there.
        ("SEND_RECEIVED_MESSAGE_TO_VRC", json!(true)),
        ("AUTH_KEYS", json!({ "DeepL_API": deepl_key() })),
        ("SELECTED_TRANSCRIPTION_ENGINE", json!("OpenAI_Whisper")),
        ("TRANSCRIPTION_AUTH_KEYS", json!({ "Groq_Whisper": null, "OpenAI_Whisper": KEY, "Custom_Whisper": null, "Deepgram": null })),
    ] {
        if saved.get(key).is_none() {
            saved[key] = value;
        }
    }
    let (osc, opened) = common::fake_osc::factory(false);
    let services = Setup::default().services.with(|s| {
        s.adapters.osc = osc;
        s.audio = audio.platform();
        s.transcription.capture = capture.factory();
        s.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at(&asr.base());
        s.translation.endpoints = astarot_translation::providers::Endpoints::all_at(&providers.url());
        s.transcription.realtime_limits = realtime_limits;
    });
    let ui = Ui::with(Setup { saved: Some(saved), services, platform, ..Setup::default() });
    ui.ready();
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    Run { ui, capture, asr, audio, providers, chatbox, osc: opened, release: Mutex::new(None) }
}

/// Waits up to 10 s for `condition`: a few seconds of audio play in real time, also on a slow
/// runner.
fn within(what: &str, mut condition: impl FnMut() -> bool, explain: impl Fn() -> String) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "{what} did not happen within 10 s; {}", explain());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The recognition switch of a source and the message it delivers.
fn switch(source: Source) -> (&'static str, &'static str) {
    match source {
        Source::Mic => ("transcription_send", "/run/transcription_send_mic_message"),
        Source::Speaker => ("transcription_receive", "/run/transcription_receive_speaker_message"),
    }
}

impl Run {
    /// Turns VRChat mic mute sync on; it needs OSCQuery, which starts in the background.
    fn mute_sync(&self) {
        assert_eq!(self.ui.wait_endpoint(0, "/run/enable_osc_query")["result"]["data"], true);
        assert_eq!(self.ui.ok("/set/enable/vrc_mic_mute_sync", None), true);
    }

    /// VRChat says the user is muted; an unmute is confirmed by OSCQuery, as VRChat does.
    fn vrchat_mutes(&self, muted: bool) {
        let osc = self.osc.last();
        *osc.mute.lock().unwrap() = Some(muted);
        osc.vrchat_sends(PARAMETER_MUTE_SELF, vec![OscArg::Bool(muted)]);
    }

    /// VRChat unmutes the user, which OSCQuery confirms; returns once the microphone is heard
    /// again. The volume meter must be on: it reports nothing while the microphone is held back.
    fn vrchat_unmutes(&self) {
        let osc = self.osc.last();
        let asked = osc.mute_queries.load(std::sync::atomic::Ordering::SeqCst);
        self.vrchat_mutes(false);
        eventually("the unmute is confirmed", || osc.mute_queries.load(std::sync::atomic::Ordering::SeqCst) > asked);
        // A level from a piece of audio heard before the mute can still be on its way; the
        // second is heard after the unmute.
        let mark = self.ui.lines().len();
        eventually("the microphone is heard again", || self.ui.on(mark, "/run/check_mic_volume").len() >= 2);
    }

    /// Holds the recognition service's answer to the next request until the returned sender
    /// sends.
    fn hold_the_engine(&self) -> Sender<()> {
        let (answer, gate) = channel();
        *self.asr.behaviour.transcription_gate.lock().unwrap() = Some(gate);
        answer
    }

    /// Waits until the recognition service has been asked `count` times in all.
    fn engine_asked(&self, count: usize) {
        within(
            "the recognition service is asked",
            || self.asr.fields.lock().unwrap().len() >= count,
            || format!("asked {} times", self.asr.fields.lock().unwrap().len()),
        );
    }

    /// Waits until the volume meter has reported, after `mark`, a sound after quiet twice.
    fn meter_heard_two_sounds(&self, mark: usize) {
        let levels = || -> Vec<u64> { self.ui.on(mark, "/run/check_mic_volume").iter().filter_map(|l| l["result"].as_u64()).collect() };
        within(
            "the volume meter reports both sounds",
            || levels().windows(2).filter(|pair| pair[0] == 0 && pair[1] > 0).count() >= 2,
            || format!("levels {:?}", levels()),
        );
    }

    /// VRChat mutes and unmutes the user; returns once the unmute is confirmed and applied.
    fn vrchat_mutes_and_unmutes(&self) {
        self.vrchat_mutes(true);
        let osc = self.osc.last();
        let asked = osc.mute_queries.load(std::sync::atomic::Ordering::SeqCst);
        self.vrchat_mutes(false);
        eventually("the unmute is confirmed", || osc.mute_queries.load(std::sync::atomic::Ordering::SeqCst) > asked);
        // The confirmed state is applied under the mute lock right after the query.
        std::thread::sleep(Duration::from_millis(100));
    }

    /// Holds every translation until [`Run::release`].
    fn hold(&self) {
        let (release, held) = channel::<()>();
        let held = Mutex::new(held);
        self.providers.reply(move |_, _, _| {
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
            None
        });
        *self.release.lock().unwrap() = Some(release);
    }

    /// Lets the held translation finish, and every later one at once.
    fn release(&self) {
        if let Some(release) = self.release.lock().unwrap().take() {
            let _ = release.send(());
        }
    }

    /// Hears an utterance on `source` and waits until its text is being translated.
    fn heard_and_translating(&self, source: Source) {
        let before = self.providers.seen_under(TRANSLATE).len();
        self.capture.hear(source, &[speech(900), quiet(1200)]);
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.providers.seen_under(TRANSLATE).len() == before {
            assert!(Instant::now() < deadline, "the recognised text was never translated");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn chatbox_text(&self, wait: Duration) -> Option<String> {
        self.chatbox.set_read_timeout(Some(wait)).unwrap();
        let mut buffer = [0u8; 4096];
        loop {
            let (size, _) = self.chatbox.recv_from(&mut buffer).ok()?;
            for message in decode_packet(&buffer[..size]).unwrap() {
                if let ("/chatbox/input", Some(OscArg::String(text))) = (message.address.as_str(), message.args.first()) {
                    return Some(text.clone());
                }
            }
        }
    }

    fn conversation_log(&self) -> String {
        let mut text = String::new();
        for entry in std::fs::read_dir(self.ui.dir.join("logs")).unwrap().flatten() {
            if entry.file_name().to_string_lossy().starts_with("20") {
                text.push_str(&std::fs::read_to_string(entry.path()).unwrap_or_default());
            }
        }
        text
    }

    /// Nothing of the held utterance reached the UI, the chat box or the conversation log.
    fn delivered_nothing(&self, mark: usize, source: Source) {
        let (_, message) = switch(source);
        std::thread::sleep(Duration::from_millis(500));
        assert!(self.ui.on(mark, message).is_empty(), "the UI got it");
        assert!(self.chatbox_text(Duration::from_millis(300)).is_none(), "the chat box got it");
        assert!(!self.conversation_log().contains("こんにちは"), "the conversation log got it");
    }

    /// The held utterance reached the UI and the chat box.
    fn delivered(&self, mark: usize, source: Source) {
        self.delivered_text(mark, source, "こんにちは");
    }

    fn delivered_text(&self, mark: usize, source: Source, text: &str) {
        let (_, message) = switch(source);
        assert_eq!(self.ui.wait_endpoint(mark, message)["result"]["original"]["message"], text);
        let sent = self.chatbox_text(Duration::from_secs(5)).expect("the chat box got nothing");
        assert!(sent.contains(text), "{sent}");
    }
}

#[test]
fn turning_recognition_off_while_its_text_is_translated_drops_it_but_not_typed_chat() {
    for source in [Source::Mic, Source::Speaker] {
        let run = start(Platform::Windows, json!({}));
        let (name, _) = switch(source);
        assert_eq!(run.ui.ok(&format!("/set/enable/{name}"), None), true);
        run.hold();
        let mark = run.ui.lines().len();
        run.heard_and_translating(source);
        assert_eq!(run.ui.ok(&format!("/set/disable/{name}"), None), false);
        // Turning it on again does not bring the old utterance back.
        assert_eq!(run.ui.ok(&format!("/set/enable/{name}"), None), true);
        run.release();
        run.delivered_nothing(mark, source);

        // Typed chat is not recognition: it still goes out.
        run.ui.ok("/run/send_message_box", Some(json!({ "id": "c-1", "message": "打ったチャット" })));
        let sent = run.chatbox_text(Duration::from_secs(5)).expect("the typed chat was not sent");
        assert!(sent.contains("打ったチャット"), "{sent}");
        // And the source hears again. The repeat check counted the dropped utterance when it
        // was admitted (as Python did), so the next one says something else.
        *run.asr.behaviour.text.lock().unwrap() = "また話した".into();
        let mark = run.ui.lines().len();
        run.capture.hear(source, &[speech(900), quiet(1200)]);
        run.delivered_text(mark, source, "また話した");
        run.ui.stop();
    }
}

#[test]
fn a_settings_pause_keeps_what_was_heard_and_turning_off_after_it_drops_it() {
    for source in [Source::Mic, Source::Speaker] {
        let (name, _) = switch(source);
        // The settings page pauses recognition while it is open: what was already heard is sent.
        let run = start(Platform::Windows, json!({}));
        assert_eq!(run.ui.ok(&format!("/set/enable/{name}"), None), true);
        run.hold();
        let mark = run.ui.lines().len();
        run.heard_and_translating(source);
        assert_eq!(run.ui.ok(&format!("/set/disable/{name}"), Some(json!({ "reason": "settings_pause" }))), false);
        run.release();
        run.delivered(mark, source);
        run.ui.stop();

        // The user turns it off for good while it is paused: dropped.
        let run = start(Platform::Windows, json!({}));
        assert_eq!(run.ui.ok(&format!("/set/enable/{name}"), None), true);
        run.hold();
        let mark = run.ui.lines().len();
        run.heard_and_translating(source);
        run.ui.ok(&format!("/set/disable/{name}"), Some(json!({ "reason": "settings_pause" })));
        run.ui.ok(&format!("/set/disable/{name}"), None);
        run.release();
        run.delivered_nothing(mark, source);
        run.ui.stop();
    }
}

/// #1999 (decision set 242, item 5): Settings pauses the switches while it is open and resumes
/// them as it closes. Losing mute sync meanwhile (Settings sends OSC to another PC) stops Mic input
/// as it does while Mic input runs, and the user is told so: closing Settings does not turn it on
/// again. The resume answers off and opens nothing, and Mic input turned on again after that
/// runs. Listening, which mute sync does not touch, is resumed. Both on the recorder (Windows) and
/// on realtime recognition (Linux).
#[test]
fn closing_settings_after_mute_sync_was_lost_does_not_resume_mic_input() {
    let pause = json!({ "reason": "settings_pause" });
    let resume = json!({ "reason": "settings_resume" });
    for (platform, realtime_recognition) in [(Platform::Windows, false), (Platform::Linux, true)] {
        let run = start(platform, json!({}));
        if realtime_recognition {
            run.ui.ok("/set/data/realtime_asr_settings", Some(realtime(&run.asr)));
        }
        run.mute_sync();
        for (name, _) in [switch(Source::Mic), switch(Source::Speaker)] {
            assert_eq!(run.ui.ok(&format!("/set/enable/{name}"), None), true);
        }
        eventually("both sources record", || run.capture.running(Source::Mic) == 1 && run.capture.running(Source::Speaker) == 1);
        for (name, _) in [switch(Source::Mic), switch(Source::Speaker)] {
            assert_eq!(run.ui.ok(&format!("/set/disable/{name}"), Some(pause.clone())), false);
        }
        eventually("the pause closes the microphone", || run.capture.running(Source::Mic) == 0);
        let generation = || run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["generation"].clone();
        let paused = generation();

        let mark = run.ui.lines().len();
        run.ui.ok("/set/data/osc_ip_address", Some(json!("127.0.0.3")));
        let told = run.ui.wait_endpoint(mark, "/run/enable_osc_query");
        assert_eq!(told["result"]["microphone_stopped"], true, "{told}");
        if realtime_recognition {
            // The loss stops realtime recognition as the user's off does, on a thread of its own.
            eventually("the loss's stop", || generation() != paused);
        }

        let answer = run.ui.ok("/set/enable/transcription_send", Some(resume.clone()));
        assert_eq!(answer, false, "closing Settings turned Mic input on again (realtime: {realtime_recognition})");
        assert_eq!(run.ui.ok("/set/enable/transcription_receive", Some(resume.clone())), true, "Listening resumes");
        eventually("Listening records", || run.capture.running(Source::Speaker) == 1);
        assert_eq!(run.capture.running(Source::Mic), 0, "the resume opened the microphone (realtime: {realtime_recognition})");

        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true, "the user turns Mic input on");
        eventually("the microphone records", || run.capture.running(Source::Mic) == 1);
        run.ui.stop();
    }
}

/// On Linux, where realtime recognition runs Mic input: Settings opened while Mic input ran,
/// and mute sync was lost, which stopped it again.
fn mic_input_paused_and_lost() -> Run {
    let run = start(Platform::Linux, json!({}));
    run.ui.ok("/set/data/realtime_asr_settings", Some(realtime(&run.asr)));
    run.mute_sync();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the microphone records", || run.capture.running(Source::Mic) == 1);
    assert_eq!(run.ui.ok("/set/disable/transcription_send", Some(json!({ "reason": "settings_pause" }))), false);
    eventually("the pause closes the microphone", || run.capture.running(Source::Mic) == 0);
    let generation = || run.ui.ok("/get/data/realtime_asr_state", None)["mic"]["generation"].clone();
    let paused = generation();
    let mark = run.ui.lines().len();
    run.ui.ok("/set/data/osc_ip_address", Some(json!("127.0.0.3")));
    assert_eq!(run.ui.wait_endpoint(mark, "/run/enable_osc_query")["result"]["microphone_stopped"], true);
    eventually("the loss's stop", || generation() != paused);
    run
}

#[test]
fn a_start_of_mic_input_that_failed_after_mute_sync_was_lost_does_not_let_settings_resume_it() {
    let run = mic_input_paused_and_lost();
    // An ON from elsewhere while Settings is open finds no microphone.
    run.capture.set_default(Source::Mic, None);
    let answer = run.ui.request("/set/enable/transcription_send", None);
    assert_eq!(answer["status"], 400, "{answer}");
    run.capture.set_default(Source::Mic, Some("alsa.mic"));
    let answer = run.ui.ok("/set/enable/transcription_send", Some(json!({ "reason": "settings_resume" })));
    assert_eq!(answer, false, "the failed start let closing Settings turn Mic input on again");
    assert_eq!(run.capture.running(Source::Mic), 0, "the resume opened the microphone");
    run.ui.stop();
}

#[test]
fn settings_resume_decline_still_precedes_unselected_engine_refusal_on_linux() {
    let run = mic_input_paused_and_lost();
    run.ui.backend.core().config().write_json(astarot_core::config::keys::SELECTED_TRANSCRIPTION_ENGINE, Value::Null).unwrap();
    // Closing Settings after mute-sync loss declines cleanly (200 false), before checking engine selection.
    let resumed = run.ui.request("/set/enable/transcription_send", Some(json!({ "reason": "settings_resume" })));
    assert_eq!(resumed["status"], 200, "{resumed}");
    assert_eq!(resumed["result"], false, "{resumed}");
    // A manual turn-on without an engine is refused with 400 TRANSCRIPTION_ENGINE_NOT_SELECTED.
    let manual = run.ui.request("/set/enable/transcription_send", None);
    assert_eq!(manual["status"], 400, "{manual}");
    assert_eq!(manual["result"]["error_code"], "TRANSCRIPTION_ENGINE_NOT_SELECTED", "{manual}");
    run.ui.stop();
}

#[test]
fn a_start_on_the_settings_page_after_mute_sync_was_lost_turns_mic_input_on() {
    let pause = json!({ "reason": "settings_pause" });
    let resume = json!({ "reason": "settings_resume" });
    let run = mic_input_paused_and_lost();
    let state = run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!(state["mic"]["requested"], true);
    eventually("the microphone records", || run.capture.running(Source::Mic) == 1);
    // The switch shows the page's session, and the start counts as the user's ON: closing Settings
    // keeps it on, and so does closing Settings the next time.
    assert_eq!(run.ui.ok("/set/enable/transcription_send", Some(resume.clone())), true, "the page's session ran, and the switch said off");
    assert_eq!(run.capture.running(Source::Mic), 1);
    assert_eq!(run.ui.ok("/set/disable/transcription_send", Some(pause)), false);
    eventually("the pause closes the microphone", || run.capture.running(Source::Mic) == 0);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", Some(resume)), true, "the resume after the page's start was declined");
    eventually("the microphone records", || run.capture.running(Source::Mic) == 1);
    run.ui.stop();
}

#[test]
fn a_start_on_the_settings_page_does_not_turn_the_recorder_on_again_after_mute_sync_was_lost() {
    // On Windows with a cloud engine, Mic input's switch runs the recorder, and the page's
    // session is not the switch's.
    let run = start(Platform::Windows, json!({}));
    run.ui.ok("/set/data/realtime_asr_settings", Some(realtime(&run.asr)));
    run.mute_sync();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the microphone records", || run.capture.running(Source::Mic) == 1);
    assert_eq!(run.ui.ok("/set/disable/transcription_send", Some(json!({ "reason": "settings_pause" }))), false);
    eventually("the pause closes the microphone", || run.capture.running(Source::Mic) == 0);
    let mark = run.ui.lines().len();
    run.ui.ok("/set/data/osc_ip_address", Some(json!("127.0.0.3")));
    assert_eq!(run.ui.wait_endpoint(mark, "/run/enable_osc_query")["result"]["microphone_stopped"], true);
    let state = run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!(state["mic"]["requested"], true);
    let answer = run.ui.ok("/set/enable/transcription_send", Some(json!({ "reason": "settings_resume" })));
    assert_eq!(answer, false, "the page's start let closing Settings turn the recorder on again");
    run.ui.stop();
}

/// A failing engine takes the path of a failing read (`recorder_failed`). It cannot fail while
/// an utterance is translated: the recognizer delivers on its own thread, one at a time, as
/// Python's transcriber did.
#[test]
fn a_lost_device_or_a_failing_read_drops_what_was_heard() {
    // The last microphone is unplugged.
    let run = start(Platform::Windows, json!({}));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.hold();
    let mark = run.ui.lines().len();
    run.heard_and_translating(Source::Mic);
    // Unplugged: the list loses it and its reads fail, as a real device does.
    run.audio.set(windows(&[], None, &[("Speakers", "{s}")], Some("{s}")));
    run.capture.break_device(Source::Mic);
    run.audio.event(Topology::DeviceChanged);
    run.ui.wait_endpoint(mark, "/set/disable/transcription_send");
    run.release();
    run.delivered_nothing(mark, Source::Mic);
    run.ui.stop();

    // The last speaker is unplugged.
    let run = start(Platform::Windows, json!({}));
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    run.hold();
    let mark = run.ui.lines().len();
    run.heard_and_translating(Source::Speaker);
    run.audio.set(windows(&[("Mic A", "{a}"), ("Mic B", "{b}")], Some("{a}"), &[], None));
    run.capture.break_device(Source::Speaker);
    run.audio.event(Topology::DeviceChanged);
    run.ui.wait_endpoint(mark, "/set/disable/transcription_receive");
    run.release();
    run.delivered_nothing(mark, Source::Speaker);
    run.ui.stop();

    // The device is still listed but its reads fail.
    for source in [Source::Mic, Source::Speaker] {
        let (name, _) = switch(source);
        let run = start(Platform::Windows, json!({}));
        assert_eq!(run.ui.ok(&format!("/set/enable/{name}"), None), true);
        run.hold();
        let mark = run.ui.lines().len();
        run.heard_and_translating(source);
        run.capture.break_device(source);
        assert_eq!(run.ui.wait_endpoint(mark, "/run/transcription_recognition_error")["result"]["error_code"], "AUDIO_READ_ERROR");
        run.release();
        run.delivered_nothing(mark, source);
        run.ui.stop();
    }
}

#[test]
fn a_vrchat_mute_while_the_microphone_text_is_translated_drops_it_but_not_typed_chat() {
    // `legacy_mute_during_translation_revokes_every_output`: with mute sync on, the user mutes in
    // VRChat while what the microphone heard is translated. It goes nowhere, also when the mute
    // is lifted before the translation ends (decision 55, `resume=True`).
    for resume in [false, true] {
        let run = start(Platform::Windows, json!({}));
        run.mute_sync();
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        run.hold();
        let mark = run.ui.lines().len();
        run.heard_and_translating(Source::Mic);
        if resume {
            run.vrchat_mutes_and_unmutes();
        } else {
            run.vrchat_mutes(true);
        }
        run.release();
        run.delivered_nothing(mark, Source::Mic);
        if resume {
            // What the microphone hears after the unmute goes out again.
            *run.asr.behaviour.text.lock().unwrap() = "また話した".into();
            let mark = run.ui.lines().len();
            run.capture.hear(Source::Mic, &[speech(900), quiet(1200)]);
            run.delivered_text(mark, Source::Mic, "また話した");
            run.ui.stop();
        } else {
            typed_chat_goes_out_while_muted(run);
        }
    }
}

/// `mic_mute_does_not_revoke_other_sources[chat]`: typed chat still goes out while muted.
fn typed_chat_goes_out_while_muted(run: Run) {

    run.ui.ok("/run/send_message_box", Some(json!({ "id": "c-1", "message": "打ったチャット" })));
    let sent = run.chatbox_text(Duration::from_secs(5)).expect("the typed chat was not sent");
    assert!(sent.contains("打ったチャット"), "{sent}");
    run.ui.stop();
}

#[test]
fn a_vrchat_mute_leaves_what_the_speaker_heard() {
    // `mic_mute_does_not_revoke_other_sources[speaker]`: the mute holds back the microphone only.
    let run = start(Platform::Windows, json!({}));
    run.mute_sync();
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    run.hold();
    let mark = run.ui.lines().len();
    run.heard_and_translating(Source::Speaker);
    run.vrchat_mutes(true);
    run.release();
    run.delivered(mark, Source::Speaker);
    run.ui.stop();
}

#[test]
fn without_mute_sync_a_vrchat_mute_leaves_the_microphone_text() {
    // `vrc_mute_sync_off_leaves_mic_delivery_unchanged`: mute sync is off (the default).
    let run = start(Platform::Windows, json!({}));
    assert_eq!(run.ui.wait_endpoint(0, "/run/enable_osc_query")["result"]["data"], true);
    assert_eq!(run.ui.ok("/get/data/vrc_mic_mute_sync", None), false);
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.hold();
    let mark = run.ui.lines().len();
    run.heard_and_translating(Source::Mic);
    run.vrchat_mutes(true);
    run.release();
    run.delivered(mark, Source::Mic);
    run.ui.stop();
}

/// Mute sync on, Mic input and its volume meter on: the meter tells when the microphone is heard.
fn listening_with_mute_sync() -> Run {
    let run = start(Platform::Windows, json!({}));
    run.mute_sync();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    assert_eq!(run.ui.ok("/set/enable/check_mic_threshold", None), true);
    run
}

/// The microphone's next utterance after the unmute goes out. The transcription thread takes
/// utterances in order, so whatever came before it has been handled by then.
fn heard_after_the_unmute(run: &Run, mark: usize) {
    *run.asr.behaviour.text.lock().unwrap() = "また話した".into();
    run.capture.hear(Source::Mic, &[speech(900), quiet(1200)]);
    let (_, message) = switch(Source::Mic);
    run.ui.wait_from(mark, "the utterance after the unmute", |l| {
        l["endpoint"] == message && l["result"]["original"]["message"] == "また話した"
    });
}

/// What was heard before the mute reached neither the UI, the chat box nor the conversation log.
fn nothing_from_before_the_mute_went_out(run: &Run, mark: usize) {
    let (_, message) = switch(Source::Mic);
    let delivered: Vec<Value> = run.ui.on(mark, message).iter().map(|l| l["result"]["original"]["message"].clone()).collect();
    assert_eq!(delivered, [json!("また話した")], "what was heard before the mute went out");
    let sent = run.chatbox_text(Duration::from_secs(5)).expect("the chat box got nothing");
    assert!(sent.contains("また話した"), "the chat box got what was heard before the mute first: {sent}");
    assert!(!run.conversation_log().contains("こんにちは"), "the conversation log got what was heard before the mute");
}

#[test]
fn a_vrchat_mute_while_the_engine_is_asked_drops_what_it_answers() {
    // RR-02 (#1999): VRChat mutes and unmutes the user while the recognition service is asked
    // about what they said before. The answer comes after the unmute and goes nowhere: the
    // transcript keeps the delivery epoch its audio was heard in, which the mute revoked. Before,
    // its guard was made when the answer came, with the epoch after the mute.
    let run = listening_with_mute_sync();
    let answer = run.hold_the_engine();
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(900), quiet(1200)]);
    run.engine_asked(1);
    run.vrchat_mutes(true);
    run.vrchat_unmutes();
    answer.send(()).unwrap();
    heard_after_the_unmute(&run, mark);
    nothing_from_before_the_mute_went_out(&run, mark);
    run.ui.stop();
}

#[test]
fn what_the_microphone_heard_before_a_vrchat_mute_is_not_sent_to_the_engine() {
    // RR-02 (#1999): while the recognition service is asked about one utterance, the user says a
    // second one, which waits in the recorder's queue, and then VRChat mutes them. The second is
    // not sent to the service, during the mute or after it. Before, it was sent as soon as the
    // first answer came, during the mute.
    let run = listening_with_mute_sync();
    let answer = run.hold_the_engine();
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(900), quiet(1200)]);
    run.engine_asked(1);
    // The second utterance, then a sound too short to be one: once the meter has reported that
    // sound, the recorder has queued the second.
    let heard = run.ui.lines().len();
    run.capture.hear(Source::Mic, &[speech(900), quiet(1200), speech(100)]);
    run.meter_heard_two_sounds(heard);
    run.vrchat_mutes(true);
    answer.send(()).unwrap();
    run.vrchat_unmutes();
    heard_after_the_unmute(&run, mark);
    // Asked about: the first utterance and the one after the unmute.
    assert_eq!(run.asr.fields.lock().unwrap().len(), 2, "the utterance queued before the mute was sent to the service");
    nothing_from_before_the_mute_went_out(&run, mark);
    run.ui.stop();
}

#[test]
fn a_device_that_does_not_open_at_the_start_drops_nothing_heard_before() {
    // `error_disable_revokes_before_cleanup[start_refused]`: after a settings pause, the switch
    // is turned on again and no device opens; what the pause kept is dropped with it.
    let run = start(Platform::Windows, json!({}));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.hold();
    let mark = run.ui.lines().len();
    run.heard_and_translating(Source::Mic);
    run.ui.ok("/set/disable/transcription_send", Some(json!({ "reason": "settings_pause" })));
    run.capture.refuse("{a}");
    run.capture.refuse("{b}");
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), false);
    run.release();
    run.delivered_nothing(mark, Source::Mic);
    run.ui.stop();
}

#[test]
fn moving_to_another_device_keeps_what_was_heard() {
    // `internal_pause_preserves_inflight_legacy_delivery[device_update]`.
    let run = start(Platform::Windows, json!({}));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.hold();
    let mark = run.ui.lines().len();
    run.heard_and_translating(Source::Mic);
    run.audio.set(windows(&[("Mic B", "{b}")], Some("{b}"), &[("Speakers", "{s}")], Some("{s}")));
    run.capture.break_device(Source::Mic);
    run.audio.event(Topology::DeviceChanged);
    run.ui.wait_endpoint(mark, "/run/audio_device_switched");
    eventually("the capture moved", || run.capture.opened().last() == Some(&(Source::Mic, "{b}".to_string())));
    run.release();
    run.delivered(mark, Source::Mic);
    run.ui.stop();
}

/// Realtime settings that point at the fake speech.cpp server.
fn realtime(asr: &FakeAsr) -> Value {
    json!({
        "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
        "mic": { "language": "ja", "endpoint": null, "follow_default": true },
        "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        "vocabulary": { "builtin": true, "terms": [] },
    })
}

#[test]
fn realtime_recognition_taking_the_microphone_over_keeps_what_the_recorder_heard() {
    // `internal_pause_preserves_inflight_legacy_delivery[handoff]`: the settings page starts a
    // session on the microphone while the recorder's utterance is translated.
    let run = start(Platform::Windows, json!({}));
    let settings = realtime(&run.asr);
    run.ui.ok("/set/data/realtime_asr_settings", Some(settings));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    run.hold();
    let mark = run.ui.lines().len();
    run.heard_and_translating(Source::Mic);
    let state = run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!(state["mic"]["requested"], true);
    run.release();
    run.delivered(mark, Source::Mic);
    run.ui.stop();
}

#[test]
fn turning_the_realtime_switch_off_while_a_final_is_translated_drops_it() {
    // `realtime_toggle_off_revokes_source_but_settings_pause_keeps_epoch`: on Linux the main
    // switch runs realtime recognition.
    let run = start(Platform::Linux, json!({}));
    let settings = realtime(&run.asr);
    run.ui.ok("/set/data/realtime_asr_settings", Some(settings));
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    eventually("the capture opened", || run.capture.running(Source::Mic) == 1);
    run.hold();
    let mark = run.ui.lines().len();
    let before = run.providers.seen_under(TRANSLATE).len();
    run.capture.hear(Source::Mic, &[speech(2000)]);
    run.ui.wait_from(mark, "the final", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "final");
    eventually("the final is translated", || run.providers.seen_under(TRANSLATE).len() > before);
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    run.release();
    std::thread::sleep(Duration::from_millis(500));
    let outcomes: Vec<Value> = run
        .ui
        .on(mark, "/run/realtime_caption")
        .into_iter()
        .filter(|l| l["result"]["state"] == "outcome")
        .map(|l| l["result"].clone())
        .collect();
    assert!(outcomes.iter().all(|o| o["outcome"] != "delivered"), "{outcomes:?}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none(), "the chat box got it");
    assert!(!run.conversation_log().contains("こんにちは"), "the conversation log got it");
    run.ui.stop();
}

#[test]
fn a_realtime_session_that_fails_while_its_final_is_translated_drops_it() {
    // `terminal_realtime_failure_only_revokes_its_current_owner`: the session ends on its own
    // (here the server never finishes the next utterance) while a final waits for translation.
    // The switch says so, and the final goes nowhere.
    let limits = RealtimeLimits {
        session: astarot_transcription::realtime::Limits {
            first_result: Duration::from_secs(30),
            pending: Duration::from_millis(1000),
            ..Default::default()
        },
        ..RealtimeLimits::default()
    };
    let run = start_with(Platform::Linux, json!({}), limits);
    let settings = realtime(&run.asr);
    run.ui.ok("/set/data/realtime_asr_settings", Some(settings));
    *run.asr.behaviour.realtime_fault.lock().unwrap() = RealtimeFault::NeverFinish(1);
    run.hold();
    let mark = run.ui.lines().len();
    let before = run.providers.seen_under(TRANSLATE).len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let first = run.ui.wait_from(mark, "the final", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "final");
    eventually("the final is translated", || run.providers.seen_under(TRANSLATE).len() > before);
    let failed = run.ui.wait_from(mark, "the failure", |l| l["endpoint"] == "/set/enable/transcription_send" && l["status"] == 400);
    assert_eq!(failed["result"]["details"]["reason"], "realtime_asr_timeout", "{failed}");
    run.release();
    std::thread::sleep(Duration::from_millis(500));
    let item = &first["result"]["item_id"];
    let rows: Vec<Value> =
        run.ui.on(mark, "/run/realtime_caption").into_iter().map(|l| l["result"].clone()).filter(|r| &r["item_id"] == item).collect();
    assert!(rows.iter().all(|r| r["state"] != "translated" && r["outcome"] != "delivered"), "{rows:?}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none(), "the chat box got it");
    assert!(!run.conversation_log().contains("こんにちは"), "the conversation log got it");
    assert_eq!(run.ui.ok("/set/enable/check_mic_threshold", None), true);
    run.ui.stop();
}

#[test]
fn muted_realtime_audio_never_reaches_the_server_even_when_the_answer_waits_for_unmute() {
    use std::sync::atomic::Ordering::SeqCst;

    for resume in [false, true] {
        let run = start(Platform::Linux, json!({}));
        run.ui.ok("/set/data/realtime_asr_settings", Some(realtime(&run.asr)));
        run.mute_sync();
        run.capture.set_format(Source::Mic, 16000, 1);
        run.asr.behaviour.realtime_after.store(20, SeqCst);
        run.asr.behaviour.realtime_hears_sound.store(true, SeqCst);
        run.vrchat_mutes(true);
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        eventually("audio flowing", || run.asr.appends.load(SeqCst) >= 25);
        let gate = run.asr.behaviour.realtime_announced.lock().unwrap();
        let before = run.asr.appends.load(SeqCst);
        run.capture.hear(Source::Mic, &[speech(500)]);
        // The fake stops reading at its first announcement. Silence must pass that point.
        eventually("all muted blocks passed as silence", || run.asr.appends.load(SeqCst) >= before + 35);
        if resume {
            let osc = run.osc.last();
            let asked = osc.mute_queries.load(SeqCst);
            run.vrchat_mutes(false);
            eventually("unmute confirmed", || osc.mute_queries.load(SeqCst) > asked);
            eventually("fresh capture", || run.capture.opened().len() >= 2);
        }
        drop(gate);
        assert!(run.chatbox_text(Duration::from_millis(500)).is_none());
        assert!(run.asr.behaviour.realtime_announced.lock().unwrap().is_empty());
        if resume {
            run.capture.hear(Source::Mic, &[speech(500)]);
            assert!(run.chatbox_text(Duration::from_secs(5)).is_some());
            let lines = run.ui.lines();
            let caption = lines.iter().position(|line| line["endpoint"] == "/run/realtime_caption").unwrap();
            let namespace = &lines[caption]["result"]["namespace"];
            assert!(namespace.is_string());
            assert!(lines[..caption].iter().any(|line| {
                line["endpoint"] == "/get/data/realtime_asr_state" && line["result"]["mic"]["namespace"] == *namespace
            }));
        }
        run.ui.stop();
    }
}

#[test]
fn a_vrchat_mute_holds_realtime_microphone_results_back_but_not_the_speakers() {
    // `realtime_muted_captions_and_new_results_after_unmute`: while VRChat mutes the user, the
    // microphone's captions and finals go nowhere and the speaker's still do; once the mute is
    // lifted, what the microphone hears next goes out again. Received speech stays out of the
    // chat box here, so that the chat box shows the microphone alone.
    let run = start(Platform::Linux, json!({ "SEND_RECEIVED_MESSAGE_TO_VRC": false }));
    let settings = realtime(&run.asr);
    run.ui.ok("/set/data/realtime_asr_settings", Some(settings));
    run.mute_sync();
    let delivered = |from: usize, source: &str| {
        run.ui.wait_from(from, "a delivered final", |l| {
            l["endpoint"] == "/run/realtime_caption" && l["result"]["source"] == source && l["result"]["outcome"] == "delivered"
        })
    };
    let mark = run.ui.lines().len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    assert_eq!(run.ui.ok("/set/enable/transcription_receive", None), true);
    delivered(mark, "mic");
    delivered(mark, "speaker");

    run.vrchat_mutes(true);
    // What was already on its way when the mute came may still end; then the chat box is empty.
    std::thread::sleep(Duration::from_millis(500));
    while run.chatbox_text(Duration::from_millis(200)).is_some() {}
    let mark = run.ui.lines().len();
    delivered(mark, "speaker");
    std::thread::sleep(Duration::from_millis(1500));
    let mic: Vec<Value> = run
        .ui
        .on(mark, "/run/realtime_caption")
        .into_iter()
        .map(|l| l["result"].clone())
        .filter(|r| r["source"] == "mic" && r["state"] != "outcome")
        .collect();
    assert!(mic.is_empty(), "the microphone's captions were shown while muted: {mic:?}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none(), "the chat box got the microphone while muted");

    let mark = run.ui.lines().len();
    run.vrchat_mutes(false);
    delivered(mark, "mic");
    assert!(run.chatbox_text(Duration::from_secs(5)).is_some_and(|t| t.contains("こんにちは")));
    run.ui.stop();
}

#[test]
fn a_vrchat_mute_while_a_realtime_final_is_translated_drops_it() {
    // `realtime_mute_during_translation_revokes_every_late_output`, also when the mute is
    // lifted before the translation ends (decision 55, `resume=True`), as
    // `queued_finals_before_and_during_vrc_mute_stay_revoked_after_unmute`.
    for resume in [false, true] {
    let run = start(Platform::Linux, json!({}));
    let settings = realtime(&run.asr);
    run.ui.ok("/set/data/realtime_asr_settings", Some(settings));
    run.mute_sync();
    run.hold();
    let mark = run.ui.lines().len();
    let before = run.providers.seen_under(TRANSLATE).len();
    assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
    let first = run.ui.wait_from(mark, "the final", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "final");
    eventually("the final is translated", || run.providers.seen_under(TRANSLATE).len() > before);
    // Later finals say something else, so that only the first is looked for below.
    *run.asr.behaviour.text.lock().unwrap() = "また話した".into();
    if resume {
        run.vrchat_mutes_and_unmutes();
    } else {
        run.vrchat_mutes(true);
    }
    run.release();
    std::thread::sleep(Duration::from_millis(500));
    let item = &first["result"]["item_id"];
    let rows: Vec<Value> =
        run.ui.on(mark, "/run/realtime_caption").into_iter().map(|l| l["result"].clone()).filter(|r| &r["item_id"] == item && r["namespace"] == first["result"]["namespace"]).collect();
    assert!(rows.iter().all(|r| r["state"] != "translated" && r["outcome"] != "delivered"), "{rows:?}");
    let mut sent = Vec::new();
    while let Some(text) = run.chatbox_text(Duration::from_millis(300)) {
        sent.push(text);
    }
    assert!(sent.iter().all(|text| !text.contains("こんにちは")), "the chat box got it");
    assert!(!run.conversation_log().contains("こんにちは"), "the conversation log got it");
    if resume {
        // A final heard after the unmute goes out.
        let mark = run.ui.lines().len();
        run.ui.wait_from(mark, "a later final delivered", |l| {
            l["endpoint"] == "/run/realtime_caption" && l["result"]["source"] == "mic" && l["result"]["outcome"] == "delivered"
        });
    }
    run.ui.stop();
    }
}

#[test]
fn a_final_the_server_finishes_after_a_cancel_reaches_no_caption() {
    // #2603: the server has shown the start of an utterance when the microphone is cancelled, and
    // finishes it only afterwards. `None` is the same utterance without a cancel.
    #[derive(Clone, Copy, Debug)]
    enum Cancel {
        Mute,
        MuteAndUnmute,
        Off,
        OffAndOn,
    }
    for cancel in [None, Some(Cancel::Mute), Some(Cancel::MuteAndUnmute), Some(Cancel::Off), Some(Cancel::OffAndOn)] {
        let run = start(Platform::Linux, json!({}));
        run.ui.ok("/set/data/realtime_asr_settings", Some(realtime(&run.asr)));
        run.mute_sync();
        let (finish, gate) = channel();
        *run.asr.behaviour.realtime_final_gate.lock().unwrap() = Some(gate);
        let mark = run.ui.lines().len();
        assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
        let captions = |from: usize| -> Vec<Value> { run.ui.on(from, "/run/realtime_caption").into_iter().map(|l| l["result"].clone()).collect() };
        within("the start of the utterance is shown", || captions(mark).iter().any(|r| r["state"] == "partial"), || format!("{:?}", captions(mark)));
        // What is heard after the cancel says something else.
        *run.asr.behaviour.text.lock().unwrap() = "また話した".into();
        match cancel {
            None => {}
            Some(Cancel::Mute) => run.vrchat_mutes(true),
            Some(Cancel::MuteAndUnmute) => run.vrchat_mutes_and_unmutes(),
            Some(Cancel::Off) => assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false),
            Some(Cancel::OffAndOn) => {
                assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
                assert_eq!(run.ui.ok("/set/enable/transcription_send", None), true);
            }
        }
        finish.send(()).expect("the server still holds the utterance");
        let said = |text: &str| captions(mark).iter().any(|r| r["state"] == "final" && r["text"] == text);
        match cancel {
            None => within("the utterance is finished", || said("こんにちは"), || format!("{:?}", captions(mark))),
            Some(Cancel::MuteAndUnmute | Cancel::OffAndOn) => {
                within("the next utterance is shown", || said("また話した"), || format!("{:?}", captions(mark)));
            }
            Some(Cancel::Mute | Cancel::Off) => std::thread::sleep(Duration::from_millis(500)),
        }
        if cancel.is_some() {
            assert!(!said("こんにちは"), "{cancel:?}: {:?}", captions(mark));
            assert!(!run.conversation_log().contains("こんにちは"), "{cancel:?}: the conversation log got it");
            while let Some(text) = run.chatbox_text(Duration::from_millis(300)) {
                assert!(!text.contains("こんにちは"), "{cancel:?}: the chat box got it");
            }
        }
        run.ui.stop();
    }
}
