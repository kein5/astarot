//! Only the normal microphone final can consume a speculative translation.
//! No route, history, UI, network or speech output runs on the worker.
use super::*;
use crate::controller::messages::{REALTIME_MIC, Snapshot};
use astarot_transcription::realtime::Session;
use std::sync::{Weak, mpsc};

struct Input {
    text: String,
    source: String,
    target: String,
    setup: LocalSetup,
    generation: u64,
}

pub(super) struct Prepared {
    input: Input,
    output: String,
    current: Box<dyn Fn() -> bool + Send + Sync>,
}

pub(super) fn take(
    slot: &mut Weak<Prepared>, text: &str, source: &str, target: &str, setup: &LocalSetup, generation: u64,
) -> Option<String> {
    let ready = std::mem::take(slot).upgrade()?;
    let input = &ready.input;
    if input.text != text || input.source != source || &input.setup != setup
        || input.generation != generation || !(ready.current)()
    {
        return None;
    }
    // Destinations race for the model lock. A sibling must leave the result for its target.
    if input.target != target {
        *slot = Arc::downgrade(&ready);
        return None;
    }
    Some(ready.output.clone())
}

impl Core {
    pub(in crate::controller) fn preview_languages(&self) -> Option<(String, String, String)> {
        // Opt in before opening a second socket. Recheck before each inference, too.
        if !self.config().read(keys::MIC_FAST_TRANSLATION) || self.config().read(keys::MIC_CONFIRM_BEFORE_SEND) {
            return None;
        }
        let snapshot = Snapshot::capture(self, &REALTIME_MIC, None);
        if !snapshot.translation_enabled || snapshot.engine != LOCAL_ENGINE || snapshot.weight != "m2m100_418M-ct2-int8" {
            return None;
        }
        let own = snapshot.your.first()?;
        let (_, target) = snapshot.target.enabled().next()?;
        let (source, target) = self.language_codes(
            LOCAL_ENGINE, &snapshot.weight, &target.country, &own.language, &target.language,
        )?;
        (source != target).then_some((snapshot.weight, source, target))
    }

    pub(in crate::controller) fn with_mic_translation(self: &Arc<Self>, session: Session) -> Session {
        let weak = Arc::downgrade(self);
        let owner = session.clone();
        // Do not queue guesses behind an inference or make the audio relay wait.
        let (send, receive) = mpsc::sync_channel::<(String, String)>(0);
        let session = session.with_translation_preview(move |namespace, text| {
            let _ = send.try_send((namespace.to_owned(), text));
        });
        let _ = std::thread::Builder::new().name("mic-translation".into()).spawn(move || {
            let mut next = receive.recv().ok();
            while let Some((namespace, text)) = next {
                let Some(core) = weak.upgrade() else { break };
                let result = core.prepare_mic_translation(owner.clone(), namespace, text);
                drop(core);
                // Retain at most one result, even when no final follows a guess.
                next = receive.recv_timeout(Duration::from_secs(1)).ok();
                drop(result);
                if next.is_none() {
                    next = receive.recv().ok();
                }
            }
        });
        session
    }

    fn prepare_mic_translation(&self, owner: Session, namespace: String, text: String) -> Option<Arc<Prepared>> {
        let tx = &self.translation;
        let generation = tx.stop_generation.load(Ordering::Acquire);
        let (weight, source, target) = self.preview_languages()?;
        let mut slot = tx.local_lock.try_lock().ok()?;
        let setup = tx.local.loaded()?;
        let current = move || owner.is_current(&namespace);
        if setup.weight != weight || !current() || tx.stop_generation.load(Ordering::Acquire) != generation
            || tx.local.placement()?.device != "cpu"
        {
            return None;
        }
        let output = tx.local.translate(&text, &source, &target).ok()?;
        let input = Input { text, source, target, setup, generation };
        let result = Arc::new(Prepared { input, output, current: Box::new(current) });
        *slot = Arc::downgrade(&result);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> LocalSetup {
        LocalSetup { weight: "m2m100_418M-ct2-int8".into(), device: ComputeDevice::cpu(), compute_type: "int8".into() }
    }

    fn prepared(live: bool) -> Arc<Prepared> {
        Arc::new(Prepared {
            input: Input { text: "続きます。".into(), source: "ja".into(), target: "en".into(), setup: setup(), generation: 4 },
            output: "It continues.".into(),
            current: Box::new(move || live),
        })
    }

    #[test]
    fn a_sibling_target_leaves_the_translation_for_one_matching_final() {
        let result = prepared(true);
        let mut slot = Arc::downgrade(&result);
        assert_eq!(take(&mut slot, "続きます。", "ja", "fr", &setup(), 4), None);
        let mut consume = || take(&mut slot, "続きます。", "ja", "en", &setup(), 4);
        assert_eq!(consume().as_deref(), Some("It continues."));
        assert_eq!(consume(), None);
    }

    #[test]
    fn different_input_or_stale_session_discards_the_whole_guess() {
        let other = LocalSetup { compute_type: "float32".into(), ..setup() };
        for (live, text, from, to, model, generation) in [
            (true, "続きます。次です。", "ja", "en", setup(), 4),
            (true, "続きます。", "ko", "en", setup(), 4),
            (true, "続きます。", "ja", "en", other, 4),
            (true, "続きます。", "ja", "en", setup(), 5),
            (false, "続きます。", "ja", "en", setup(), 4),
        ] {
            let result = prepared(live);
            let mut slot = Arc::downgrade(&result);
            assert_eq!(take(&mut slot, text, from, to, &model, generation), None);
            assert!(slot.upgrade().is_none());
        }
        let mut expired = Arc::downgrade(&prepared(true));
        assert_eq!(take(&mut expired, "続きます。", "ja", "en", &setup(), 4), None);
    }
}
