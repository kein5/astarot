//! A best-effort second transcription of the same gated PCM. It can update a display
//! or prepare local translation. It cannot enqueue updates on the ordinary session.
use super::*;
use crate::realtime::delivery::{Delivery, Display};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use std::thread::JoinHandle;

type Lease = (String, Box<dyn Send>);
type Start = dyn Fn(&dyn Fn() -> bool) -> Result<Lease, &'static str> + Send + Sync;
type Show = dyn Fn(Display) + Send + Sync;
type Block = (Instant, Vec<u8>);

pub(super) struct Preview {
    start: Box<Start>,
    sink: Sink,
}

enum Sink {
    Display(Arc<Show>),
    Translation(Box<dyn Fn(&str, String) + Send + Sync>),
}

impl Session {
    /// Attach a private microphone recognizer. The factory waits off the audio
    /// path, returning its address and an owner dropped after the socket closes.
    pub fn with_preview(
        mut self,
        delivery: &Delivery,
        start: impl Fn(&dyn Fn() -> bool) -> Result<Lease, &'static str> + Send + Sync + 'static,
    ) -> Self {
        if self.source() == Source::Mic && !self.uses_caption_child() && self.inner.options.model.id == "Haas-ja-v1.5" {
            self.preview = Some(Arc::new(Preview { start: Box::new(start), sink: Sink::Display(delivery.display_sink()) }));
        }
        self
    }

    /// Only the bundled server can share the microphone session for local translation.
    pub fn with_translation_preview(
        mut self,
        offer: impl Fn(&str, String) + Send + Sync + 'static,
    ) -> Self {
        let options = &self.inner.options;
        if self.source() == Source::Mic && !self.uses_caption_child() && self.verification.is_none()
            && self.auth_key.is_none() && options.model.id == "Qwen3-ASR-0.6B"
            && options.silence_duration_ms.unwrap_or(DEFAULT_SILENCE_MS) == DEFAULT_SILENCE_MS
        {
            let url = options.base_url.clone();
            self.preview = Some(Arc::new(Preview {
                start: Box::new(move |_| Ok((url.clone(), Box::new(())))),
                sink: Sink::Translation(Box::new(offer)),
            }));
        }
        self
    }

    pub fn stop_preview(&self) {
        self.inner.preview_stopped.store(true, Ordering::Release);
    }

    pub fn preview_active(&self) -> bool {
        self.inner.options.model.id == "Haas-ja-v1.5" && self.relay_ready()
    }

    pub(super) fn relay_ready(&self) -> bool {
        self.inner.preview_ready.load(Ordering::Acquire) && !self.inner.preview_stopped.load(Ordering::Acquire)
    }
}

pub(super) struct Relay {
    tx: SyncSender<Block>,
    cancel: Arc<Cancel>,
    thread: Option<JoinHandle<()>>,
}

impl Relay {
    pub(super) fn start(session: &Session, events: &Events) -> Option<Self> {
        let preview = session.preview.clone()?;
        if session.uses_caption_child()
            || !session.is_current(&events.namespace)
            || session.inner.preview_stopped.load(Ordering::Acquire)
        {
            return None;
        }
        let (tx, rx) = sync_channel(12);
        let cancel = Arc::new(Cancel::new());
        let stop = cancel.clone();
        let ns = events.namespace.clone();
        let boundary = events.connection_revision;
        let session = session.clone();
        let thread = std::thread::Builder::new()
            .name("mic-preview".into())
            .spawn(move || {
                let live = || {
                    !stop.is_cancelled()
                        && session.is_current(&ns)
                        && !session.inner.preview_stopped.load(Ordering::Acquire)
                };
                if !live() {
                    return;
                }
                let result = preview.run(&session, &ns, boundary, &stop, rx, &live);
                session.inner.preview_ready.store(false, Ordering::Release);
                if let Err(reason) = result
                    && session.is_current(&ns)
                    && !session.inner.preview_stopped.load(Ordering::Acquire)
                {
                    fallback(reason);
                }
            })
            .map_err(|_| fallback("preview_thread_failed"))
            .ok()?;
        Some(Self { tx, cancel, thread: Some(thread) })
    }

