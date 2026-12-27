//! Who has the microphone: the speech recognition or a Talk AI conversation (#1344).
//!
//! A Talk AI conversation that sends audio holds the microphone of the settings alone. While it
//! does, the microphone's recognition does not start (`talk_microphone_in_use`). Talk AI takes the
//! microphone from the recognition: it claims it here first, then stops what the recognition runs
//! on it (the recorder and realtime recognition).
//!
//! Nobody waits here. A claim is answered at once. A recognition start takes a [`Ticket`] when it
//! begins; a claim of Talk AI cancels every ticket taken before it. The start reads its ticket
//! again where it places what it started (a recorder under the source's lock, a realtime session
//! under realtime recognition's lock), and gives up there when Talk AI has claimed the
//! microphone since. Talk AI's stop of the recognition takes the same locks after its claim, so
//! a start either gives up or is stopped by Talk AI; both never keep the microphone. A change of
//! generation can interrupt the wait for a speech.cpp model. Draining the previous session
//! and its delivery worker shares one deadline (three seconds by default). A change of
//! generation does not end that wait.
//!
//! The arbiter's lock is taken last and held only for a read or a write: never across a wait,
//! and no other lock is taken under it.

use crate::errors::UiErrorCode;
use astarot_transcription::capture::Source;
use std::sync::{Arc, Mutex, MutexGuard};

/// The error code of a start refused because Talk AI holds the microphone.
pub(crate) const IN_USE: UiErrorCode = UiErrorCode::TalkMicrophoneInUse;

/// Who has the microphone now.
#[derive(Default)]
pub(crate) struct MicrophoneArbiter {
    state: Mutex<Holder>,
}

#[derive(Default)]
struct Holder {
    /// Moves on with each claim of Talk AI: a ticket of an earlier epoch is cancelled.
    epoch: u64,
    /// The claim of Talk AI that holds the microphone, if one does.
    talk: Option<u64>,
    claims: u64,
    recognition_pauses: usize,
}

/// Talk AI holds the microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InUse;

/// A recognition start's word that Talk AI did not hold the microphone when it began.
#[must_use = "a start reads its ticket again where it places what it started"]
pub(crate) struct Ticket<'a> {
    /// `None` for the speaker, which Talk AI never takes.
    arbiter: Option<&'a MicrophoneArbiter>,
    epoch: u64,
}

impl Ticket<'_> {
    /// Whether Talk AI has not claimed the microphone since the ticket was taken.
    pub(crate) fn current(&self) -> bool {
        self.arbiter.is_none_or(|arbiter| arbiter.holder().epoch == self.epoch)
    }
}

/// Talk AI's hold on the microphone. Dropping it lets the microphone go.
#[must_use = "the microphone is let go when the lease is dropped"]
pub(crate) struct TalkLease {
    arbiter: Arc<MicrophoneArbiter>,
    claim: u64,
}

impl Drop for TalkLease {
    fn drop(&mut self) {
        let mut holder = self.arbiter.holder();
        if holder.talk == Some(self.claim) {
            holder.talk = None;
        }
    }
}

/// Stops new recognition starts until a change of voice policy has been saved.
pub(crate) struct RecognitionPause<'a>(&'a MicrophoneArbiter);

impl Drop for RecognitionPause<'_> {
    fn drop(&mut self) {
        self.0.holder().recognition_pauses -= 1;
    }
}

