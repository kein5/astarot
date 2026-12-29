//! One project stop owns a delivery epoch and all the replies required for that epoch.
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use astarot_core::dispatch::{CoreCommand, CoreSwitch};
use astarot_core::protocol::input::TranscriptionOff;

use super::{
    CoreLink, RequestSlot, Shared,
    talk_ai::{Phase, Snapshot},
};

pub struct ProjectStop {
    origin: Weak<Shared>,
    epoch: u64,
    pending: Vec<RequestSlot>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StopProgress {
    Waiting,
    Failed,
    Confirmed(u64),
}

impl CoreLink {
    /// Keep the workflow, RVC, OCR and direct conversation alive. The realtime
    /// controller owns the mic reply and cancels a deferred device start.
    pub(crate) fn stop_recognition_translation_tts(&self) -> ProjectStop {
        let core = self.backend().core();
        let epoch = core.delivery_epoch();
        core.begin_recognition_translation_stop();
        let pending = [
            CoreCommand::StopVoice,
            CoreCommand::DisableTts,
            CoreCommand::DisableTranscriptionReceive(TranscriptionOff::default()),
            CoreCommand::DisableTranslation,
        ]
        .into_iter()
        .map(|command| {
            let mut request = RequestSlot::new();
            request.send_command(self, command);
            request
        })
        .collect();
        ProjectStop { origin: Arc::downgrade(&self.shared), epoch, pending }
    }

    /// Some of these stops answer inside send. Do not hold the realtime state lock.
    ///
    /// With `since`, nothing stops once something was started or stopped after that epoch.
    pub(crate) fn stop_project_outputs(&self, since: Option<u64>) -> Option<ProjectStop> {
        let core = self.backend().core();
        let epoch = match since {
            Some(since) => core.revoke_delivery_since(since)?,
            None => core.revoke_delivery(),
        };
        let mut pending = Vec::new();
        let mut stop = |command: CoreCommand| {
            let mut slot = RequestSlot::new();
            slot.send_command(self, command);
            pending.push(slot);
        };
        // A live session owns its stop and any late start replies, including consent.
        if !self.stop_talk_ai() {
            stop(CoreCommand::DisableTalkAi);
        }
        stop(CoreCommand::DisableTranscriptionReceive(TranscriptionOff::default()));
        stop(CoreCommand::DisableOcrCapture);
        stop(CoreCommand::SetSwitch { switch: CoreSwitch::CheckMicThreshold, enabled: false });
        stop(CoreCommand::SetSwitch { switch: CoreSwitch::CheckSpeakerThreshold, enabled: false });
        stop(CoreCommand::StopDirectVoice);
        stop(CoreCommand::DisableTts);
        stop(CoreCommand::DisableTranslation);
        Some(ProjectStop {
            origin: Arc::downgrade(&self.shared),
            epoch,
            pending,
        })
    }
}

impl ProjectStop {
    pub(crate) const TIMEOUT: Duration = Duration::from_secs(10);

    /// The epoch it began. A later stop has a larger one.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn poll(
        &mut self,
        link: &CoreLink,
        deadline: Instant,
        talk: &Snapshot,
    ) -> StopProgress {
        let stopping = talk.phase == Phase::Stopping;
        if (stopping && talk.error.is_some())
            || !self.current(
                &link.shared,
                link.backend().core().delivery_epoch(),
                Instant::now(),
                deadline,
            )
        {
            return StopProgress::Failed;
        }
        match self.replies(&link.shared) {
            StopProgress::Confirmed(_) if stopping => StopProgress::Waiting,
            progress => progress,
        }
    }

    pub(crate) fn poll_group(&mut self, link: &CoreLink, deadline: Instant, mic_stopped: bool) -> StopProgress {
        let core = link.backend().core();
        if !self.current(&link.shared, core.delivery_epoch(), Instant::now(), deadline) {
            return StopProgress::Failed;
        }
        match self.replies(&link.shared) {
            StopProgress::Confirmed(_) if !mic_stopped || !core.recognition_stopped() => StopProgress::Waiting,
            StopProgress::Confirmed(_) => {
                let [translation, mic, listening, _, tts, _] = core.active_features();
                if translation || mic || listening || tts { StopProgress::Failed }
                else { StopProgress::Confirmed(self.epoch) }
            }
            other => other,
        }
    }

    fn current(&self, shared: &Arc<Shared>, epoch: u64, now: Instant, deadline: Instant) -> bool {
        std::ptr::eq(self.origin.as_ptr(), Arc::as_ptr(shared))
            && self.epoch == epoch
            && now < deadline
    }

    fn replies(&mut self, shared: &Arc<Shared>) -> StopProgress {
        let mut failed = false;
        self.pending
            .retain_mut(|slot| match slot.poll_shared(shared) {
                Some(reply) => {
                    failed |= reply.outcome.is_err() || (matches!(reply.endpoint.as_str(), "/set/disable/transcription_receive" | "/set/disable/translation")
                        && reply.outcome.as_ref().ok().and_then(serde_json::Value::as_bool) != Some(false));
                    false
                }
                None => true,
            });
        if failed {
            StopProgress::Failed
        } else if self.pending.is_empty() {
            StopProgress::Confirmed(self.epoch)
        } else {
            StopProgress::Waiting
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::{
        Changed, Slices,
        tests::{change, line},
    };
    use serde_json::json;

    fn stop(shared: &Arc<Shared>) -> ProjectStop {
        ProjectStop {
            origin: Arc::downgrade(shared),
            epoch: 7,
            pending: Vec::new(),
        }
    }

    #[test]
    fn only_the_original_link_and_epoch_before_ten_seconds_can_confirm() {
        let shared = Arc::new(Shared::new(0));
        let stop = stop(&shared);
        let start = Instant::now();
        let deadline = start + ProjectStop::TIMEOUT;
        assert!(stop.current(&shared, 7, start + Duration::from_millis(9999), deadline));
        assert!(!stop.current(&shared, 7, start + Duration::from_secs(10), deadline));
        assert!(!stop.current(&shared, 8, start, deadline));
        assert!(!stop.current(&Arc::new(Shared::new(0)), 7, start, deadline));
    }

    #[test]
    fn an_immediate_reply_does_not_cover_a_pending_or_refused_stop() {
        let shared = Arc::new(Shared::new(0));
        let mut stop = stop(&shared);
        let ids = ["/run/disable_tts", "/set/disable/translation"].map(|path| {
            let (id, _) = shared.begin(path);
            stop.pending.push(RequestSlot {
                latest: Some((Arc::downgrade(&shared), id)),
                ..RequestSlot::new()
            });
            (path, id)
        });
        for (index, (path, id)) in ids.into_iter().enumerate() {
            let status = if index == 0 { 200 } else { 409 };
            let answer = line(status, path, json!({}), Some(id.wire()));
            shared.observe(&change(
                index as u64 + 1,
                Changed::NOTHING,
                &Slices::default(),
                Some(answer),
            ));
            let expected = if index == 0 {
                StopProgress::Waiting
            } else {
                StopProgress::Failed
            };
            assert_eq!(stop.replies(&shared), expected);
        }
    }
}