    pub(super) fn offer(&self, bytes: Vec<u8>, heard: Instant) {
        // Do not wait behind the optional socket, or silently splice gaps in the audio.
        if self.tx.try_send((heard, bytes)).is_err() {
            self.cancel.cancel();
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

fn fallback(reason: &'static str) {
    log_cause(Code::RealtimeSessionFailed, &DiagnosticCause::new(ORIGIN, reason));
}

impl Preview {
    fn run(
        &self,
        session: &Session,
        ns: &str,
        boundary: u64,
        cancel: &Cancel,
        rx: Receiver<Block>,
        live: &dyn Fn() -> bool,
    ) -> Result<(), &'static str> {
        let (url, _owner) = (self.start)(live)?;
        if !live() {
            return Ok(());
        }
        let config = &session.inner.options;
        let (mut socket, deadline) =
            Link::open(None, &url, &config.model.id, None, config.limits.setup, cancel, &wire::Worker::default())
                .ok_or("preview_connect_failed")?;
        let result = self.listen(session, ns, boundary, &mut socket, deadline, rx, live);
        socket.close();
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn listen(
        &self,
        session: &Session,
        ns: &str,
        boundary: u64,
        socket: &mut Link,
        deadline: Instant,
        rx: Receiver<Block>,
        live: &dyn Fn() -> bool,
    ) -> Result<(), &'static str> {
        let setup = "preview_setup_failed";
        let (options, _) = session.preflight().map_err(|_| setup)?;
        let receive = |socket: &mut Link| {
            while live() && Instant::now() < deadline {
                if let Some(event) = Session::receive(socket).map_err(|_| setup)? {
                    return Ok(event);
                }
            }
            Err(setup)
        };
        if receive(socket)?["type"] != "session.created" {
            return Err(setup);
        }
        let mut settings = session.settings(&options, false);
        if matches!(self.sink, Sink::Translation(_)) {
            // Keep the same leading context. Only the private candidate ends early.
            settings["audio"]["input"]["turn_detection"]["silence_duration_ms"] = json!(225);
        }
        let update = json!({"type":"session.update","session":settings});
        socket.send(Message::text(update.to_string())).map_err(|_| setup)?;
        let answer = receive(socket)?;
        session.check_config(&answer, &options, false).map_err(|_| setup)?;
        socket.streaming();
        let mut events = Events::new("mic", ns.to_owned());
        events.connection_revision = boundary;
        let terms = Dictionary::new(&session.inner.options.vocabulary);
        let mut pending = HashMap::new();
        // A malformed event clears Events before returning Err. Keep text-free withdrawals.
        let mut withdrawals = HashMap::new();
        let limits = session.inner.options.limits;
        let mut limit = limits.first_result;
        session.inner.preview_ready.store(true, Ordering::Release);
        let failed = "preview_stream_failed";
        let result = (|| {
            while live() {
                for (heard, block) in rx.try_iter().take(12) {
                    if !live() {
                        break;
                    }
                    if heard.elapsed() > limits.audio_age {
                        return Err("preview_audio_stale");
                    }
                    socket.audio(&block).map_err(|_| failed)?;
                }
                if pending.values().any(|since: &Instant| since.elapsed() > limit) {
                    return Err("preview_timeout");
                }
                let Some(event) = Session::receive(socket).map_err(|_| failed)? else { continue };
                if event["type"] == "session.updated" {
                    session.check_config(&event, &options, false).map_err(|_| setup)?;
                }
                for mut update in events.accept(&event).map_err(|_| failed)? {
                    if !live() {
                        break;
                    }
                    let show = match &self.sink {
                        Sink::Translation(offer) => {
                            if update.is_final && !update.text.is_empty() {
                                limit = limits.pending;
                                let text = terms.corrected(&update.text);
                                if !speechcpp::echoes_vocabulary(&text, &session.inner.options.vocabulary) {
                                    offer(ns, text);
                                }
                            }
                            continue;
                        }
                        Sink::Display(show) => show,
                    };
                    if update.state == "partial" {
                        update.text = terms.corrected(&update.text);
                        if speechcpp::echoes_vocabulary(&update.text, &session.inner.options.vocabulary) {
                            continue;
                        }
                        let mut discard = update.clone();
                        discard.text.clear();
                        discard.state = "discarded";
                        discard.revision += 1;
                        withdrawals.insert(update.item_id.clone(), discard);
                    } else {
                        withdrawals.remove(&update.item_id);
                        if update.is_final {
                            limit = limits.pending;
                        }
                    }
                    show(Display::from_stream(update));
                }
                pending = events
                    .pending_ids()
                    .into_iter()
                    .map(|id| {
                        let since = pending.remove(&id).unwrap_or_else(Instant::now);
                        (id, since)
                    })
                    .collect();
            }
            Err("preview_ended")
        })();
        session.inner.preview_ready.store(false, Ordering::Release);
        if let Sink::Display(show) = &self.sink {
            for discard in withdrawals.into_values() {
                show(Display::from_stream(discard));
            }
        }
        result
    }
}