impl MicrophoneArbiter {
    pub(crate) fn pause_recognition(&self) -> RecognitionPause<'_> {
        let mut holder = self.holder();
        holder.epoch += 1;
        holder.recognition_pauses += 1;
        RecognitionPause(self)
    }

    fn holder(&self) -> MutexGuard<'_, Holder> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A voice policy change makes a new microphone start stale until the save finishes.
    pub(crate) fn recognition(&self, source: Source) -> Result<Ticket<'_>, UiErrorCode> {
        if source != Source::Mic {
            return Ok(Ticket { arbiter: None, epoch: 0 });
        }
        let holder = self.holder();
        if holder.recognition_pauses != 0 {
            return Err(UiErrorCode::RealtimeStaleStart);
        }
        if holder.talk.is_some() {
            return Err(IN_USE);
        }
        Ok(Ticket { arbiter: Some(self), epoch: holder.epoch })
    }

    /// Talk AI takes the microphone and cancels the tickets of the starts in flight; [`InUse`]
    /// while another claim of Talk AI holds it. The caller then stops the recognition on it.
    pub(crate) fn claim_for_talk(self: &Arc<Self>) -> Result<TalkLease, InUse> {
        let mut holder = self.holder();
        if holder.talk.is_some() {
            return Err(InUse);
        }
        holder.claims += 1;
        holder.epoch += 1;
        let claim = holder.claims;
        holder.talk = Some(claim);
        Ok(TalkLease { arbiter: Arc::clone(self), claim })
    }

    /// Whether Talk AI holds the microphone now.
    #[cfg(test)]
    fn talk_holds(&self) -> bool {
        self.holder().talk.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_policy_change_invalidates_pending_starts_and_excludes_new_ones() {
        let arbiter = MicrophoneArbiter::default();
        let old = arbiter.recognition(Source::Mic).unwrap();
        let pause = arbiter.pause_recognition();
        assert!(!old.current());
        assert_eq!(arbiter.recognition(Source::Mic).err(), Some(UiErrorCode::RealtimeStaleStart));
        assert!(arbiter.recognition(Source::Speaker).is_ok());
        drop(pause);
        assert!(!old.current());
        assert!(arbiter.recognition(Source::Mic).unwrap().current());
    }

    #[test]
    fn talk_holds_the_microphone_until_its_lease_is_dropped() {
        let arbiter = Arc::new(MicrophoneArbiter::default());
        assert!(!arbiter.talk_holds());
        let lease = arbiter.claim_for_talk().unwrap();
        assert!(arbiter.talk_holds());
        assert_eq!(arbiter.recognition(Source::Mic).err(), Some(IN_USE));
        assert_eq!(arbiter.claim_for_talk().err(), Some(InUse), "one conversation at a time");
        drop(lease);
        assert!(!arbiter.talk_holds());
        assert!(arbiter.recognition(Source::Mic).is_ok());
        assert!(arbiter.claim_for_talk().is_ok());
    }

    #[test]
    fn a_claim_cancels_the_tickets_of_the_starts_in_flight_only() {
        let arbiter = Arc::new(MicrophoneArbiter::default());
        let before = arbiter.recognition(Source::Mic).unwrap();
        let speaker = arbiter.recognition(Source::Speaker).unwrap();
        assert!(before.current());
        let lease = arbiter.claim_for_talk().unwrap();
        assert!(!before.current(), "a start that began before the claim gives up");
        assert!(speaker.current(), "Talk AI never takes the speaker");
        assert!(arbiter.recognition(Source::Speaker).is_ok());
        drop(lease);
        assert!(!before.current(), "the claim cancelled it for good");
        let after = arbiter.recognition(Source::Mic).unwrap();
        assert!(after.current());
    }

    #[test]
    fn an_old_lease_does_not_let_a_newer_claim_go() {
        let arbiter = Arc::new(MicrophoneArbiter::default());
        let first = arbiter.claim_for_talk().unwrap();
        // The first lease is let go, a second conversation claims the microphone, and the first
        // lease's holder is dropped once more by mistake: it must not free the second claim.
        let claim = first.claim;
        drop(first);
        let second = arbiter.claim_for_talk().unwrap();
        drop(TalkLease { arbiter: Arc::clone(&arbiter), claim });
        assert!(arbiter.talk_holds());
        drop(second);
        assert!(!arbiter.talk_holds());
    }
}
