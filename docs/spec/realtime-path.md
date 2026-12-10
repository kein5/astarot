# Realtime path: states and ordering

[日本語版](#リアルタイム経路の状態と順序日本語版)

This page sets out the states, the threads and the ordering assumptions of the realtime path, as the code on `main` had them on 2026-12-09 (commit `3c123e95e`). The path has three parts:

- speech recognition of Mic input and Listening, by the recorder or by realtime recognition;
- the message pipeline, which translates a result and sends it to the chatbox, the speech queue, the overlays and the other outputs;
- Talk AI's audio, which takes the microphone from speech recognition.

The page is material for review. Before you change code on this path, find the assumptions below that the change touches, and keep each one or change it on purpose. Most incidents and flaky tests on this path came from an order that the code relied on without saying so ([Past incidents](#past-incidents)).

What the path promises users is in [Accepting and outputting messages](cross-cutting.md#accepting-and-outputting-messages), [Stop and mute](cross-cutting.md#stop-and-mute) and [Realtime captions and delivery outcomes](data-and-persistence.md#realtime-captions-and-delivery-outcomes). The order of requests is in [Concurrency and locks](ipc-protocol.md#concurrency-and-locks), the flows are in [Sequences](sequences.md), and the bundled server and the Talk AI conversation are in [State machines](reference/state-machines.md). This page does not repeat those rules. It records where in the code each order comes from, and what holds it.

The diagrams and tables here are written by hand. Unlike [State machines](reference/state-machines.md), no test checks them against the code, so where the two differ, the code is right. The state names in the diagrams are this page's names for combinations of fields; the tables say which fields. Code is named by file and function, not by line.

## The path at a glance

A recognized utterance and a typed message meet in the message pipeline. The pipeline runs on the thread that hands the message in, so a message's translation and outputs run on the recorder's transcription thread, on the `realtime-finals` thread or on a dispatcher worker.

```mermaid
flowchart LR
  accTitle: The realtime path
  accDescr: Where a recognized utterance or a typed message goes, and the thread each stage runs on.
  capture["Capture thread"] --> listener["Recorder: listener"]
  listener --> transcriber["Recorder: transcription"]
  capture --> session["Realtime session"]
  session --> reader["realtime-captions"]
  reader --> finals["realtime-finals"]
  reader --> captions["Captions to the UI and the VR overlay"]
  worker["Dispatcher worker: typed chat"] --> pipeline["Message pipeline"]
  transcriber --> pipeline
  finals --> pipeline
  pipeline --> outputs["Chatbox, speech queue, overlays, clipboard, UI, WebSocket, log"]
```

| Stage | Thread | Hands on to |
|---|---|---|
| Capture | The platform's capture thread | The recorder's listener (a channel of 256 chunks; a chunk that does not fit is dropped), or the realtime session |
| Recorder | `{source}-listener`, then `{source}-transcription` | The message pipeline, called on the transcription thread for each transcript |
| Realtime recognition | `realtime-{source}`, then `realtime-captions` | `/run/realtime_caption` for each update; a final goes into a queue of at most 4 for `realtime-finals` |
| Typed chat | A dispatcher worker, under the lock key of `/run/send_message_box` | The message pipeline |
| Message pipeline | The thread that called it | The outputs, in the order given in [A message](#a-message) |
| Talk AI's audio | `talk-ai-audio` | The conversation's WebSocket on the `talk-ai` thread; it does not go through the message pipeline |

## Threads

| Thread | Started by | What it does on this path | How it ends |
|---|---|---|---|
| Dispatcher workers (3) | `Dispatcher` (`native/core/src/dispatch.rs`) | Run the handlers of queued requests. Requests under one lock key run one at a time, in arrival order | Not during a run |
| The receiving thread | `Dispatcher` | Stamps generations on each request before it waits (`Stamp`), and runs the immediate endpoints, such as `/run/stop_realtime_asr` and the voice's stops | Not during a run |
| Capture thread | The platform's capture (`astarot-asr-capture` on Windows) | Hands audio to a recorder, a realtime session or Talk AI's audio, and reports read failures. A recorder's audio is marked with the delivery epoch and the pause as the capture hands it over (RR-02). Talk AI's capture callback, which sets `sending`, runs on it | The capture's stop |
| `{source}-listener` | `Recorder::start` (`native/transcription/src/recorder.rs`) | Cuts utterances, sends volume levels, and drops audio that came while VRChat held the microphone back or before the delivery epoch last moved (RR-02) | The recorder's stop flag, read at least every 100 ms. Not joined |
| `{source}-transcription` | `Recorder::start`, while the recorder recognizes | Asks the engine about audio heard in the current delivery epoch, then runs the message pipeline for each transcript | The stop flag. Not joined; a stop waits up to 15 s for an engine request in flight |
| One thread per recorder failure | `on_recorder_event` (`native/core/src/controller/transcription.rs`) | Turns the switch off and tells the UI (`recorder_failed`) | Ends by itself |
| One thread per loss of mute sync | `sync_lost` in `mic_mute_hooks` (`transcription.rs`) | On the realtime path (`realtime_toggles`), turns realtime recognition of Mic input off as the user's off does. Then, under the source's lock, stops a recorder that still recognizes Mic input while its switch is off, and tells the UI `/set/disable/transcription_send` (RR-03) | Ends by itself |
| `realtime-{source}` | `Session::start` (`native/transcription/src/realtime/session.rs`) | Connects to the speech.cpp server, streams audio and reads the results | The stop flag and its `Cancel`. Not joined; `close` waits for it to finish |
| `realtime-captions` | `Delivery::start` (`native/transcription/src/realtime/delivery.rs`) | Admits each update, sends the caption and queues finals | Its delivery's stop. It runs `on_stopped` last |
| `realtime-finals` | `Delivery::start` | Runs the message pipeline for each final, in arrival order | Its delivery's stop |
| `overlay-captions` | `native/core/src/controller/overlay.rs` | Draws the VR caption pictures in queue order | The end of the run |
| `astarot-realtime-follow` | `device_choice_changed` (`native/core/src/controller/realtime_asr.rs`) | Restarts a running session on the Device page's new choice, one at a time for each source | Ends by itself |
| `astarot-vad-release` | `VadUser` when it is dropped (`realtime_asr.rs`) | Releases the bundled ASR server once no recorder's VAD uses it | Ends by itself |
| The speech worker | The speech bus (`native/tts/src/scheduler.rs`) | Speaks the queue in order | The end of the run |
| `talk-ai` | `Talk::spawn` (`native/talk-ai/src/session.rs`) | Owns the conversation's WebSocket and runs `on_update` (`native/core/src/controller/talk_ai.rs`) | Its `Cancel`. Not joined |
| `talk-ai-audio` | `start` in `native/core/src/controller/talk_ai/audio.rs` | Records the microphone for the conversation and plays the answer. Once it sees `sending` risen, it sends `/run/talk_ai_status` once (RR-16) | `stopped`, or the end of its chunk channel. Not joined |
| `talk-ai-proxy` | `native/core/src/controller/talk_ai/proxy.rs` | Runs a proxy conversation | `Input::End`, or the end of the run |

## States

### Microphone ownership

`MicrophoneArbiter` (`native/core/src/controller/microphone.rs`) decides whether speech recognition or a Talk AI conversation has the microphone. The code holds the state as `Holder::talk`: `None`, or the claim that holds the microphone. Nobody waits in the arbiter. A claim or a recognition start gets its answer at once, and the arbiter's lock is held only for one read or one write.

```mermaid
stateDiagram-v2
  accTitle: Microphone ownership
  accDescr: Whether speech recognition or a Talk AI conversation holds the microphone, and what moves it between the two.
  [*] --> Free
  Free --> TalkHolds: claim_for_talk
  TalkHolds --> Free: the lease is dropped
```

| State | What holds |
|---|---|
| `Free` | No Talk AI claim. A recognition start on the microphone takes a ticket of the current epoch (`recognition`). |
| `TalkHolds` | One conversation holds the microphone. A recognition start on the microphone is refused with `talk_microphone_in_use`, and so is a second claim. |

| From | Event | To | Effect |
|---|---|---|---|
| `Free` | `claim_for_talk`, from `/set/enable/talk_ai_audio` | `TalkHolds` | Moves the epoch on, which cancels every ticket taken before it, for good. Talk AI then stops the recognition on the microphone. |
| `TalkHolds` | The lease is dropped (`stop_media`: the conversation stops or fails, or its audio start is refused) | `Free` | Frees the microphone only when the lease belongs to the current claim. |

A recognition start reads its ticket again (`Ticket::current`) where it places what it started: a recorder under the source's lock, a realtime session under realtime recognition's state lock. Talk AI's stop of the recognition takes the same locks after its claim, so a start either gives up there or is stopped by Talk AI. Talk AI never takes the speaker, so a ticket for Listening is never cancelled.

### A recorder source

The recorder recognizes with a cloud engine on Windows. On Linux, and on Windows with the local engine, the switches run realtime recognition instead (`realtime_toggles`). Each source has a `Legacy` slot in `Transcription` (`transcription.rs`), changed under the source's lock from `AudioDevices`.

```mermaid
stateDiagram-v2
  accTitle: A recorder source
  accDescr: The states of one source of the recorder, Mic input or Listening, and what moves it between them.
  [*] --> Off
  Off --> Recognizing: the switch is turned on
  Off --> Off: Settings' resume after mute sync was lost, Mic input only
  Recognizing --> Recognizing: the device moves, the meter changes, or VRChat holds the microphone back or lets it go
  Recognizing --> Off: turned off, engine changed, or taken over
  Recognizing --> CutOff: mute sync is lost, Mic input only
  CutOff --> Off: the loss's stop, or another request under the source's lock
  CutOff --> Recognizing: the switch is turned on again
  Recognizing --> Failed: a read or the engine fails
  Failed --> Off: the failure is handled
  Failed --> Recognizing: read failure, device gone, another one chosen
```

| State | Fields | What holds |
|---|---|---|
| `Off` | `recorder` is `None`; the switch key (`ENABLE_TRANSCRIPTION_SEND` or `_RECEIVE`) is false | Nothing records. A recorder that stopped while its engine request ran past the stop's wait stays in `lingering`; until that request ends, `stop_legacy` answers false and realtime recognition does not start on the source. |
| `Recognizing` | `recorder` runs, `transcript` is true | The listener cuts utterances and the transcription thread asks the engine and runs the message pipeline. While VRChat holds the microphone back (`mic_paused`, for Mic input with mute sync on), the listener drops what it hears. |
| `CutOff` | Mic input only. `recorder` runs and `transcript` is true, but the switch key `ENABLE_TRANSCRIPTION_SEND` is false and the revision is no longer the recorder's | Mute sync was lost, and its thread has not stopped the recorder yet (RR-03). The recorder still records, but what it hands in is dropped: its revision is old, and the delivery epoch was revoked. Its volume levels and a failure it reports are dropped the same way. |
| `Failed` | `recorder` is `Some` and no longer runs | The recorder stopped itself after a failure. The failure's thread has not handled it yet. |

| From | Event | To | Effect |
|---|---|---|---|
| `Off` | `/set/enable/transcription_*` | `Recognizing` | Under the source's lock, checks the ticket and the selected engine, writes the switch key true, then starts a recorder with a new revision. A start that fails revokes the delivery epoch and writes the key back to false. Mic input's start answers `false` without starting when it was received before mute sync was lost, and when the loss comes during the start, it stops the recognition it started (a volume meter stays, with a new revision), revokes the epoch and answers `false` (RR-03, RO-05, RO-26). When the loss comes after the start's last check, the answer can stay `true`, and the loss's thread then stops the recorder (`CutOff`). |
| `Off` | Settings' resume of Mic input (`settings_resume`) after a loss of mute sync since Mic input last started | `Off` | Answers the switch key, `false`, and starts nothing: the loss stopped Mic input, and the user turns it on again (#1999, RO-27). |
| `Recognizing` | The device moves, or the meter is turned on or off | `Recognizing` | Restarts the recorder with a new revision. The result in flight and the queued audio are dropped. The delivery epoch stays, so what was heard before is still delivered. |
| `Recognizing` | VRChat holds the microphone back, with mute sync on (`held_back`, Mic input only) | `Recognizing` | Under the OSC mute lock, pauses the listener, then revokes the delivery epoch (RO-08). The recorder drops what it heard before: the queued audio and the utterance being built are not asked about, and the result of an engine request in flight carries the old epoch, so it is not delivered. When VRChat lets the microphone go, the epoch is revoked again before the listener resumes, so audio marked while the pause held is not heard (RO-08); the listener starts a new utterance, and nothing from before the mute is delivered. An engine request the recorder admitted before the revocation (`Asking::begin`) is not cut short, even when its first upload starts after it: it may still send the audio, try again or ask about another language before its result is dropped. |
| `Recognizing` | Mute sync is lost (`sync_lost`, Mic input only) | `CutOff` | Under the OSC mute lock, without the source's lock: moves the revision on when the switch key is on, then revokes the delivery epoch (RO-05) and writes the key false. It leaves the stop to a thread of its own and returns at once. |
| `CutOff` | The loss's thread takes the source's lock | `Off` | Finds the key off and the recorder still recognizing: stops the recognition (a volume meter stays, with a new revision) and sends `/set/disable/transcription_send` with `false`, since an answer sent meanwhile may have said on (RO-26). |
| `CutOff` | `/set/enable/transcription_send` received after the loss takes the source's lock before that thread | `Recognizing` | First stops the recognition the loss cut off, so the start does not take that recorder for running, then starts a new recorder with a new revision. The loss's thread then finds the key on and leaves it (RO-26). |
| `CutOff` | Before that thread: `/set/enable/transcription_send` received before the loss, the volume meter turned on or off, `/set/disable/transcription_send`, an engine change, Talk AI's claim, or a device move while the volume meter is on | `Off` | The recognition stops under the source's lock: the switch and meter requests stop it before they act, and the others read the key, which is off. The start received before the loss then answers `false` without starting. A volume meter alone stays. The loss's thread then finds nothing to stop and tells nothing. |
| `Recognizing` | `/set/disable/transcription_*` from the user, a change of the engine (`leave_transcription_route`), or Talk AI's claim | `Off` | When the switch key is on, moves the revision on, then revokes the delivery epoch, both before it waits for the source's lock. Then, under that lock, it writes the key false, moves the revision on again and stops the recorder. A settings pause (`settings_pause`) does the same without moving the revision first or revoking the epoch. |
| `Recognizing` | Realtime recognition takes the source | `Off` | The recorder stops before realtime recognition places its session, under the source's lock. The epoch stays. |
| `Recognizing` | A read failure on the capture thread, or an engine failure | `Failed` | The recorder sets its stop flag and reports `Failed` once. |
| `Failed` | `recorder_failed` on its own thread | `Off` | When the revision is still the failed recorder's: writes the switches off, revokes the epoch and sends `/set/disable/transcription_*` and the error. |
| `Failed` | A read failure, when the failed device is no longer listed after the device list is read again | `Recognizing` or `Off` | `recorder_failed` calls `reconcile_locked` instead: the recorder restarts on the source's target, as it does when the device moves. With no other device it turns off. When the other device does not open, `reconfigure` turns it off and sends `transcription_recognition_error`. |

### A realtime recognition source

Realtime recognition keeps each source's state in `realtime_asr::State`, under one mutex. The fields that matter here are `generation`, `requested`, `owners` (the session and its delivery), `server_runs` (the bundled server run the session uses) and `awaiting` (the server a switch waits for). A separate `Toggle` mutex holds what the switch shows, `restarting`, the holds on the bundled servers and the count of starts in flight. A session itself goes `idle`, `starting`, `ready`, `stopping` and `closed`, or `failed`, and it is used once.

```mermaid
stateDiagram-v2
  accTitle: A realtime recognition source
  accDescr: The states of one source of realtime recognition, Mic input or Listening, and what moves it between them.
  [*] --> Off
  Off --> Waiting: switch on, server not ready
  Off --> Placing: switch on, server ready
  Waiting --> Placing: server ready, generation current
  Waiting --> Off: stop, Talk AI or the end of the run
  Placing --> Running: session placed and started
  Placing --> Off: stale generation or previous owner busy
  Running --> Running: Device page choice changed
  Running --> Off: stop, Talk AI, settings change or server end
  Running --> Ended: the session fails or ends by itself
  Ended --> Off: switch off
```

| State | Fields | What holds |
|---|---|---|
| `Off` | `requested` false, no live owner | No session. A start stamped with the current generation may begin. |
| `Waiting` | `awaiting` holds the server and the generation | The switch waits up to 125 s for its bundled server, polling every 50 ms. The wait ends early when the generation moves on or the run ends. |
| `Placing` | Inside `start_realtime_session` | The start drains the previous owner (up to 3 s), moves the generation on, sets `requested`, and places the new owner under the state lock after reading its ticket again. |
| `Running` | `requested` true, the owner's session neither stopping, closed nor failed | Captions and finals flow. A change of the Device page's choice restarts the session with `restarting` set, so the switch stays on. |
| `Ended` | `requested` still true, the owner's session closed or failed | The session ended without a stop. The switch shows off with the reason; `requested` stays true until an invalidation. |

| From | Event | To | Effect |
|---|---|---|---|
| `Off` | `/set/enable/transcription_*` or `/run/start_realtime_asr` | `Waiting` or `Placing` | The receiving thread stamped `_realtime_generation` on the request; each step of the start checks it under the state lock. |
| `Off` | Settings' resume (`settings_resume`) after the user stopped the bundled server during the pause, or, for Mic input, after a loss of mute sync since Mic input last started | `Off` | `enable_realtime_toggle` answers `false` and starts nothing, and the switch shows off (RO-27). |
| `Running` | The same declined resume while a session runs, as one a start on Settings' page turned on before it counted as Mic input's start | `Running` | `enable_realtime_toggle` starts nothing, tells the switch, and answers what it shows, `true`, read under the switch's lock (RO-27). |
| `Waiting`, `Placing` | `/run/stop_realtime_asr` (immediate), `/set/disable/transcription_*`, Talk AI's claim, the end of the run | `Off` | `invalidate_locked` moves the generation on, which also cancels the model list request, clears `requested` and `server_runs`, and asks the owner's session and delivery to stop. The start answers `realtime_stale_start`. |
| `Placing` | The previous owner does not end within 3 s | `Off` | The start fails with `realtime_previous_owner_busy`, revokes the epoch and invalidates the source. |
| `Running` | A stop, Talk AI's claim, a settings change for the source, or the end of its bundled server's run | `Off` | The same invalidation. A server end acts only on sessions bound to that run (`asr_server_ended`). The bundled server is released once no switch start, session or recorder VAD uses it. |
| `Running` | The session fails or ends by itself | `Ended` | `realtime_ended` tells the switch, with the reason, through `tell_realtime_toggle`. |

### Talk AI's audio

The pure state of a conversation is in [Talk AI conversation](reference/state-machines.md#talk-ai-conversation). This diagram is the core's side: the session in `Core::talk_ai` (lock level `TalkSession`), its `phase`, and the audio that `/set/enable/talk_ai_audio` places. `AudioPlaced` and `Sending` both have the phase `ready`; they differ in `sending_audio`.

```mermaid
stateDiagram-v2
  accTitle: Talk AI's audio
  accDescr: The core's side of a Talk AI conversation, from the start to the audio being sent, and what ends it.
  [*] --> Idle
  Idle --> Connecting: /set/enable/talk_ai
  Failed --> Connecting: /set/enable/talk_ai
  Connecting --> Ready: the service is ready
  Ready --> AudioPlaced: talk_ai_audio places the audio
  AudioPlaced --> Sending: first block not held back by VRChat
  Connecting --> Idle: stopped by the app
  Ready --> Idle: stopped by the app
  AudioPlaced --> Idle: stopped by the app
  Sending --> Idle: stopped by the app
  Connecting --> Failed: failure or closed by the service
  Ready --> Failed: failure or closed by the service
  AudioPlaced --> Failed: failure or closed by the service
  Sending --> Failed: failure or closed by the service
```

| State | Fields | What holds |
|---|---|---|
| `Idle` | No session, or a session the app stopped (`Closed::Stopped`) | `/get/data/talk_ai_status` answers `phase: "idle"`. |
| `Connecting` | `phase` `connecting` | The `talk-ai` thread connects and sends the settings. |
| `Ready` | `phase` `ready`, `audio` `None` | `/run/talk_ai_status` told the UI. The microphone is still speech recognition's. |
| `AudioPlaced` | `audio` placed, `sending` false | Talk AI holds the microphone and recognition on it has stopped. The `talk-ai-audio` thread opens the output, then the microphone. The answer's audio is dropped (`Audio::push`), and `/set/data/talk_ai_interrupt` and `talk_ai_end_turn` answer `talk_not_ready`. |
| `Sending` | `sending` true, `stopped` false | The microphone's audio goes to the service and the answer plays. |
| `Failed` | `phase` `failed` with an error code | The audio, the screen or the service failed, or the service closed the connection. The media stop and the microphone is let go. |

| From | Event | To | Effect |
|---|---|---|---|
| `Idle` or `Failed` | `/set/enable/talk_ai` with the consent | `Connecting` | Starts the `talk-ai` thread under the session lock. A failed session is not open (`Session::open` counts only `connecting` and `ready`), so the start stops it and makes a new session. |
| `Connecting` | `Event::Ready` on the `talk-ai` thread | `Ready` | Sets the phase and sends `/run/talk_ai_status`. |
| `Ready` | `/set/enable/talk_ai_audio` | `AudioPlaced` | See [the order of the audio start](#the-order-of-the-audio-start). |
| `AudioPlaced` | The first microphone block that VRChat does not hold back, with a rate and channels | `Sending` | `sending` is stored true in the capture callback, before the block is sent. Nothing sets it back to false. Only `stopped` clears `sending_audio`. The `talk-ai-audio` thread sees it on the next turn of its playback loop, which waits up to 20 ms for the answer's audio, and sends `/run/talk_ai_status` once, under the session's lock and the state's (RO-23). |
| Any open state | `/set/disable/talk_ai`, a change of its settings, a screen stop or the end of the run | `Idle` | `Session::stop` cancels the talk and calls `stop_media`, which sets `stopped`, drops the microphone's lease at once and stops the screen. |
| Any open state | A failure of the audio thread or the screen | `Failed` | `fail` stops the media and sets the error code. |
| Any open state | The service closes the connection or it is lost (`Closed::Failed`) | `Failed` | `on_update` stops the media and sets the phase and the error code. `Closed::Stopped`, which comes after a stop by the app, gives `idle`. |

#### The order of the audio start

`start` in `talk_ai/audio.rs` runs these steps in this order.

1. Outside any lock, it resolves the microphone the conversation records.
2. Under the session lock, it checks the session (`phase` `ready`, the `session_id`, no audio yet), the indicator, the output and its consent and the feedback check (#1402), then claims the microphone. It lets go of the session lock.
3. Without the session lock, it stops the recognition on the microphone: `set_disable_transcription`, `stop_realtime_for_recorder`, then `drain_realtime`, which waits up to 3 s. If the drain fails, the start answers 409 `talk_microphone_in_use` and the lease is dropped.
4. It sends `/set/disable/transcription_send` `false`.
5. Under the session lock again, it checks that the session is the same one (`Arc::ptr_eq`) and that the run is not ending, and under the state's lock that the phase is still `ready`. Then it places the audio and the lease.
6. It starts the `talk-ai-audio` thread and answers with the status. `sending_audio` in that answer is normally false.
7. Meanwhile, the new thread opens the microphone, and `sending` turns true in the capture callback, on the capture thread (`astarot-asr-capture` on Windows), when the first microphone block arrives that VRChat does not hold back and that has a rate and channels (`AudioPlaced` to `Sending` above). The `talk-ai-audio` thread sees it on the next turn of its playback loop and sends `/run/talk_ai_status` once (RR-16). Nothing orders either against the answer of step 6: they usually come after the answer, but can come before it (RO-23).

### A message

No enum holds a message's state: the state is where `process_message_stamped` (`native/core/src/controller/messages.rs`) is. A message goes through these steps in this order.

1. It arrives. A typed chat runs on a dispatcher worker, with the voice generation stamped on receipt. A recorder transcript runs on its transcription thread. A realtime final runs on `realtime-finals`, after `realtime-captions` admitted it on arrival. OCR runs on its own thread.
2. A microphone message is refused while VRChat holds the microphone back (`mic_held_back`). Any message is refused when `current()` is false: the run is ending, or the guard of its delivery epoch or generation no longer holds.
3. It is admitted: an immutable `Snapshot` of the settings, taken under the language lock, and a chatbox number from `ChatboxOrder`. A realtime final was admitted when it arrived.
4. It may end without outputs: the word filter takes it, it waits in the message box to be checked (#1622), or it repeats the previous line. Its chatbox number is spent.
5. When the voice reads the original, the original goes to the speech queue before translation.
6. It is translated, one thread for each target slot, joined in slot order.
7. The outputs run in this order: the chatbox, the translated speech, the realtime microphone's voice, the small and large overlays, the clipboard, the UI, WebSocket, the conversation log. `current()` is read before each of them.
8. The translation history is written, and typed chat and realtime finals return their result.

How the row of a realtime final settles (`delivered`, `not_delivered`, `failed`) is in [Realtime captions and delivery outcomes](data-and-persistence.md#realtime-captions-and-delivery-outcomes).

## Generations and order numbers

The core keeps late work from acting on newer state mostly with numbers that move on, not with locks held across the work. A number is read when the work begins and compared before each effect.

| Number | Code | Moved on by | Compared at | Keeps from happening |
|---|---|---|---|---|
| Delivery epoch, per source | `Transcription::epochs`, `revoke` | The user turning a switch off, a failed start or a pipeline error, VRChat holding the microphone back or letting it go, losing mute sync, the end of the run | `publication_guard` and `guard_for`, before each output. A recorder reads it at each piece of audio and before each engine request (`Hold::epoch`) | A late result of a run that was turned off reaching an output, and audio heard before VRChat held the microphone back reaching an output, or the engine in a request admitted after that (RR-02) |
| Recorder revision, per source | `Transcription::revisions` | Each restart, stop and pipeline error of a recorder. Turning a switch off that is on also moves it before the off waits for the source's lock, only from the value read before the switch was found on. When something moved it in between, the off reads the switch again, so a volume meter another off started meanwhile keeps its revision. Losing mute sync moves Mic input's revision the same way while its switch is on, under the OSC mute lock (RR-03) | `on_recorder_event`, `recorder_failed` | The events or the failure of an older recorder acting on the new one |
| Mute sync losses | `Transcription::mute_sync_losses` | Each loss of mute sync, before the loss writes Mic input off. The receiving thread stamps it on `/set/enable/transcription_send` as `_mute_sync_losses` | Mic input's start on the recorder, before it starts and again after it. Settings' resume of Mic input, against the count Mic input last started with (`Transcription::mic_on_losses`), which a start that turned Mic input on takes | A start of Mic input received before mute sync was lost, or under way when it was lost, turning the microphone on after the loss (RR-03). Settings' resume turning Mic input on again after a loss stopped it (#1999) |
| Device generation, per source | `AudioDevices` | Switch requests, device choices, device loss | Device reconciliation | A queued reconciliation acting after a newer change |
| Realtime generation, per source | `realtime_asr::State::generation`, `advance` | Every invalidation and every placement of a session. The receiving thread stamps it on a request as `_realtime_generation` | Each step of a start, and the delivery's `current` check | A start or a result of an older session acting after a stop |
| Server slot generation | `SpeechServers` (`native/speech-server/src/servers.rs`) | Each start, stop, end and close of a profile's server | A start or a stop that names a generation | A late stop or end acting on a newer server ([Bundled server lifecycle](reference/state-machines.md#bundled-server-lifecycle)) |
| Microphone epoch | `MicrophoneArbiter` | Each Talk AI claim | `Ticket::current` | A recognition start in flight keeping the microphone after Talk AI took it |
| Voice generation | The speech bus's epoch and each source's epoch (`native/tts/src/scheduler.rs`) | A stop, a mute, TTS turned on or off, the end of the run, `cancel_mic_voice` | Before speech plays. Typed chat has it stamped on receipt (`_voice_generation`); a realtime final takes it on arrival | Speech of a request from before a stop playing after it |
| Chatbox order | `ChatboxOrder { admitted, sent }` | `admitted` at each admission; `sent` only when a send went out | Under the same mutex as the send | An older message reaching the chatbox after a newer one |
| Talk AI playback generation | `Audio::playback` | `interrupt` | `push` and `play` | Audio of an answer that was cut playing |
| History generation | `history_generation` in the settings | A change of the translation's destination | The translation history | History of another destination going with a request |

## Shared state

| State | Kind | Written by | Read by |
|---|---|---|---|
| The source's lock and device generation | `AudioDevices` (plain mutex) | Switch and meter handlers, device reconciliation, the failure thread, the realtime start | The same |
| `Legacy` slot, per source | Mutex in `Transcription` | `reconfigure`, `stop_legacy` | Handlers; `recorder_level` with `try_lock` |
| `revisions`, `epochs` | Atomics (`SeqCst`) | See [Generations and order numbers](#generations-and-order-numbers) | Recorder events, delivery guards, the recorder's listener and transcription thread (`epochs` only) |
| `mic_paused` | Atomic | `held_back`, under the OSC mute lock | The recorder's listener |
| Realtime state | `Realtime::state` (plain mutex) | Handlers, the follow thread, the server end, the delivery's `on_error`, Talk AI, the recorder's start, the end of the run | The delivery's `current` on the caption, finals and overlay threads; the generation stamp |
| Realtime toggle | `Realtime::toggle` (plain mutex) | Handlers, the follow thread, `VadUser`, the launch thread, the server end | The same |
| Session and delivery queues | Mutexes and condvars in `native/transcription/src/realtime/` | The session thread, `realtime-captions` | `realtime-captions`, `realtime-finals` |
| Microphone arbiter | Mutex, taken last | Talk AI's claim, the lease's drop | Recognition starts |
| Chatbox order | `Messages::chatbox` mutex, held across the send | The admitting threads and the sending threads | The same |
| Language and engine settings | `Core::language_lock` (`OrderedMutex`, level `Language`) | Language, tab and engine setters; `fall_back_to_local`; the recognition engine's language fallback (`fallback_unsupported_transcription_languages`) | `Snapshot::capture` |
| VRChat mute | `Adapters` mute mutex | The OSC receive and query threads | `mic_held_back`, in each message's `current()` |
| Speech bus | Mutex in the scheduler | Message threads; stops and mutes | The speech worker |
| Talk AI session | `Core::talk_ai` (`OrderedMutex`, level `TalkSession`) | Handlers, the end of the run | Status, handlers, the `talk-ai-audio` thread's notice that `sending` rose |
| Talk AI `State` | Mutex | The `talk-ai` thread (`on_update`), handlers, the workers' `fail` | Status, handlers, the `talk-ai-audio` thread's notice that `sending` rose |
| Talk AI `Audio` | Atomics `stopped`, `sending`, `overrun`; mutex `playback` | The capture callback (`sending`), `stop_media` and `push` (`stopped`), `interrupt` (`playback`) | Status, `push`, `control`, `play` |

[`lock_order.rs`](../../native/core/src/controller/lock_order.rs) checks the order of the core's own locks in debug builds. The locks of the parts above are plain mutexes, which it does not check. The order observed in realtime recognition is the follow lock, then the toggle, then the state, then a session; the source's lock comes before the state, and the arbiter comes last.

## Ordering assumptions

Each row is an order that the code relies on. "Enforced by" says what keeps it; "only the code's order" means nothing would stop a change from breaking it.

| ID | The order | Where | Enforced by | Pinned by |
|---|---|---|---|---|
| RO-01 | Requests under one lock key run one at a time, in arrival order, and the receiving thread stamps their generations before they wait. Nothing orders a request against the recognition threads. | `dispatch.rs` | The lock key's queue | `requests_under_one_lock_run_in_order_and_others_run_beside_them` (`native/core/tests/dispatch.rs`) |
| RO-02 | A notification that a handler sends goes out before the handler's answer: both go into the one output from the handler's thread. A notification from another thread has no order with the answer. | `Core::run`, `Output::answer` | Only the code's order | None |
| RO-03 | Talk AI claims the microphone before it stops speech recognition, and a recognition start reads its ticket again where it places its recorder or its session. | `microphone.rs`, `set_enable_transcription`, `start_realtime_session`, `talk_ai/audio.rs` | The arbiter's epoch and the source's lock or the realtime state lock | The unit tests in `microphone.rs`; `talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server` and the two tests after it in `native/core/tests/realtime_servers.rs` |
| RO-04 | The arbiter's lock is taken last and never held across a wait. | `microphone.rs` | Only the code's order (the module comment says so) | None |
| RO-05 | A recorder's revision moves on before the old recorder stops. A transcript's guard keeps the delivery epoch its audio was heard in, which the recorder hands in with it, not an epoch read when it arrives (#278, RR-02). When a switch that is on is turned off, the revision moves on before the delivery epoch is revoked, both before the off waits for the source's lock (RR-01). Losing mute sync does the same for Mic input while its switch is on, under the OSC mute lock, before it writes the switch off (RR-03). A Mic input start that stops because sync was lost during it moves the revision on and writes the switch off before a volume meter takes a new revision, so the loss's cut-off, which reads the switch, leaves the meter's revision (RR-03). | `reconfigure`, `on_recorder_event`, `set_disable_transcription`, `lose_mute_sync`, `set_enable_transcription`, `transcribe` in `recorder.rs` | Atomics and the code's order | `a_transcript_handed_in_while_turning_off_waits_for_the_source_reaches_nothing` (unit test in `transcription.rs`), for a switch turned off while another request holds the source's lock (RR-01). `a_transcript_handed_in_after_mute_sync_is_lost_reaches_nothing` (unit test in `transcription.rs`), for losing mute sync while another request holds the source's lock (RR-03). `an_off_spares_the_volume_meter_another_off_started_after_it_found_the_switch_on` (unit test in `transcription.rs`), for two offs that do not share a lock, the user's and Talk AI's. `a_revocation_drops_what_was_heard_before_it_and_transcripts_carry_their_epoch` (`native/transcription/tests/recorder.rs`), for the epoch a transcript carries (RR-02). Nothing pins the rest directly |
| RO-06 | A stop either waits for an engine request or the request does not start. | `Asking` in `recorder.rs` | The `asking` mutex | `turning_recognition_off_waits_for_the_engine_and_drops_what_it_answers` (`native/core/tests/transcription.rs`), `stop_within_reports_in_flight_request_and_drops_late_result` (`native/transcription/tests/recorder.rs`) |
| RO-07 | A recorder failure is handled on a thread of its own, so the capture thread never takes the source's lock. A stop that holds that lock waits in `capture.stop()`. | `on_recorder_event` | Only the code's order; not stated in the code | None |
| RO-08 | When VRChat holds the microphone back, the recorder is paused before the delivery epoch is revoked, under the OSC mute lock, and each message reads `mic_held_back` again. When VRChat lets go after a mute, the epoch is revoked again before the pause is lifted. The capture marks each piece of audio with the epoch, then the pause, when it hands the audio over, and the listener reads them in the same order, so audio marked with the mute's epoch is marked paused too, or, when VRChat let go after the capture read the epoch, carries an epoch that is no longer current. A piece whose epoch the capture read after the second revocation and whose pause it read after the pause was lifted is heard: it was handed over as VRChat let go. The marks tell when the capture handed the audio over, not when the microphone captured it, so a piece the device captured earlier but handed over after VRChat let go is heard. Audio that waited for the listener through a mute is dropped by its marks. What the recorder heard before the revocation is not asked about in a request it admits after the revocation (`Asking::begin`). A request it admitted before may still send that audio after the revocation, and the result of an engine request that spans the mute keeps the epoch from before it, so it is dropped (RR-02). | `mic_mute_hooks`, `process_message_stamped`, `listen` and `transcribe` in `recorder.rs` | The mute lock and the code's order, stated in `held_back` and `Hold` | The mute tests in `native/core/tests/recognition_revocation.rs`, for text waiting in translation and for an engine request that spans the mute (RR-02). `a_revocation_drops_what_was_heard_before_it_and_transcripts_carry_their_epoch` (`native/transcription/tests/recorder.rs`) and the unit tests in `recorder.rs`, for what the recorder heard before a revocation. `audio_marked_as_vrchat_lets_the_microphone_go_reaches_nothing` and `only_letting_the_microphone_go_after_a_mute_moves_the_epoch` (`transcription.rs`), for VRChat letting go between the capture's two reads and for the first report. Nothing pins the order of the pause and the revocation |
| RO-09 | An engine change writes the engine before it reads the switch, and an enable writes the switch before it reads the engine, so one of them sees the other. | `languages.rs`, `set_enable_transcription` | The settings mutex; not stated in the code | `changing_the_engine_stops_the_recorder_that_used_the_old_one`, run one after the other |
| RO-10 | The recorder and realtime recognition hand a source over under the source's lock: realtime recognition is invalidated and drained before a recorder starts, and the recorder stops before realtime recognition places its session. | `transcription.rs`, `start_realtime_session` | The source's lock | `realtime_recognition_taking_the_microphone_over_keeps_what_the_recorder_heard` |
| RO-11 | A realtime start acts only while the generation stamped on receipt is current. A stop moves it on and ends the start's model list request. | `realtime_asr.rs` | The generation under the state lock, and `Cancel` | `a_stop_ends_a_start_that_waits_for_the_model_list` (`native/core/tests/realtime_asr.rs`) |
| RO-12 | A new session is placed only after the previous owner's threads ended, `realtime_ended` included. | `drain_realtime` | A wait of 3 s; after it, `realtime_previous_owner_busy` | `a_switch_turned_off_and_on_while_the_server_does_not_answer_starts_again` |
| RO-13 | The switch hears a restart's outcome, not the old session's end: `restarting` is set before the invalidation and is lifted with the outcome told, under the toggle lock (#1702). | The restart in `realtime_asr.rs` | The toggle lock | `the_captions_listen_to_the_device_pages_microphone_unless_overridden`, `a_switch_turned_off_during_a_restart_goes_off_without_a_reason` |
| RO-14 | A bundled ASR server is not stopped while a switch start or restart is in flight, or while a recorder's VAD uses it. A server's end acts only on the sessions bound to that run. | `release_asr_server`, `asr_server_ended` | `starting` and `vad_users` under the toggle lock; the run number | `native/core/tests/transcription_vad.rs`; the launch takeover test in `realtime_servers.rs` |
| RO-15 | For each realtime item, the final row comes before `translated`, which comes before `outcome`, and each item is settled once. | `delivery.rs` | The reader thread's order and the `pending` set | `native/transcription/tests/realtime_delivery.rs` |
| RO-16 | A realtime final takes its settings, its chatbox number and its voice generation when it arrives, on the reader thread, before it waits for translation. The word filter decides on arrival only while each microphone line is checked before it is sent (`MIC_CONFIRM_BEFORE_SEND`, #1622, in `mic_line_check`); otherwise the filter is read when `realtime-finals` processes the final, so a filter changed while it waits applies to it. | `realtime_delivery` | The arrival order on one thread | `a_final_keeps_the_languages_it_arrived_with_while_it_waits_to_be_translated`, `a_chat_typed_while_a_final_waits_is_not_replaced_by_that_final_in_the_chatbox` |
| RO-17 | A message's settings are fixed when it is admitted. Its output switches and routes are read again right before each output, except the overlay's speaker and OCR caption routes, which come from the snapshot, and a queued realtime small-log picture (RR-14). The chatbox of the microphone and of typed chat, which have route switches (`mic_chatbox`, `chat_chatbox`), goes out only when its route was on at admission (`snapshot.route_on`) and is still on at the send: a route turned on during translation does not send that message. Listening's chatbox has no route switch (`chatbox_route` gives `None`). | `Snapshot::capture`, `process_message_stamped` | The language lock and a copy; a read at each output | The realtime and message tests above |
| RO-18 | An older message never reaches the chatbox after a newer one went out. The comparison and the send happen under one mutex, and only a send that went out moves the order on. A message skipped this way is written to `process.log` without its text, and a row of the user's own says so (#1999). | `ChatboxOrder` | The numbers | `only_a_message_that_went_out_moves_the_chatbox_order_on` (unit test in `messages.rs`); `a_microphone_line_that_loses_its_chatbox_turn_says_so_on_its_row_and_in_the_log` and `a_typed_message_that_loses_its_chatbox_turn_says_so_in_its_answer_and_in_the_log` (`native/core/tests/messages.rs`) |
| RO-19 | The outputs run in the order of [A message](#a-message), and the translated speech is asked for before the VR overlay is drawn (#556). | `process_message_stamped` | Only the code's order | `the_translated_speech_is_asked_for_before_the_vr_overlay_is_drawn` |
| RO-20 | Translations keep the order of their slots. | The translation step of the pipeline | The join order | `several_destinations_translate_at_the_same_time_and_keep_their_slots` |
| RO-21 | Speech of a request received before a stop does not play after it. | The stamp and the speech bus | The voice generation | `a_stop_or_mute_cancels_speech_and_a_stale_stamp_is_refused` |
| RO-22 | Talk AI's audio is placed only on the session that asked, while it is still `ready` and the run is not ending. | `start` in `talk_ai/audio.rs` | `Arc::ptr_eq`, the phase and the shutdown check under the session lock | None for the refusals |
| RO-23 | `sending_audio` rises in the capture callback, on the capture thread (`astarot-asr-capture` on Windows), at the first microphone block that VRChat does not hold back and that has a rate and channels; while VRChat holds the microphone back, blocks do not raise it (RR-18). The `talk-ai-audio` thread that opens the capture starts before `/set/enable/talk_ai_audio` builds its answer, so the flag usually rises after the answer but can rise before it. The `talk-ai-audio` thread sees the rise on the next turn of its playback loop, which waits up to 20 ms for the answer's audio, and sends `/run/talk_ai_status` once. It reads and sends the status under the session's lock and the state's, while the audio is still the open conversation's. A stop takes them to stop the audio, so what the stop says comes after the notice, and no notice follows a stop (RR-16). The notice has no order with the answer either (RO-02): an answer that read the status just before the rise can come after the notice and say false, until the UI reads the status again a second later. | `talk_ai/audio.rs` (`play`, `tell_sending`) | Nothing orders the rise or its notice against the answer; the session's and the state's locks order the notice against a stop | `the_status_is_sent_once_the_voice_starts_to_go_out` (`native/core/tests/talk_ai.rs`), for the notice. `talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server` waits for the flag (#1987) |
| RO-24 | Nothing new is written to the service after Talk AI stops, and late audio of an answer that was cut is dropped. A write that passed its `Cancel` check just before the stop can still go out after it, because `Talk::cancel` does not join the `talk-ai` thread. | `native/talk-ai/src/session.rs`, `conversation.rs`; `Audio` | `Cancel` before each write; the answer's ID and the playback generation | `nothing_goes_to_either_service_after_the_stop` (`native/talk-ai`) |
| RO-25 | At the end of the run, `shutdown_requested` is set first, Talk AI stops before speech recognition, realtime recognition is closed and invalidated before its drains, and speech recognition stops before the speech servers. | `subsystem.rs`, `close_realtime` | The phase order | `the_parts_stop_phase_by_phase_in_the_order_they_always_did`, `shutdown_closes_running_sessions` |
| RO-26 | Losing mute sync writes Mic input off under the OSC mute lock, without the source's lock, and leaves the recorder's stop to a thread of its own, which takes that lock. Under the source's lock the switch key decides. That thread stops only a recorder that recognizes Mic input while the key is off, and then tells the UI the switch is off. A switch or meter request that takes the lock first stops that recognition before it acts, so Mic input turned on after the loss stays on, and a meter change does not recognize again. Mic input's ON carries how many times mute sync had been lost when the queue received it (`_mute_sync_losses`). Under the source's lock, a start received before a loss answers `false` without starting, and a start under way when the loss comes stops what it started and answers `false`. A start that did not come through the queue counts from when its handler began. The thread's notification has no order with a start's answer (RO-02). When the loss comes after the start's last check of the count, and the start reads the key before the loss writes it off, the answer is `true`, and if it goes out after the thread's `false`, the switch shows on while the recorder is off. On the realtime path (`realtime_toggles`), the thread turns realtime recognition of Mic input off as before, also when it was turned on after the loss; the switch's state tells the UI. | `lose_mute_sync`, `after_mute_sync_lost`, `end_recognition_left_on`, `stamp_mute_sync`, `set_enable_transcription`, `set_enable_check`, `set_disable_check` | The source's lock, the switch key and the count of losses. Nothing orders the notification against the answer | `a_start_received_before_mute_sync_is_lost_answers_off_and_one_received_after_stays_on`, `the_stop_of_lost_mute_sync_closes_the_recorder_it_cut_off_and_says_the_switch_is_off`, `mic_input_turned_on_before_the_stop_of_lost_mute_sync_stays_on` and `the_meter_changed_before_the_stop_of_lost_mute_sync_does_not_recognise_again` (unit tests in `transcription.rs`). `a_start_under_way_when_mute_sync_is_lost_answers_off_and_a_start_after_it_stays_on` (`native/core/tests/transcription.rs`), for a start under way when sync is lost and for Mic input turned on again after it. Nothing pins the order of the thread's notification and an answer |
| RO-27 | Settings' resume of Mic input (`settings_resume`) is declined when mute sync was lost since Mic input last started, on the recorder and on the realtime path: it answers `false` and starts nothing, as a resume after the user stopped the bundled server does. The resume compares the count of losses it was received with (`_mute_sync_losses`) with the count Mic input last started with. Only a start that turned Mic input on takes its count, never a lower one: an ON answered `true`, with the count it was received with, and, where realtime recognition runs the switches, a start on Settings' page (`/run/start_realtime_asr`), with the count as its handler begins, since the switch shows that session. An ON that failed takes nothing. On the realtime path, a declined resume answers what the switch shows once it is told the state, read under the switch's lock (`publish_realtime_toggle_shown`): `true` while a session runs, as one a start on Settings' page turns on before it counts as Mic input's start, and a resume that comes between, on its own lock key, finds; `true` too while a restart on the Device page's choice keeps the switch on. A notification from another thread after that has no order with the answer (RO-02): when a start on Settings' page turns the session on after the resume read the switch, and its notice that the switch is on goes out before the resume's `false`, the switch shows off while the session runs, until what it shows changes again. The other way round, when the resume read the switch on while a start on Settings' page ran its session, and the start then fails and its notice that the switch is off goes out before the resume's `true`, the switch shows on while nothing runs, until what it shows changes again. The switch's requests take turns under one lock key (RO-01), so the counts follow the order the queue received them in. A loss after the resume was received does not decline it; the loss then stops Mic input as it does while Mic input runs (RO-26). A plain `/set/disable/transcription_send` while Settings is open does not decline the resume. | `resume_declined`, `mic_started`, `set_enable_transcription`, `enable_realtime_toggle`, `start_realtime` | The lock key `/lock/set/transcription_send` and the count of losses. Nothing orders the notice of a start on Settings' page against the resume's answer | `settings_resume_after_a_loss_of_mute_sync_answers_off` (unit test in `transcription.rs`), `a_declined_resume_answers_what_the_switch_shows` (unit test in `realtime_asr.rs`), `closing_settings_after_mute_sync_was_lost_does_not_resume_mic_input`, `a_start_of_mic_input_that_failed_after_mute_sync_was_lost_does_not_let_settings_resume_it`, `a_start_on_the_settings_page_after_mute_sync_was_lost_turns_mic_input_on`, `a_start_on_the_settings_page_does_not_turn_the_recorder_on_again_after_mute_sync_was_lost` (`native/core/tests/recognition_revocation.rs`). Nothing pins the order of a page start's notice and the resume's answer |

## Risky orderings

These interleavings were found by reading the code on 2026-12-09. None was reproduced, and no test covers them. "Confidence" is how sure the reading is that the interleaving can happen, not how likely it is in use.

| ID | Interleaving | Code | What happens | Confidence |
|---|---|---|---|---|
| RR-04 | The run ends while an enable is between its start and the `Legacy` lock (for example inside `drain_realtime`). `stop_transcription` calls `stop_legacy` without the source's lock. | `stop_transcription`, `set_enable_transcription` | The enable opens the capture after the stop; it runs until the process exits. Its events are dropped. | Medium-low |
| RR-06 | The Device page's choice changes while a realtime start lists the endpoints outside its locks. The follow thread finds no owner yet and returns. | `start_realtime_session`, `follow_device_choice` | The session starts on the old choice and nothing checks again. | Medium |
| RR-07 | A plain `/set/disable/transcription_*` is queued behind an enable that waits for its bundled server. They share a lock key. | `dispatch.rs`, `enable_realtime_toggle` | The disable is answered 423 after 20 s without running. The main window cancels with the immediate `/run/stop_realtime_asr` instead; a settings pause uses the plain disable. | High for a sender of the plain disable |
| RR-08 | A realtime session ends by itself. `requested` stays true until an invalidation, which an external server or a server started from the settings page never brings. | `realtime_ended`, `realtime_active` | The meter stays refused, the proxy conversation and the flow panel treat the source as listening, and downloads refuse to replace the ASR model. | Medium |
| RR-09 | A partial caption passes the `current` check, then the switch goes off, then the row is sent without the lock. | `publish_caption` | A partial can reach the UI after the switch went off. How the UI treats it was not checked. | Low-medium |
| RR-11 | A typed chat that loses its chatbox place to a newer realtime final still asks for its speech. | `process_message_stamped` | The voice speaks the newer message, then the older one, while the chatbox showed only the newer one. | High for the mechanism; whether it matters is a design question |
| RR-12 | A realtime microphone final that the chatbox step did not send becomes `superseded`, whether the order skipped it (`Chatbox::Superseded`) or it was withheld at the send (`Chatbox::Withheld`). | `process_message_stamped`, `io_trace_chatbox` | A realtime row is marked `superseded` when the VRChat switch or route went off during translation, or when there is no OSC link, instead of `vrchat_off`. | Medium |
| RR-13 | A send holds the chatbox mutex while it waits for the OSC gate, and a change of the OSC destination holds the gate while it restarts receiving. | `process_message_stamped`, `admit_message`, the OSC adapter | Every chatbox send waits, and so does the admission of realtime microphone finals on `realtime-captions`, which needs the same mutex. Caption reading stalls meanwhile. | Medium-high |
| RR-14 | The overlay reads the speaker and OCR caption routes from the snapshot, and a queued realtime small-log picture checks only the end of the run. | `process_message_stamped` | A route turned off while a line translates still draws that line, and turning Listening off does not stop a picture already queued. The code says so in a comment for the second case. | Medium for the first, high for the second |
| RR-15 | The clipboard, WebSocket and the UI push each read `current()` and then act without a lock. | `process_message_stamped` | A stop that lands in between still lets that one output through. | Low |
| RR-17 | The service sends an answer's audio before `sending` rose (RO-23). | `Audio::push` | The audio is dropped. `the_answer_into_the_virtual_microphone_goes_quiet_while_the_voice_is_muted` (`native/core/tests/talk_ai.rs`) sends its first answer without waiting for `sending_audio`, so that answer may be dropped by `push` instead of muted by the voice. Whether the test's later waits hold in that case was not checked. | Medium for the drop, low for the test |
| RR-18 | VRChat holds the microphone back from the start of the audio. | The capture callback in `talk_ai/audio.rs` | `sending` never rises: interrupt and end turn answer `talk_not_ready`, and answers are dropped. Once it has risen, `sending_audio` stays true while the microphone is held back. | Medium |
| RR-19 | `stop_media` drops the microphone's lease at once; the `talk-ai-audio` thread closes the capture later. | `stop_media`, `run` in `talk_ai/audio.rs` | A recognition start can open the microphone while Talk AI's capture still runs. The effect on each platform was not checked. | Medium for the order, unknown effect |
| RR-20 | `/set/disable/talk_ai_proxy` answers before the worker handles `End`. | `talk_ai/proxy.rs` | The answer still shows the session open, and `/set/enable/talk_ai` right after it can answer `talk_already_running`. The worker can sit in a 5 s capture open before it sees `End`. | Medium |
| RR-21 | An old session's `Closed` notice comes after a newer start's answer. | `on_update`, `src-ui/logics/talk_ai/talkView.ts` | The UI does not compare `session_id`, so it can show the new session as idle. The window is about 20 ms after a cancel. | Low |

## Past incidents

Incidents and flaky tests on this path in the two months before 2026-12-09 whose cause was an order. The list is not complete: the weekly list of flaky tests for 2026-11-30 to 12-06 was not read item by item. A risky ordering that a later change fixed is moved here too, with its RR number beside the change.

| Change | Date | What failed | The order assumed | Fix |
|---|---|---|---|---|
| #2093 | 2026-12-10 | Found by reading, not seen in use (reproduced by a unit test and a test in `native/core/tests/recognition_revocation.rs`): Settings pauses the switches while it is open and resumes them as it closes. When mute sync was lost meanwhile, the loss wrote Mic input off and told the UI that the microphone was stopped, but the resume turned Mic input on again with mute sync off | That what Settings paused is still to be resumed when it closes. The loss had stopped Mic input since | Settings' resume of Mic input is declined when mute sync was lost since Mic input last started (RO-27) |
| #2090 (RR-16) | 2026-12-10 | `talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server`, the flaky test that #1987 fixed, read `sending_audio` false right after the switch's answer. The core answered before the flag rose and told nothing when it rose, so a window learned it only at its next read of the status, up to a second later (reproduced by a test in `native/core/tests/talk_ai.rs`) | That the answer says the voice is sent, or that a notice says so when it rises | The `talk-ai-audio` thread sends `/run/talk_ai_status` once when it sees `sending` risen, under the session's and the state's locks (RO-23). The answer still usually says false |
| #2036 (RR-03) | 2026-12-10 | Found by reading, not seen in use (reproduced by unit tests and a test in `native/core/tests/transcription.rs`): Mic input turned on again after mute sync was lost, before the loss's thread had the source's lock, found the recorder the loss had cut off and answered `true`. The thread then stopped that recorder and told nothing, so the switch showed on with nothing recording. A start under way when sync was lost answered `true` with the switch off. While Mic input was on, the loss also left the recorder's revision current until the thread had the lock, so what the recorder handed in meanwhile reached the outputs | That the thread stops the recorder that ran when sync was lost, and that the delivery epoch alone refuses what comes after the loss. The thread stopped whatever ran when it had the lock, and a start took the cut-off recorder for running | While the switch is on, the loss moves the revision on before it revokes the epoch (RO-05). Under the source's lock the switch key decides: the thread stops only recognition left on while the key is off and tells the UI the switch is off, and a switch or meter request stops that recognition first. A start received before the loss, or under way when it comes, answers `false` (RO-26) |
| #2024 (RR-02) | 2026-12-10 | Found by reading, not seen in use: when VRChat held the microphone back and let it go while the recorder's engine request ran, the utterance from before the mute was delivered, and audio queued before the mute was sent to the cloud engine during it (reproduced by tests in `recognition_revocation.rs`) | That a transcript's guard made when its result comes refuses what was heard before a revocation. The guard read the epoch of that moment, and the recorder did not know the epoch | The recorder reads the delivery epoch. What it heard before a revocation is not asked about in a request it admits after the revocation, and a transcript carries the epoch its audio was heard in, which its guard keeps (RD-05). The recorder is paused before the epoch moves, and the epoch moves again before the pause is lifted (RO-08). Audio waiting for the listener carries the epoch and the pause it came in, and the server VAD drops what it held for a session still opening when it is reset |
| #2010 (RR-01) | 2026-12-09 | Found by reading, not seen in use: a transcript the recorder handed in after the user turned its switch off, but before the off had the source's lock, reached every output (reproduced by a unit test) | That the off's revocation refuses what comes after it. The revision moved only under the lock, which another request can hold before it moves the revision, such as realtime recognition's start on the same source while it looks the device up | When the switch key is on, the off moves the revision on before it revokes the epoch, both before it waits for the lock. A volume meter alone keeps its revision and its levels, also when another off that does not share the lock starts it meanwhile |
| #2008 (RR-10) | 2026-12-09 | Found by reading, not seen in use: a recorder microphone line or a typed message that lost its chatbox turn to a message admitted after it was skipped with no mark on its row and nothing in the log | That only a realtime final waits long enough to lose its turn; a slow translation lets a later message of any input go first | The skip stays (RO-18). A row of the user's own says `superseded`, and `process.log` gets a line without the text |
| #2003 (RR-05) | 2026-12-09 | Found by reading, not seen in use: a stop between a realtime start placing its owner and starting the session left the owner in place, so every later start of that source failed with `realtime_previous_owner_busy` until the app restarted | That a session and delivery placed as the owner always start | A delivery waits only for the threads it started and never starts after a stop; the start cut short answers `realtime_stale_start` |
| #1987 | 2026-12-09 | `talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server` read `sending_audio` false, on Windows CI | That the flag was up by the time the switch's 409 came | The test waits for it. The core can still answer before the flag rises (RR-16) |
| #1438 | 2026-11-29 | `/set/enable/talk_ai_audio` waited up to about 2 minutes | That a switch holds the Talk AI lock only briefly; it held it while its server loaded the model | The microphone arbiter (RO-03) |
| #1358 | 2026-11-28 | Closing the app waited for the 30 s forced end | That shutdown could take the lock a waiting switch held | The wait ends when the run ends, and the start answers stale |
| #1702 | 2026-12-01 | `the_captions_listen_to_the_device_pages_microphone_unless_overridden` on Ubuntu CI | That a restart tells its outcome before the old session's end arrives | The outcome is told under the toggle lock (RO-13) |
| #1707 | 2026-12-01 | Turning a switch off during a restart gave a 400 `realtime_stale_start` | That nothing moves the generation during a restart | A stale restart is not reported as a failure |
| `dc4fd34d8` (#427) | 2026-11-17 | Turning both switches on together failed the second | Both read the server's generation before the start lock | The generation is read again under the lock (RO-14) |
| `7d111570c` | 2026-11-19 | Turning captions off and on failed with `realtime_previous_owner_busy` | That the old session thread ends within 3 s; it waited on the network without looking at the stop | A `Cancel` and reads in 20 ms slices (RO-11, RO-12) |
| `e1a8225cb` (#278) | 2026-11-19 | An old recorder's text could pass as a new run's | That the guard can be made after the recorder check | The guard is made first (RO-05) |
| `e71ba875d`, `5a6bd58d4` | 2026-11-19 | A final waiting for translation used languages chosen after it arrived | That settings read at translation are the ones it arrived with | A snapshot on arrival (RO-16) |
| `b2b50d1f5` | 2026-11-18 | An earlier message was dropped from the chatbox when a later one was skipped | That a message taken by the chatbox order goes out | Only a send that went out moves the order (RO-18) |
| `c31c5e5b5` | 2026-11-19 | Text from before a VRChat mute went out after the unmute | That the mute only had to hold delivery while it lasted | The mute revokes the epoch (RO-08) |
| #861, #967, #989 | 2026-11-18 to 11-23 | VR overlay caption tests failed on about 30% of Windows runs | That drawing inline is quick; the first picture read the fonts for 2 s | Drawing on its own thread; tests wait for events |
| #1077 | 2026-12-04 | A message went to the chatbox after its route was turned off | That the route read at admission still held at the send | The route is read again at the send (RO-17) |
| #1249, #1776 | 2026-11-26, 12-03 | Voice tests got 409 `voice_route_not_ready` | That a mute was done once its file showed it; the core confirms it later | The tests wait for the route's phase `muted` |
| #1867 | 2026-12-06 | `wait_ready()` returned while requests still answered 423 | That the start was told after the dispatcher opened | The dispatcher opens first |
| #1813 (#1786) | 2026-12-03 | Stops of a speech server failed on a loaded PC, and the server could not start again | That the process ends within the stop's waits | The server stays `Stopping` and looks for the process for up to 30 s |

Four patterns repeat in these incidents.

- An answer or a notification ran ahead of the state it describes (#1987, #1702, #1249, #1867).
- Several fixes made the tests wait for an event and left the core's order as it was (#1987, #1249). The core now tells #1987's event when it comes (RR-16, #2090); its order against the answer is unchanged.
- Generations and tickets are how the core enforces order. The bugs came from reading a number outside its lock, before taking a guard, or after the work it guards had begun (#427, `e1a8225cb`, RR-02).
- A message's settings are taken at two moments: on arrival for the content and at the output for the switches (decision 80 and #1077). Which fields belong to which moment is written only in [Accepting and outputting messages](cross-cutting.md#accepting-and-outputting-messages), not field by field.

## Statements that disagree with the code

Statements found while writing this page that differ from the code on 2026-12-09. Following the spec's update rules, they are recorded here until each is decided; none was changed in the other documents.

| ID | Statement | The code |
|---|---|---|
| RD-01 | [Microphone transcription](sequences.md#microphone-transcription) shows `400 /run/error_device {error_code: DEVICE_NO_MIC}` for Mic input when the chosen microphone is missing. | The recorder's Mic input start tells nothing when it has no device (decision 15 (2) in `reconfigure`); only Listening and the volume meter send `DEVICE_NO_MIC`. |
| RD-02 | The same diagram draws the 200 answer "whether it started" first. | Notifications sent inside the handler go first (RO-02). With no engine selected, the answer is a 400; an engine error sends a 400 on the same endpoint, then a 200 `false`. |
| RD-03 | The realtime bullet under the same diagram says that turning a switch off and on starts a hung server again. | Turning it off stops the server only when nothing else uses it, and turning it on while the server is still stopping is refused with `speech_server_busy`. |
| RD-04 | [Sending a chat message](sequences.md#sending-a-chat-message) shows the engine change and `error_translation_engine` whenever the engine fails. | They are sent only when the local model, tried after the engine, also fails (`translate` in `translation.rs`). When the local model succeeds, the engine stays and the UI hears nothing. |
| RD-07 | The same section says the conventional speaker gets a chatbox number when its send setting is on. | It gets one whatever that setting is. A number that is never sent does not move the order, so the effect is the same. |
| RD-08 | The same section says the output switches are read again before each output. | The overlay reads the speaker and OCR caption routes from the snapshot, and a queued realtime small-log picture checks only the end of the run (RR-14). The chatbox of the microphone and of typed chat needs its route on at admission as well as at the send (RO-17). |
| RD-09 | [Concurrency and locks](ipc-protocol.md#concurrency-and-locks) lists eight endpoints that skip the queue. | `IMMEDIATE_ENDPOINTS` has nine: `/run/stop_saved_phrases_recording` is the ninth. The generated endpoint list already says it is immediate. |
| RD-11 | [Proxy conversation](ipc-protocol.md#proxy-conversation) says `/set/disable/talk_ai_proxy` ends the session and answers its status. | The answer comes before the worker ends the session (RR-20). |
| RD-12 | [Talk AI conversation](reference/state-machines.md#talk-ai-conversation) gives `StopPlayback` and `Truncate` as the effect of an interrupt. | They are sent only when some of the answer's audio is unheard (`interrupt` in `native/talk-ai/src/conversation.rs`). That section is generated from `tools/state_machines/talk-ai-conversation.toml`. |
| RD-13 | [Realtime captions and delivery outcomes](data-and-persistence.md#realtime-captions-and-delivery-outcomes) and the Device page's notes say that a choice saved while captions run restarts them. | Not in the window of RR-06. |

Comments in the code that differ from it:

| ID | Comment | The code |
|---|---|---|
| RD-14 | The module comment of `microphone.rs` says a start's wait for the previous session ends through realtime recognition's generation. | `drain_realtime` waits a fixed 3 s and does not read the generation. |
| RD-15 | The module comment of `transcription.rs` says a source's recorder is changed only under the source's lock. | `stop_transcription` at the end of the run calls `stop_legacy` without it (RR-04). |
| RD-16 | Rule 3 of `lock_order.rs` treats realtime recognition's state as one lock, after all the core's locks. | Realtime recognition has four locks whose order is not written down, and `credential_lock` (level `Credentials`) is taken while the source's lock and the `Legacy` lock are held. No path takes them the other way round today. |
| RD-17 | The module comment of `messages.rs` lists speech last, and `SpeechStage::Translated` says it comes after the outputs and the history. | The translated speech is asked for right after the chatbox (RO-19). |
| RD-18 | A comment in `on_update` (`talk_ai.rs`) says the avatar's cue is told after the state is let go. | The cue is told before the state is locked. |
| RD-19 | The module comment of `recorder.rs` says the capture thread only queues. | It also reports read failures. |

## Updating this page

- When a change moves an order in [Ordering assumptions](#ordering-assumptions), change its row in the same pull request.
- When a fix removes a risky ordering, move its row to [Past incidents](#past-incidents) with the pull request.
- When a statement in [Statements that disagree with the code](#statements-that-disagree-with-the-code) is decided, fix the document or the code and remove its row.
- A state machine whose drift should fail a test belongs in `tools/state_machines/` with a test next to the code ([State machines](reference/state-machines.md)). The diagrams here are not checked.

---

# リアルタイム経路の状態と順序（日本語版）

このページは、リアルタイム経路の状態、スレッド、順序の前提を、2026-12-09の`main`（コミット`3c123e95e`）のコードのとおりにまとめる。経路は3つの部分からなる。

- マイク入力と聞き取りの音声認識。従来の録音か、リアルタイムの音声認識が受け持つ。
- メッセージの処理。結果を翻訳し、チャットボックス、読み上げの待ち行列、オーバーレイなどの出力へ送る。
- おしゃべりAIの音声。音声認識からマイクを取る。

このページはレビューの材料である。この経路のコードを変える前に、変更がかかわる下の前提を探し、それぞれを保つか、意図して変える。この経路の事故とフレーキーな試験の多くは、コードが書かずに頼っていた順序から起きた（[過去の事故](#過去の事故)）。

経路が利用者に約束することは、[メッセージの受付と出力](cross-cutting.md#メッセージの受付と出力)、[停止とミュート](cross-cutting.md#停止とミュート)、[リアルタイム字幕と配送結果](data-and-persistence.md#リアルタイム字幕と配送結果)にある。要求の順序は[並行性とロック](ipc-protocol.md#並行性とロック)、流れは[シーケンス](sequences.md)、同梱サーバーとおしゃべりAIの会話は[状態機械](reference/state-machines.md)にある。このページはそれらの決まりを繰り返さない。それぞれの順序がコードのどこから来て、何がそれを保っているかを記録する。

ここの図と表は手で書いたものである。[状態機械](reference/state-machines.md)と違い、コードと照らし合わせる試験はない。両者が食い違うときは、コードが正しい。図の状態名は、このページがフィールドの組み合わせに付けた名前で、どのフィールドかは表に書く。コードはファイル名と関数名で示し、行番号は書かない。

## 経路の全体

認識した発話と入力したメッセージは、メッセージの処理で合流する。処理は、メッセージを渡したスレッドの上で動く。そのため、メッセージの翻訳と出力は、従来の録音の文字起こしのスレッド、`realtime-finals`のスレッド、処理ワーカーのどれかで動く。

```mermaid
flowchart LR
  accTitle: リアルタイム経路
  accDescr: 認識した発話や入力したメッセージの行き先と、各段階が動くスレッド。
  capture["取り込みのスレッド"] --> listener["従来の録音：listener"]
  listener --> transcriber["従来の録音：transcription"]
  capture --> session["リアルタイムのセッション"]
  session --> reader["realtime-captions"]
  reader --> finals["realtime-finals"]
  reader --> captions["UIとVRのオーバーレイへの字幕"]
  worker["処理ワーカー：入力したチャット"] --> pipeline["メッセージの処理"]
  transcriber --> pipeline
  finals --> pipeline
  pipeline --> outputs["チャットボックス、読み上げの待ち行列、オーバーレイ、クリップボード、UI、WebSocket、ログ"]
```

| 段階 | スレッド | 渡す先 |
|---|---|---|
| 取り込み | プラットフォームの取り込みのスレッド | 従来の録音のlistener（256個のチャンクのチャネル。入りきらないチャンクは捨てる）、またはリアルタイムのセッション |
| 従来の録音 | `{source}-listener`、続いて`{source}-transcription` | メッセージの処理。文字起こしの結果ごとに、文字起こしのスレッドの上で呼ぶ |
| リアルタイムの音声認識 | `realtime-{source}`、続いて`realtime-captions` | 更新ごとに`/run/realtime_caption`を送る。確定結果は最大4件の待ち行列に入れ、`realtime-finals`へ渡す |
| 入力したチャット | 処理ワーカー。`/run/send_message_box`のロックキーの下で動く | メッセージの処理 |
| メッセージの処理 | 呼んだスレッド | 出力。順序は[メッセージ](#メッセージ)のとおり |
| おしゃべりAIの音声 | `talk-ai-audio` | `talk-ai`スレッドが持つ会話のWebSocket。メッセージの処理は通らない |

## スレッド

| スレッド | 起動するもの | この経路での役目 | 終わり方 |
|---|---|---|---|
| 処理ワーカー（3本） | `Dispatcher`（`native/core/src/dispatch.rs`） | 待ち行列の要求のハンドラーを動かす。同じロックキーの要求は、届いた順に1つずつ動く | 実行の途中では終わらない |
| 受信スレッド | `Dispatcher` | 要求が待つ前に、要求ごとに世代を押す（`Stamp`）。`/run/stop_realtime_asr`や声の停止など、待ち行列を通らないエンドポイントを動かす | 実行の途中では終わらない |
| 取り込みのスレッド | プラットフォームの取り込み（Windowsでは`astarot-asr-capture`） | 音声を従来の録音、リアルタイムのセッション、おしゃべりAIの音声へ渡し、読み取りの失敗を知らせる。従来の録音の音声には、渡すときの配送世代と一時停止の印を付ける（RR-02）。`sending`を立てるおしゃべりAIの取り込みのコールバックも、このスレッドで動く | 取り込みの停止 |
| `{source}-listener` | `Recorder::start`（`native/transcription/src/recorder.rs`） | 発話を切り出し、音量を送る。VRChatがマイクを止めている間に来た音声と、配送世代が最後に進む前に来た音声は捨てる（RR-02） | 従来の録音の停止フラグ。少なくとも100 msごとに読む。joinしない |
| `{source}-transcription` | 認識するときの`Recorder::start` | いまの配送世代で聞いた音声をエンジンに問い合わせ、結果ごとにメッセージの処理を動かす | 停止フラグ。joinしない。停止は、送信中のエンジンへの要求を最大15秒待つ |
| 失敗ごとのスレッド | `on_recorder_event`（`native/core/src/controller/transcription.rs`） | スイッチをオフにし、UIに知らせる（`recorder_failed`） | 自分で終わる |
| ミュートの同期を失うたびのスレッド | `mic_mute_hooks`の`sync_lost`（`transcription.rs`） | リアルタイムの経路（`realtime_toggles`）では、利用者のオフと同じく、マイク入力のリアルタイムの音声認識をオフにする。そのあと入力元のロックの下で、スイッチがオフなのにまだマイク入力を認識している従来の録音を止め、UIに`/set/disable/transcription_send`を知らせる（RR-03） | 自分で終わる |
| `realtime-{source}` | `Session::start`（`native/transcription/src/realtime/session.rs`） | speech.cppのサーバーにつなぎ、音声を流し、結果を読む | 停止フラグとその`Cancel`。joinしない。`close`は終わるのを待つ |
| `realtime-captions` | `Delivery::start`（`native/transcription/src/realtime/delivery.rs`） | 更新ごとに受け付け、字幕を送り、確定結果を待ち行列に入れる | その配送の停止。最後に`on_stopped`を動かす |
| `realtime-finals` | `Delivery::start` | 確定結果ごとに、届いた順にメッセージの処理を動かす | その配送の停止 |
| `overlay-captions` | `native/core/src/controller/overlay.rs` | VRの字幕の絵を待ち行列の順に描く | 実行の終わり |
| `astarot-realtime-follow` | `device_choice_changed`（`native/core/src/controller/realtime_asr.rs`） | 動いているセッションを、デバイスのページの新しい選択で起動し直す。入力元ごとに1つずつ動く | 自分で終わる |
| `astarot-vad-release` | `VadUser`を捨てたとき（`realtime_asr.rs`） | 従来の録音のVADが使わなくなった同梱のASRサーバーを手放す | 自分で終わる |
| 読み上げのワーカー | 読み上げのバス（`native/tts/src/scheduler.rs`） | 待ち行列を順に読み上げる | 実行の終わり |
| `talk-ai` | `Talk::spawn`（`native/talk-ai/src/session.rs`） | 会話のWebSocketを持ち、`on_update`（`native/core/src/controller/talk_ai.rs`）を動かす | その`Cancel`。joinしない |
| `talk-ai-audio` | `native/core/src/controller/talk_ai/audio.rs`の`start` | 会話のためにマイクを録り、答えを再生する。`sending`が立ったのを見ると、`/run/talk_ai_status`を1回送る（RR-16） | `stopped`、またはチャンクのチャネルの終わり。joinしない |
| `talk-ai-proxy` | `native/core/src/controller/talk_ai/proxy.rs` | 代理会話を動かす | `Input::End`、または実行の終わり |

## 状態

### マイクの持ち主

`MicrophoneArbiter`（`native/core/src/controller/microphone.rs`）は、マイクを音声認識とおしゃべりAIの会話のどちらが持つかを決める。コードは状態を`Holder::talk`に持つ。値は`None`か、マイクを持つ取得（claim）である。arbiterの中で待つものはない。取得や認識の開始にはすぐ答えが返り、arbiterのロックは1回の読み書きの間だけ持つ。

```mermaid
stateDiagram-v2
  accTitle: マイクの持ち主
  accDescr: マイクを音声認識とおしゃべりAIの会話のどちらが持つかと、それを移すもの。
  [*] --> Free
  Free --> TalkHolds: claim_for_talk
  TalkHolds --> Free: リースを捨てる
```

| 状態 | 成り立つこと |
|---|---|
| `Free` | おしゃべりAIの取得がない。マイクの認識の開始は、いまのエポックのチケットを受け取る（`recognition`）。 |
| `TalkHolds` | 1つの会話がマイクを持つ。マイクの認識の開始は`talk_microphone_in_use`で断られ、2つ目の取得も断られる。 |

| 元 | 出来事 | 先 | 効果 |
|---|---|---|---|
| `Free` | `/set/enable/talk_ai_audio`からの`claim_for_talk` | `TalkHolds` | エポックを進める。それより前に受け取ったチケットは、すべて取り消したままになる。おしゃべりAIはそのあと、マイクの認識を止める。 |
| `TalkHolds` | リースを捨てる（`stop_media`。会話が止まったか失敗したとき、または音声の開始が断られたとき） | `Free` | リースがいまの取得のものであるときだけ、マイクを空ける。 |

認識の開始は、始めたものを置く場所でチケットを読み直す（`Ticket::current`）。従来の録音は入力元のロックの下で、リアルタイムのセッションはリアルタイムの音声認識の状態のロックの下で読み直す。おしゃべりAIは取得のあとで同じロックを取って認識を止めるので、開始はそこで諦めるか、おしゃべりAIに止められる。おしゃべりAIはスピーカーを取らないので、聞き取りのチケットは取り消されない。

### 従来の録音の入力元

Windowsでは、従来の録音がクラウドのエンジンで認識する。Linuxと、Windowsでローカルのエンジンを選んだときは、スイッチは代わりにリアルタイムの音声認識を動かす（`realtime_toggles`）。入力元ごとに`Transcription`（`transcription.rs`）の`Legacy`の枠があり、`AudioDevices`が持つ入力元のロックの下で変える。

```mermaid
stateDiagram-v2
  accTitle: 従来の録音の入力元
  accDescr: 従来の録音の入力元1つ（マイク入力か聞き取り）の状態と、状態を移すもの。
  [*] --> Off
  Off --> Recognizing: スイッチをオン
  Off --> Off: ミュートの同期を失ったあとの設定画面の再開（マイク入力だけ）
  Recognizing --> Recognizing: デバイスの移動、音量計の変更、VRChatがマイクを止める・戻す
  Recognizing --> Off: オフ、エンジンの変更、ほかの経路が取る
  Recognizing --> CutOff: ミュートの同期を失う、マイク入力だけ
  CutOff --> Off: 失ったときの停止、または入力元のロックの下のほかの要求
  CutOff --> Recognizing: スイッチをもう一度オン
  Recognizing --> Failed: 読み取りかエンジンの失敗
  Failed --> Off: 失敗を処理する
  Failed --> Recognizing: 読み取りの失敗、デバイスが消え、ほかを選ぶ
```

| 状態 | フィールド | 成り立つこと |
|---|---|---|
| `Off` | `recorder`が`None`。スイッチのキー（`ENABLE_TRANSCRIPTION_SEND`か`_RECEIVE`）がfalse | 何も録らない。エンジンへの要求が停止の待ちより長く続いたまま止まった従来の録音は、`lingering`に残る。その要求が終わるまで`stop_legacy`はfalseを返し、その入力元ではリアルタイムの音声認識が始まらない。 |
| `Recognizing` | `recorder`が動き、`transcript`がtrue | listenerが発話を切り出し、文字起こしのスレッドがエンジンに問い合わせてメッセージの処理を動かす。VRChatがマイクを止めている間（`mic_paused`。ミュートの同期がオンのマイク入力）は、listenerが聞いたものを捨てる。 |
| `CutOff` | マイク入力だけ。`recorder`が動き、`transcript`がtrueだが、スイッチのキー`ENABLE_TRANSCRIPTION_SEND`はfalseで、リビジョンはもうその従来の録音のものではない | ミュートの同期を失い、そのスレッドがまだ従来の録音を止めていない（RR-03）。従来の録音は録り続けるが、渡すものは捨てる。リビジョンが古く、配送世代も取り消してあるためである。音量と、知らせる失敗も同じく捨てる。 |
| `Failed` | `recorder`が`Some`で、もう動いていない | 従来の録音が失敗のあとで自分で止まった。失敗のスレッドはまだ処理していない。 |

| 元 | 出来事 | 先 | 効果 |
|---|---|---|---|
| `Off` | `/set/enable/transcription_*` | `Recognizing` | 入力元のロックの下で、チケットと選んだエンジンを確かめ、スイッチのキーをtrueに書き、新しいリビジョンで従来の録音を始める。開始に失敗すると、配送世代を取り消し、キーをfalseに戻す。マイク入力の開始は、ミュートの同期を失う前に受け取ったものなら、始めずに`false`で答える。開始の途中で同期を失ったときは、始めた認識を止め（音量計は新しいリビジョンで残る）、配送世代を取り消し、`false`で答える（RR-03、RO-05、RO-26）。開始が最後に確かめたあとで同期を失うと、答えは`true`のままになることがあり、そのあと失ったときのスレッドが従来の録音を止める（`CutOff`）。 |
| `Off` | マイク入力が最後に始まってからミュートの同期を失ったあとの、設定画面の再開（`settings_resume`） | `Off` | スイッチのキー（`false`）で答え、何も始めない。同期を失ったことでマイク入力は止まっており、もう一度オンにするのは利用者である（#1999、RO-27）。 |
| `Recognizing` | デバイスの移動、音量計のオンオフ | `Recognizing` | 新しいリビジョンで従来の録音を起動し直す。処理中の結果と待ち行列の音声は捨てる。配送世代は変えないので、それまでに聞いたものは届ける。 |
| `Recognizing` | ミュートの同期がオンで、VRChatがマイクを止める（`held_back`。マイク入力だけ） | `Recognizing` | OSCのミュートのロックの下で、listenerを一時停止してから配送世代を取り消す（RO-08）。従来の録音は、それまでに聞いたものを捨てる。待ち行列の音声と組み立て中の発話はエンジンに問い合わせず、問い合わせ中の要求の結果は古い配送世代を持つので届かない。VRChatがマイクを戻すと、listenerの再開の前にもう一度配送世代を取り消すので、一時停止の間に印を付けた音声は聞かない（RO-08）。listenerは新しい発話から始め、ミュートの前のものは届かない。取り消しの前に受け付けたエンジンへの要求（`Asking::begin`）は、最初の送信が取り消しのあとになるときも途中で止めない。結果を捨てるまでに、音声の送信、やり直し、ほかの言語での問い合わせをすることがある。 |
| `Recognizing` | ミュートの同期を失う（`sync_lost`。マイク入力だけ） | `CutOff` | OSCのミュートのロックの下で、入力元のロックは取らずに行う。スイッチのキーがオンならリビジョンを進め、そのあと配送世代を取り消して（RO-05）、キーをfalseに書く。停止は専用のスレッドに任せ、すぐに戻る。 |
| `CutOff` | 失ったときのスレッドが入力元のロックを取る | `Off` | キーがオフで、従来の録音がまだ認識しているのを見て、認識を止める（音量計は新しいリビジョンで残る）。その間に送った答えがオンと言ったかもしれないので、`/set/disable/transcription_send`を`false`で送る（RO-26）。 |
| `CutOff` | 同期を失ったあとに受け取った`/set/enable/transcription_send`が、そのスレッドより先に入力元のロックを取る | `Recognizing` | 先に、同期を失ったときに切った認識を止める。開始がその従来の録音を動いているものとみなさないためである。そのあと新しいリビジョンで新しい従来の録音を始める。失ったときのスレッドは、キーがオンなのを見て何もしない（RO-26）。 |
| `CutOff` | そのスレッドより先に、同期を失う前に受け取った`/set/enable/transcription_send`、音量計のオンオフ、`/set/disable/transcription_send`、エンジンの変更、おしゃべりAIの取得、音量計がオンのときのデバイスの移動 | `Off` | 入力元のロックの下で認識が止まる。スイッチと音量計の要求は、動く前に認識を止める。ほかのものは、オフのキーを読む。同期を失う前に受け取った開始は、そのあと始めずに`false`で答える。音量計だけは残る。失ったときのスレッドは止めるものを見つけず、何も知らせない。 |
| `Recognizing` | 利用者の`/set/disable/transcription_*`、エンジンの変更（`leave_transcription_route`）、おしゃべりAIの取得 | `Off` | スイッチのキーがオンなら、リビジョンを進めてから配送世代を取り消す。どちらも入力元のロックを待つ前に行う。そのあと、そのロックの下でキーをfalseに書き、リビジョンをもう一度進め、従来の録音を止める。設定による一時停止（`settings_pause`）は、先にリビジョンを進めることも取り消しもせずに同じことをする。 |
| `Recognizing` | リアルタイムの音声認識が入力元を取る | `Off` | 入力元のロックの下で、リアルタイムの音声認識がセッションを置く前に従来の録音を止める。配送世代は変えない。 |
| `Recognizing` | 取り込みのスレッドでの読み取りの失敗、またはエンジンの失敗 | `Failed` | 従来の録音が停止フラグを立て、`Failed`を1回だけ知らせる。 |
| `Failed` | 専用のスレッドでの`recorder_failed` | `Off` | リビジョンがまだ失敗した従来の録音のものなら、スイッチをオフに書き、配送世代を取り消し、`/set/disable/transcription_*`とエラーを送る。 |
| `Failed` | 読み取りの失敗で、デバイスの一覧を読み直すと失敗したデバイスがもう載っていないとき | `Recognizing`か`Off` | `recorder_failed`は代わりに`reconcile_locked`を呼ぶ。デバイスが移ったときと同じく、入力元の対象のデバイスで従来の録音を起動し直す。ほかのデバイスがないときはオフにする。ほかのデバイスを開けないときは、`reconfigure`がオフにして`transcription_recognition_error`を送る。 |

### リアルタイムの音声認識の入力元

リアルタイムの音声認識は、入力元ごとの状態を`realtime_asr::State`に持ち、1つのミューテックスで守る。ここで大事なフィールドは、`generation`、`requested`、`owners`（セッションとその配送）、`server_runs`（セッションが使う同梱サーバーの実行）、`awaiting`（スイッチが待っているサーバー）である。別の`Toggle`のミューテックスが、スイッチの表示、`restarting`、同梱サーバーの保持、処理中の開始の数を持つ。セッションそのものは`idle`、`starting`、`ready`、`stopping`、`closed`、または`failed`と進み、1回だけ使う。

```mermaid
stateDiagram-v2
  accTitle: リアルタイムの音声認識の入力元
  accDescr: リアルタイムの音声認識の入力元1つ（マイク入力か聞き取り）の状態と、状態を移すもの。
  [*] --> Off
  Off --> Waiting: スイッチをオン、サーバーの準備がまだ
  Off --> Placing: スイッチをオン、サーバーの準備ができている
  Waiting --> Placing: サーバーの準備ができ、世代がいまのもの
  Waiting --> Off: 停止、おしゃべりAI、実行の終わり
  Placing --> Running: セッションを置いて始めた
  Placing --> Off: 古い世代、前の持ち主が終わらない
  Running --> Running: デバイスのページの選択の変更
  Running --> Off: 停止、おしゃべりAI、設定の変更、サーバーの終わり
  Running --> Ended: セッションが失敗するか自分で終わる
  Ended --> Off: スイッチをオフ
```

| 状態 | フィールド | 成り立つこと |
|---|---|---|
| `Off` | `requested`がfalseで、動いている持ち主がない | セッションはない。いまの世代を押した開始は始められる。 |
| `Waiting` | `awaiting`がサーバーと世代を持つ | スイッチは同梱サーバーを最大125秒待ち、50 msごとに確かめる。世代が進むか実行が終わると、早めに待ちを終える。 |
| `Placing` | `start_realtime_session`の中 | 開始は前の持ち主の終わりを最大3秒待ち、世代を進め、`requested`を立てる。チケットを読み直してから、状態のロックの下で新しい持ち主を置く。 |
| `Running` | `requested`がtrueで、持ち主のセッションが`stopping`、`closed`、`failed`のどれでもない | 字幕と確定結果が流れる。デバイスのページの選択が変わると、`restarting`を立ててセッションを起動し直すので、スイッチはオンのままである。 |
| `Ended` | `requested`はtrueのまま、持ち主のセッションが`closed`か`failed` | 停止なしにセッションが終わった。スイッチは理由とともにオフを示し、`requested`は無効化があるまでtrueのままである。 |

| 元 | 出来事 | 先 | 効果 |
|---|---|---|---|
| `Off` | `/set/enable/transcription_*`か`/run/start_realtime_asr` | `Waiting`か`Placing` | 受信スレッドが要求に`_realtime_generation`を押してある。開始の各段階は、状態のロックの下でそれを確かめる。 |
| `Off` | 一時停止の間に利用者が内蔵のサーバーを止めたあとの、設定画面の再開（`settings_resume`）。マイク入力では、最後に始まってからミュートの同期を失ったあとの再開も | `Off` | `enable_realtime_toggle`は`false`で答えて何も始めず、スイッチはオフを示す（RO-27）。 |
| `Running` | 同じように断る再開で、セッションが動いているとき。設定画面のページの開始が、マイク入力の開始として数える前にセッションを動かしたときなど | `Running` | `enable_realtime_toggle`は何も始めず、スイッチに伝え、スイッチのロックの下で読んだ表示のとおり`true`で答える（RO-27）。 |
| `Waiting`、`Placing` | `/run/stop_realtime_asr`（待ち行列を通らない）、`/set/disable/transcription_*`、おしゃべりAIの取得、実行の終わり | `Off` | `invalidate_locked`が世代を進め（モデルの一覧の要求も取り消す）、`requested`と`server_runs`を消し、持ち主のセッションと配送に止まるよう頼む。開始は`realtime_stale_start`で答える。 |
| `Placing` | 前の持ち主が3秒以内に終わらない | `Off` | 開始は`realtime_previous_owner_busy`で失敗し、配送世代を取り消し、その入力元を無効にする。 |
| `Running` | 停止、おしゃべりAIの取得、その入力元の設定の変更、同梱サーバーの実行の終わり | `Off` | 同じ無効化をする。サーバーの終わりは、その実行に結びついたセッションにだけ効く（`asr_server_ended`）。スイッチの開始、セッション、従来の録音のVADのどれも使わなくなったら、同梱サーバーを手放す。 |
| `Running` | セッションが失敗するか、自分で終わる | `Ended` | `realtime_ended`が`tell_realtime_toggle`を通して、理由とともにスイッチに知らせる。 |

### おしゃべりAIの音声

会話そのものの純粋な状態は[おしゃべりAIの会話](reference/state-machines.md#おしゃべりaiの会話)にある。この図は中核の側である。`Core::talk_ai`（ロックの段は`TalkSession`）にあるセッション、その`phase`、`/set/enable/talk_ai_audio`が置く音声を表す。`AudioPlaced`と`Sending`はどちらもphaseが`ready`で、違いは`sending_audio`である。

```mermaid
stateDiagram-v2
  accTitle: おしゃべりAIの音声
  accDescr: おしゃべりAIの会話の中核の側。開始から音声を送るまでと、それを終えるもの。
  [*] --> Idle
  Idle --> Connecting: /set/enable/talk_ai
  Failed --> Connecting: /set/enable/talk_ai
  Connecting --> Ready: サービスの準備ができた
  Ready --> AudioPlaced: talk_ai_audioが音声を置いた
  AudioPlaced --> Sending: VRChatが止めていない最初のブロック
  Connecting --> Idle: アプリが止めた
  Ready --> Idle: アプリが止めた
  AudioPlaced --> Idle: アプリが止めた
  Sending --> Idle: アプリが止めた
  Connecting --> Failed: 失敗かサービスの切断
  Ready --> Failed: 失敗かサービスの切断
  AudioPlaced --> Failed: 失敗かサービスの切断
  Sending --> Failed: 失敗かサービスの切断
```

| 状態 | フィールド | 成り立つこと |
|---|---|---|
| `Idle` | セッションがないか、アプリが止めたセッション（`Closed::Stopped`） | `/get/data/talk_ai_status`は`phase: "idle"`で答える。 |
| `Connecting` | `phase`が`connecting` | `talk-ai`スレッドがつなぎ、設定を送る。 |
| `Ready` | `phase`が`ready`で、`audio`が`None` | `/run/talk_ai_status`でUIに知らせた。マイクはまだ音声認識のものである。 |
| `AudioPlaced` | `audio`を置き、`sending`がfalse | おしゃべりAIがマイクを持ち、マイクの認識は止まった。`talk-ai-audio`スレッドが出力を開き、続いてマイクを開く。答えの音声は捨て（`Audio::push`）、`/set/data/talk_ai_interrupt`と`talk_ai_end_turn`は`talk_not_ready`で答える。 |
| `Sending` | `sending`がtrueで、`stopped`がfalse | マイクの音声がサービスへ行き、答えを再生する。 |
| `Failed` | `phase`が`failed`で、エラーのコードがある | 音声、画面、サービスのどれかが失敗したか、サービスが接続を閉じた。メディアは止まり、マイクを手放す。 |

| 元 | 出来事 | 先 | 効果 |
|---|---|---|---|
| `Idle`か`Failed` | 同意つきの`/set/enable/talk_ai` | `Connecting` | セッションのロックの下で`talk-ai`スレッドを始める。失敗したセッションは開いているものに数えない（`Session::open`が数えるのは`connecting`と`ready`だけ）ので、開始はそれを止めて新しいセッションを作る。 |
| `Connecting` | `talk-ai`スレッドでの`Event::Ready` | `Ready` | phaseを設定し、`/run/talk_ai_status`を送る。 |
| `Ready` | `/set/enable/talk_ai_audio` | `AudioPlaced` | [音声の開始の順序](#音声の開始の順序)を参照。 |
| `AudioPlaced` | VRChatが止めていない、レートとチャンネル数のあるマイクの最初のブロック | `Sending` | 取り込みのコールバックで、ブロックを送る前に`sending`をtrueにする。falseに戻すものはない。`sending_audio`を消すのは`stopped`だけである。`talk-ai-audio`スレッドは、答えの音声を最大20 ms待つ再生のループの次の回でそれを見て、セッションのロックと状態のロックの下で`/run/talk_ai_status`を1回送る（RO-23）。 |
| 開いているどの状態でも | `/set/disable/talk_ai`、その設定の変更、画面の停止、実行の終わり | `Idle` | `Session::stop`が会話を取り消して`stop_media`を呼ぶ。`stop_media`は`stopped`を立て、すぐにマイクのリースを捨て、画面を止める。 |
| 開いているどの状態でも | 音声のスレッドか画面の失敗 | `Failed` | `fail`がメディアを止め、エラーのコードを設定する。 |
| 開いているどの状態でも | サービスが接続を閉じたか、接続が切れた（`Closed::Failed`） | `Failed` | `on_update`がメディアを止め、phaseとエラーのコードを設定する。アプリが止めたあとに来る`Closed::Stopped`は`idle`にする。 |

#### 音声の開始の順序

`talk_ai/audio.rs`の`start`は、次の順に進む。

1. ロックの外で、会話が録るマイクを決める。
2. セッションのロックの下で、セッション（`phase`が`ready`、`session_id`、音声がまだないこと）、インジケーター、出力とその同意、フィードバックの確認（#1402）を確かめ、マイクを取得する。セッションのロックを手放す。
3. セッションのロックを持たずに、マイクの認識を止める。`set_disable_transcription`、`stop_realtime_for_recorder`、`drain_realtime`の順で、最後のものは最大3秒待つ。待ちが失敗すると、開始は409の`talk_microphone_in_use`で答え、リースを捨てる。
4. `/set/disable/transcription_send`の`false`を送る。
5. もう一度セッションのロックを取り、同じセッションであること（`Arc::ptr_eq`）と実行が終わっていないことを確かめ、状態のロックの下でphaseがまだ`ready`であることを確かめる。それから音声とリースを置く。
6. `talk-ai-audio`スレッドを始め、状態で答える。その答えの`sending_audio`は、ふつうfalseである。
7. その間に新しいスレッドがマイクを開き、VRChatが止めていない、レートとチャンネル数のあるマイクの最初のブロックが届いたときに、取り込みのスレッド（Windowsでは`astarot-asr-capture`）の上の取り込みのコールバックで`sending`がtrueになる（上の`AudioPlaced`から`Sending`への遷移）。`talk-ai-audio`スレッドは再生のループの次の回でそれを見て、`/run/talk_ai_status`を1回送る（RR-16）。これらと手順6の答えの間の順序を決めるものはない。ふつうは答えのあとだが、前になることもある（RO-23）。

### メッセージ

メッセージの状態を持つenumはない。状態は、`process_message_stamped`（`native/core/src/controller/messages.rs`）のどこにいるかである。メッセージは次の順に進む。

1. 届く。入力したチャットは処理ワーカーで動き、受信のときに声の世代を押してある。従来の録音の結果は、その文字起こしのスレッドで動く。リアルタイムの確定結果は、`realtime-captions`が届いたときに受け付けたあと、`realtime-finals`で動く。OCRは専用のスレッドで動く。
2. VRChatがマイクを止めている間（`mic_held_back`）、マイクのメッセージは断る。`current()`がfalseなら、どのメッセージも断る。実行が終わるところか、配送世代か世代のガードがもう成り立たないときである。
3. 受け付ける。言語のロックの下で取った設定の変えられない`Snapshot`と、`ChatboxOrder`からのチャットボックスの番号を持つ。リアルタイムの確定結果は、届いたときに受け付けてある。
4. 出力なしで終わることがある。言葉のフィルターが止めたとき、メッセージボックスで確認を待つとき（#1622）、前の行の繰り返しのときである。チャットボックスの番号は使い切る。
5. 声が原文を読むときは、翻訳の前に原文を読み上げの待ち行列に入れる。
6. 翻訳する。翻訳先の枠ごとに1つのスレッドを使い、枠の順にjoinする。
7. 出力は次の順に動く。チャットボックス、訳文の読み上げ、リアルタイムのマイクの声、小さいオーバーレイと大きいオーバーレイ、クリップボード、UI、WebSocket、会話ログ。それぞれの前に`current()`を読む。
8. 翻訳の履歴を書き、入力したチャットとリアルタイムの確定結果は結果を返す。

リアルタイムの確定結果の行がどう確定するか（`delivered`、`not_delivered`、`failed`）は、[リアルタイム字幕と配送結果](data-and-persistence.md#リアルタイム字幕と配送結果)にある。

## 世代と順番の番号

中核は、遅れた処理が新しい状態に手を出さないようにするのに、処理の間ずっと持つロックではなく、主に進んでいく番号を使う。処理を始めるときに番号を読み、それぞれの効果の前に比べる。

| 番号 | コード | 進めるもの | 比べる場所 | 防ぐこと |
|---|---|---|---|---|
| 配送世代（入力元ごと） | `Transcription::epochs`、`revoke` | 利用者がスイッチをオフにしたとき、開始の失敗やメッセージの処理のエラー、VRChatがマイクを止めたときと戻したとき、ミュートの同期を失ったとき、実行の終わり | 各出力の前の`publication_guard`と`guard_for`。従来の録音も、音声を受け取るたびとエンジンに問い合わせる前に読む（`Hold::epoch`） | オフにした実行の遅れた結果が出力に届くこと。VRChatがマイクを止める前に聞いた音声が、出力に届くことと、そのあとに受け付ける要求でエンジンに届くこと（RR-02） |
| 従来の録音のリビジョン（入力元ごと） | `Transcription::revisions` | 従来の録音の起動し直し、停止、メッセージの処理のエラーのたび。オンのスイッチをオフにするときは、入力元のロックを待つ前にも進める。スイッチがオンだと読む前の値からだけ進める。その間にほかの処理が進めていたら、オフはスイッチを読み直す。そのため、その間にほかのオフが動かし始めた音量計はリビジョンを保つ。ミュートの同期を失ったときも、マイク入力のスイッチがオンなら、OSCのミュートのロックの下で同じようにリビジョンを進める（RR-03） | `on_recorder_event`、`recorder_failed` | 古い従来の録音の出来事や失敗が新しいものに効くこと |
| ミュートの同期を失った回数 | `Transcription::mute_sync_losses` | ミュートの同期を失うたび。マイク入力をオフに書く前に進める。受信スレッドが`/set/enable/transcription_send`に`_mute_sync_losses`として押す | 従来の録音のマイク入力の開始。始める前と、始めたあと。マイク入力の設定画面の再開。最後に始まったときの回数（`Transcription::mic_on_losses`）と比べる。マイク入力をオンにした開始が、その回数になる | 同期を失う前に受け取ったマイク入力の開始や、同期を失ったときに途中だった開始が、同期を失ったあとでマイクをオンにすること（RR-03）。同期を失って止まったマイク入力を、設定画面の再開がもう一度オンにすること（#1999） |
| デバイスの世代（入力元ごと） | `AudioDevices` | スイッチの要求、デバイスの選択、デバイスがなくなったとき | デバイスの照合 | 待っていた照合が、新しい変更のあとで効くこと |
| リアルタイムの世代（入力元ごと） | `realtime_asr::State::generation`、`advance` | 無効化とセッションの配置のたび。受信スレッドが要求に`_realtime_generation`として押す | 開始の各段階と、配送の`current`の確認 | 古いセッションの開始や結果が、停止のあとで効くこと |
| サーバーの枠の世代 | `SpeechServers`（`native/speech-server/src/servers.rs`） | プロファイルのサーバーの開始、停止、終わり、閉じるたび | 世代を名指しする開始と停止 | 遅れた停止や終わりが、新しいサーバーに効くこと（[同梱サーバーのライフサイクル](reference/state-machines.md#同梱サーバーのライフサイクル)） |
| マイクのエポック | `MicrophoneArbiter` | おしゃべりAIの取得のたび | `Ticket::current` | 処理中の認識の開始が、おしゃべりAIが取ったあともマイクを持ち続けること |
| 声の世代 | 読み上げのバスのエポックと、入力元ごとのエポック（`native/tts/src/scheduler.rs`） | 停止、ミュート、TTSのオンオフ、実行の終わり、`cancel_mic_voice` | 読み上げの再生の前。入力したチャットは受信のときに押してあり（`_voice_generation`）、リアルタイムの確定結果は届いたときに取る | 停止の前の要求の読み上げが、停止のあとで再生されること |
| チャットボックスの順番 | `ChatboxOrder { admitted, sent }` | `admitted`は受け付けのたび。`sent`は送信が出たときだけ | 送信と同じミューテックスの下 | 古いメッセージが、新しいもののあとでチャットボックスに届くこと |
| おしゃべりAIの再生の世代 | `Audio::playback` | `interrupt` | `push`と`play` | 切った答えの音声が再生されること |
| 履歴の世代 | 設定の`history_generation` | 翻訳の送り先の変更 | 翻訳の履歴 | ほかの送り先の履歴が要求と一緒に行くこと |

## 共有する状態

| 状態 | 種類 | 書くもの | 読むもの |
|---|---|---|---|
| 入力元のロックとデバイスの世代 | `AudioDevices`（ふつうのミューテックス） | スイッチと音量計のハンドラー、デバイスの照合、失敗のスレッド、リアルタイムの開始 | 同じもの |
| 入力元ごとの`Legacy`の枠 | `Transcription`のミューテックス | `reconfigure`、`stop_legacy` | ハンドラー。`recorder_level`は`try_lock`で読む |
| `revisions`、`epochs` | アトミック（`SeqCst`） | [世代と順番の番号](#世代と順番の番号)を参照 | 従来の録音の出来事、配送のガード、従来の録音のlistenerと文字起こしのスレッド（`epochs`だけ） |
| `mic_paused` | アトミック | OSCのミュートのロックの下の`held_back` | 従来の録音のlistener |
| リアルタイムの状態 | `Realtime::state`（ふつうのミューテックス） | ハンドラー、追従のスレッド、サーバーの終わり、配送の`on_error`、おしゃべりAI、従来の録音の開始、実行の終わり | 字幕、確定結果、オーバーレイのスレッドでの配送の`current`、世代の押印 |
| リアルタイムのスイッチ | `Realtime::toggle`（ふつうのミューテックス） | ハンドラー、追従のスレッド、`VadUser`、起動のスレッド、サーバーの終わり | 同じもの |
| セッションと配送の待ち行列 | `native/transcription/src/realtime/`のミューテックスと条件変数 | セッションのスレッド、`realtime-captions` | `realtime-captions`、`realtime-finals` |
| マイクのarbiter | ミューテックス。最後に取る | おしゃべりAIの取得、リースを捨てるとき | 認識の開始 |
| チャットボックスの順番 | `Messages::chatbox`のミューテックス。送信の間ずっと持つ | 受け付けるスレッドと送るスレッド | 同じもの |
| 言語とエンジンの設定 | `Core::language_lock`（`OrderedMutex`、段は`Language`） | 言語、タブ、エンジンの設定、`fall_back_to_local`、音声認識エンジンに合わせた言語の置き換え（`fallback_unsupported_transcription_languages`） | `Snapshot::capture` |
| VRChatのミュート | `Adapters`のミュートのミューテックス | OSCの受信と問い合わせのスレッド | 各メッセージの`current()`の中の`mic_held_back` |
| 読み上げのバス | スケジューラーのミューテックス | メッセージのスレッド、停止とミュート | 読み上げのワーカー |
| おしゃべりAIのセッション | `Core::talk_ai`（`OrderedMutex`、段は`TalkSession`） | ハンドラー、実行の終わり | 状態の問い合わせ、ハンドラー、`sending`が立ったことの`talk-ai-audio`スレッドの知らせ |
| おしゃべりAIの`State` | ミューテックス | `talk-ai`スレッド（`on_update`）、ハンドラー、ワーカーの`fail` | 状態の問い合わせ、ハンドラー、`sending`が立ったことの`talk-ai-audio`スレッドの知らせ |
| おしゃべりAIの`Audio` | アトミックの`stopped`、`sending`、`overrun`と、ミューテックスの`playback` | 取り込みのコールバック（`sending`）、`stop_media`と`push`（`stopped`）、`interrupt`（`playback`） | 状態の問い合わせ、`push`、`control`、`play` |

[`lock_order.rs`](../../native/core/src/controller/lock_order.rs)は、デバッグビルドで中核自身のロックの順序を確かめる。上の部品のロックはふつうのミューテックスで、これは確かめない。リアルタイムの音声認識で見られる順序は、追従のロック、スイッチ、状態、セッションの順である。入力元のロックは状態より先で、arbiterは最後に取る。

## 順序の前提

各行は、コードが頼っている順序である。「保つもの」は、何がその順序を保っているかを書く。「コードの並びだけ」は、変更がその順序を壊しても止めるものがないという意味である。

| ID | 順序 | 場所 | 保つもの | 試験 |
|---|---|---|---|---|
| RO-01 | 同じロックキーの要求は、届いた順に1つずつ動き、受信スレッドは待つ前に世代を押す。要求と認識のスレッドの間の順序を決めるものはない。 | `dispatch.rs` | ロックキーの待ち行列 | `requests_under_one_lock_run_in_order_and_others_run_beside_them`（`native/core/tests/dispatch.rs`） |
| RO-02 | ハンドラーが送る通知は、ハンドラーの答えより先に出る。どちらもハンドラーのスレッドから同じ出力に入るためである。ほかのスレッドからの通知と答えの間に順序はない。 | `Core::run`、`Output::answer` | コードの並びだけ | なし |
| RO-03 | おしゃべりAIは、音声認識を止める前にマイクを取得する。認識の開始は、従来の録音やセッションを置く場所でチケットを読み直す。 | `microphone.rs`、`set_enable_transcription`、`start_realtime_session`、`talk_ai/audio.rs` | arbiterのエポックと、入力元のロックかリアルタイムの状態のロック | `microphone.rs`の単体試験。`native/core/tests/realtime_servers.rs`の`talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server`とそのあとの2つの試験 |
| RO-04 | arbiterのロックは最後に取り、待ちの間は持たない。 | `microphone.rs` | コードの並びだけ（モジュールのコメントに書いてある） | なし |
| RO-05 | 従来の録音のリビジョンは、古いものを止める前に進める。文字起こしの結果のガードは、届いたときに読む配送世代ではなく、従来の録音が結果に添える、その音声を聞いたときの配送世代を保つ（#278、RR-02）。オンのスイッチをオフにするときは、入力元のロックを待つ前に、リビジョンを進めてから配送世代を取り消す（RR-01）。ミュートの同期を失ったときも、マイク入力のスイッチがオンなら、OSCのミュートのロックの下で、スイッチをオフに書く前に同じことをする（RR-03）。途中で同期を失ったために止めるマイク入力の開始は、音量計が新しいリビジョンを取る前に、リビジョンを進めてからスイッチをオフに書く。そのため、同期を失ったときにスイッチを読んで認識を切る処理が、音量計のリビジョンを古くすることはない（RR-03）。 | `reconfigure`、`on_recorder_event`、`set_disable_transcription`、`lose_mute_sync`、`set_enable_transcription`、`recorder.rs`の`transcribe` | アトミックとコードの並び | `a_transcript_handed_in_while_turning_off_waits_for_the_source_reaches_nothing`（`transcription.rs`の単体試験）。ほかの要求が入力元のロックを持つ間にスイッチをオフにする場合（RR-01）。`a_transcript_handed_in_after_mute_sync_is_lost_reaches_nothing`（`transcription.rs`の単体試験）。ほかの要求が入力元のロックを持つ間にミュートの同期を失う場合（RR-03）。`an_off_spares_the_volume_meter_another_off_started_after_it_found_the_switch_on`（`transcription.rs`の単体試験）。ロックを共有しない2つのオフ（利用者のものと、おしゃべりAIのもの）の場合。`a_revocation_drops_what_was_heard_before_it_and_transcripts_carry_their_epoch`（`native/transcription/tests/recorder.rs`）。文字起こしの結果が持つ配送世代について（RR-02）。ほかの部分を直接固定するものはない |
| RO-06 | 停止は、エンジンへの要求を待つか、その要求が始まらないかのどちらかである。 | `recorder.rs`の`Asking` | `asking`のミューテックス | `turning_recognition_off_waits_for_the_engine_and_drops_what_it_answers`（`native/core/tests/transcription.rs`）、`stop_within_reports_in_flight_request_and_drops_late_result`（`native/transcription/tests/recorder.rs`） |
| RO-07 | 従来の録音の失敗は専用のスレッドで処理するので、取り込みのスレッドは入力元のロックを取らない。そのロックを持つ停止は、`capture.stop()`の中で待つ。 | `on_recorder_event` | コードの並びだけ。コードに書いていない | なし |
| RO-08 | VRChatがマイクを止めると、OSCのミュートのロックの下で、従来の録音を一時停止してから配送世代を取り消す。各メッセージは`mic_held_back`を読み直す。ミュートのあとにVRChatがマイクを戻すと、一時停止を解く前にもう一度配送世代を取り消す。取り込みは音声を渡すたびに、配送世代、一時停止の順に読んで印を付け、listenerも同じ順に読む。そのため、ミュートの配送世代の印が付いた音声には、一時停止の印も付く。取り込みが配送世代を読んだあとにVRChatがマイクを戻したときは、一時停止の印は付かないが、その配送世代はもう古い。2回目の取り消しのあとに配送世代を読み、一時停止を解いたあとに一時停止を読んだ音声は聞く。VRChatがマイクを戻すときに渡された音声である。印は、マイクが音声を取り込んだときではなく、取り込みが音声を渡したときのものなので、デバイスがそれより前に取り込んでいても、VRChatがマイクを戻したあとに渡した音声は聞く。ミュートの間にlistenerを待っていた音声は、その印で捨てる。取り消しの前に聞いた音声は、取り消しのあとに受け付ける要求ではエンジンに問い合わせない（`Asking::begin`）。その前に受け付けた要求は、取り消しのあとにその音声を送ることがある。ミュートをまたいだエンジンへの要求の結果は、ミュートの前の配送世代を保つので捨てる（RR-02）。 | `mic_mute_hooks`、`process_message_stamped`、`recorder.rs`の`listen`と`transcribe` | ミュートのロックとコードの並び。`held_back`と`Hold`に書いてある | `native/core/tests/recognition_revocation.rs`のミュートの試験（翻訳を待つ文と、ミュートをまたいだエンジンへの要求について。RR-02）。`native/transcription/tests/recorder.rs`の`a_revocation_drops_what_was_heard_before_it_and_transcripts_carry_their_epoch`と`recorder.rs`の単体試験（取り消しの前に聞いたものについて）。`transcription.rs`の`audio_marked_as_vrchat_lets_the_microphone_go_reaches_nothing`と`only_letting_the_microphone_go_after_a_mute_moves_the_epoch`（取り込みが2つを読む間にVRChatがマイクを戻すときと、最初の知らせについて）。一時停止と取り消しの順番を固定するものはない |
| RO-09 | エンジンの変更はスイッチを読む前にエンジンを書き、開始はエンジンを読む前にスイッチを書く。そのため、どちらかがもう一方を見る。 | `languages.rs`、`set_enable_transcription` | 設定のミューテックス。コードに書いていない | `changing_the_engine_stops_the_recorder_that_used_the_old_one`（順に動かす） |
| RO-10 | 従来の録音とリアルタイムの音声認識は、入力元のロックの下で入力元を受け渡す。従来の録音を始める前にリアルタイムの音声認識を無効にして終わりを待ち、リアルタイムの音声認識がセッションを置く前に従来の録音を止める。 | `transcription.rs`、`start_realtime_session` | 入力元のロック | `realtime_recognition_taking_the_microphone_over_keeps_what_the_recorder_heard` |
| RO-11 | リアルタイムの開始は、受信のときに押した世代がいまのものである間だけ効く。停止は世代を進め、開始のモデルの一覧の要求を終える。 | `realtime_asr.rs` | 状態のロックの下の世代と、`Cancel` | `a_stop_ends_a_start_that_waits_for_the_model_list`（`native/core/tests/realtime_asr.rs`） |
| RO-12 | 新しいセッションは、前の持ち主のスレッドが（`realtime_ended`も含めて）終わってから置く。 | `drain_realtime` | 3秒の待ち。過ぎると`realtime_previous_owner_busy` | `a_switch_turned_off_and_on_while_the_server_does_not_answer_starts_again` |
| RO-13 | スイッチは、古いセッションの終わりではなく、起動し直しの結果を聞く。`restarting`は無効化の前に立て、スイッチのロックの下で結果を知らせると同時に下ろす（#1702）。 | `realtime_asr.rs`の起動し直し | スイッチのロック | `the_captions_listen_to_the_device_pages_microphone_unless_overridden`、`a_switch_turned_off_during_a_restart_goes_off_without_a_reason` |
| RO-14 | 同梱のASRサーバーは、スイッチの開始や起動し直しの途中と、従来の録音のVADが使っている間は止めない。サーバーの終わりは、その実行に結びついたセッションにだけ効く。 | `release_asr_server`、`asr_server_ended` | スイッチのロックの下の`starting`と`vad_users`、実行の番号 | `native/core/tests/transcription_vad.rs`、`realtime_servers.rs`の起動の引き継ぎの試験 |
| RO-15 | リアルタイムの項目ごとに、確定の行が`translated`より先、`translated`が`outcome`より先に来て、各項目は1回だけ確定する。 | `delivery.rs` | 読むスレッドの並びと`pending`の集合 | `native/transcription/tests/realtime_delivery.rs` |
| RO-16 | リアルタイムの確定結果は、翻訳を待つ前に、届いたときに読むスレッドの上で、設定、チャットボックスの番号、声の世代を取る。言葉のフィルターが届いたときに判断するのは、マイクの行を送る前に1行ずつ確かめる間（`MIC_CONFIRM_BEFORE_SEND`、#1622、`mic_line_check`）だけである。それ以外では、`realtime-finals`が確定結果を処理するときにフィルターを読むので、待つ間に変えたフィルターがその確定結果に効く。 | `realtime_delivery` | 1つのスレッドの上の届いた順 | `a_final_keeps_the_languages_it_arrived_with_while_it_waits_to_be_translated`、`a_chat_typed_while_a_final_waits_is_not_replaced_by_that_final_in_the_chatbox` |
| RO-17 | メッセージの設定は受け付けたときに固定する。出力のスイッチと経路は、各出力の直前に読み直す。例外は、スナップショットから読むオーバーレイの聞き取りとOCRの字幕の経路と、待ち行列にあるリアルタイムの小さいログの絵である（RR-14）。経路のスイッチを持つマイクと入力したチャットのチャットボックス（`mic_chatbox`、`chat_chatbox`）へ送るのは、経路が受け付けたときにオンで（`snapshot.route_on`）、送るときにもオンのときだけである。翻訳の間にオンにした経路では、そのメッセージは送らない。聞き取りのチャットボックスには経路のスイッチがない（`chatbox_route`は`None`を返す）。 | `Snapshot::capture`、`process_message_stamped` | 言語のロックと写し、各出力での読み直し | 上のリアルタイムとメッセージの試験 |
| RO-18 | 新しいメッセージが出たあとで、古いメッセージがチャットボックスに届くことはない。比較と送信は1つのミューテックスの下で行い、出た送信だけが順番を進める。こうして飛ばしたメッセージは、文を含めずに`process.log`に書き、利用者の自分の行にはそう示す（#1999）。 | `ChatboxOrder` | 番号 | `only_a_message_that_went_out_moves_the_chatbox_order_on`（`messages.rs`の単体試験）、`a_microphone_line_that_loses_its_chatbox_turn_says_so_on_its_row_and_in_the_log`と`a_typed_message_that_loses_its_chatbox_turn_says_so_in_its_answer_and_in_the_log`（`native/core/tests/messages.rs`） |
| RO-19 | 出力は[メッセージ](#メッセージ)の順に動き、訳文の読み上げはVRのオーバーレイを描く前に頼む（#556）。 | `process_message_stamped` | コードの並びだけ | `the_translated_speech_is_asked_for_before_the_vr_overlay_is_drawn` |
| RO-20 | 翻訳は枠の順を保つ。 | メッセージの処理の翻訳の段階 | joinの順 | `several_destinations_translate_at_the_same_time_and_keep_their_slots` |
| RO-21 | 停止の前に受け取った要求の読み上げは、停止のあとで再生しない。 | 押印と読み上げのバス | 声の世代 | `a_stop_or_mute_cancels_speech_and_a_stale_stamp_is_refused` |
| RO-22 | おしゃべりAIの音声は、頼んだセッションに、それがまだ`ready`で実行が終わっていない間だけ置く。 | `talk_ai/audio.rs`の`start` | セッションのロックの下の`Arc::ptr_eq`、phase、終了の確認 | 断るほうの試験はない |
| RO-23 | `sending_audio`は、取り込みのスレッド（Windowsでは`astarot-asr-capture`）の上の取り込みのコールバックで、VRChatが止めていない、レートとチャンネル数のあるマイクの最初のブロックで立つ。VRChatがマイクを止めている間のブロックでは立たない（RR-18）。取り込みを開く`talk-ai-audio`スレッドは`/set/enable/talk_ai_audio`が答えを作る前に始まるので、ふつうは答えのあとで立つが、前に立つこともある。`talk-ai-audio`スレッドは、答えの音声を最大20 ms待つ再生のループの次の回で立ったことを見て、`/run/talk_ai_status`を1回送る。音声がまだ開いている会話のものである間に、セッションのロックと状態のロックの下で状態を読んで送る。停止はこれらのロックを取って音声を止めるので、停止が知らせることはこの知らせより後になり、停止のあとにはこの知らせを送らない（RR-16）。この知らせと答えの間にも順序はない（RO-02）。立つ直前に状態を読んだ答えは、知らせのあとに届いてfalseを示しうる。UIが1秒後に状態を読み直すまで、そのままである。 | `talk_ai/audio.rs`（`play`、`tell_sending`） | 立つことも、その知らせも、答えに対しては並べるものがない。停止に対しては、セッションのロックと状態のロックが知らせを並べる | `the_status_is_sent_once_the_voice_starts_to_go_out`（`native/core/tests/talk_ai.rs`）が知らせを確かめる。`talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server`は立つのを待つ（#1987） |
| RO-24 | おしゃべりAIが止まったあとはサービスへ新しく書き込まず、切った答えの遅れた音声は捨てる。ただし、停止の直前に`Cancel`の確認を通った書き込みは、停止のあとに出ることがある。`Talk::cancel`は`talk-ai`スレッドをjoinしないためである。 | `native/talk-ai/src/session.rs`、`conversation.rs`、`Audio` | 書き込みの前の`Cancel`、答えのIDと再生の世代 | `nothing_goes_to_either_service_after_the_stop`（`native/talk-ai`） |
| RO-25 | 実行の終わりでは、まず`shutdown_requested`を立て、音声認識より先におしゃべりAIを止め、リアルタイムの音声認識はその終わりを待つ前に閉じて無効にし、読み上げのサーバーより先に音声認識を止める。 | `subsystem.rs`、`close_realtime` | 段の順 | `the_parts_stop_phase_by_phase_in_the_order_they_always_did`、`shutdown_closes_running_sessions` |
| RO-26 | ミュートの同期を失うと、OSCのミュートのロックの下で、入力元のロックは取らずにマイク入力をオフに書き、従来の録音の停止は専用のスレッドに任せる。そのスレッドが入力元のロックを取る。入力元のロックの下では、スイッチのキーで決める。そのスレッドは、キーがオフなのにマイク入力を認識している従来の録音だけを止め、スイッチがオフだとUIに知らせる。先にロックを取ったスイッチや音量計の要求は、動く前にその認識を止める。そのため、同期を失ったあとでオンにしたマイク入力はオンのままで、音量計を変えても認識し直さない。マイク入力のオンは、待ち行列が受け取ったときまでに同期を失った回数を持つ（`_mute_sync_losses`）。入力元のロックの下で、同期を失う前に受け取った開始は始めずに`false`で答え、同期を失ったときに途中だった開始は始めたものを止めて`false`で答える。待ち行列を通らない開始は、ハンドラーが動き始めたときから数える。そのスレッドの通知と開始の答えの間に順序はない（RO-02）。開始が回数を最後に確かめたあとで同期を失い、同期を失った側がキーをオフに書く前に開始がキーを読むと、答えは`true`になる。それがスレッドの`false`のあとに出ると、従来の録音はオフなのにスイッチはオンに見える。リアルタイムの経路（`realtime_toggles`）では、そのスレッドはこれまでどおりマイク入力のリアルタイムの音声認識をオフにする。同期を失ったあとでオンにしたものも止め、スイッチの状態でUIに知らせる。 | `lose_mute_sync`、`after_mute_sync_lost`、`end_recognition_left_on`、`stamp_mute_sync`、`set_enable_transcription`、`set_enable_check`、`set_disable_check` | 入力元のロック、スイッチのキー、同期を失った回数。通知と答えの順序を決めるものはない | `a_start_received_before_mute_sync_is_lost_answers_off_and_one_received_after_stays_on`、`the_stop_of_lost_mute_sync_closes_the_recorder_it_cut_off_and_says_the_switch_is_off`、`mic_input_turned_on_before_the_stop_of_lost_mute_sync_stays_on`、`the_meter_changed_before_the_stop_of_lost_mute_sync_does_not_recognise_again`（`transcription.rs`の単体試験）。`a_start_under_way_when_mute_sync_is_lost_answers_off_and_a_start_after_it_stays_on`（`native/core/tests/transcription.rs`）。同期を失ったときに途中だった開始と、そのあとでもう一度オンにしたマイク入力について。スレッドの通知と答えの順序を固定するものはない |
| RO-27 | マイク入力が最後に始まってからミュートの同期を失ったときは、設定画面の再開（`settings_resume`）を断る。従来の録音でもリアルタイムの経路でも、`false`で答えて何も始めない。利用者が内蔵のサーバーを止めたあとの再開と同じである。再開は、受け取ったときまでに同期を失った回数（`_mute_sync_losses`）を、マイク入力が最後に始まったときの回数と比べる。その回数になるのは、マイク入力をオンにした開始だけで、回数が小さくなることはない。`true`で答えたオンは、受け取ったときの回数になる。リアルタイム認識がスイッチを動かすときは、設定画面のページの開始（`/run/start_realtime_asr`）も、処理を始めたときの回数になる。スイッチがそのセッションを示すためである。失敗したオンは、回数を変えない。リアルタイムの経路で断った再開は、スイッチに状態を伝えたうえで、スイッチが示すものを、スイッチのロックの下で読んで答える（`publish_realtime_toggle_shown`）。セッションが動いていれば`true`である。設定画面のページの開始は、マイク入力の開始として数える前にセッションを動かすので、そのあいだに別のロックのキーで来た再開はそのセッションを見つける。デバイスのページの選択でやり直している間も、スイッチはオンのままなので`true`である。そのあとのほかのスレッドからの通知と答えの間に、順序はない（RO-02）。再開がスイッチを読んだあとで設定画面のページの開始がセッションを動かし、スイッチがオンだという通知が再開の`false`より先に出ると、セッションが動いているのにスイッチはオフに見える。スイッチが示すものがまた変わるまで、そのままである。逆に、設定画面のページの開始がセッションを動かしている間に再開がスイッチをオンと読み、そのあとで開始が失敗して、スイッチがオフだという通知が再開の`true`より先に出ると、何も動いていないのにスイッチはオンに見える。これも、スイッチが示すものがまた変わるまで、そのままである。スイッチの要求は1つのロックのキーで順に動く（RO-01）ので、回数は待ち行列が受け取った順に従う。再開を受け取ったあとで同期を失っても、その再開は断らない。そのときは、動いているマイク入力と同じく、同期を失ったことでマイク入力が止まる（RO-26）。設定画面を開いている間の、理由のない`/set/disable/transcription_send`では、再開を断らない。 | `resume_declined`、`mic_started`、`set_enable_transcription`、`enable_realtime_toggle`、`start_realtime` | ロックのキー`/lock/set/transcription_send`と、同期を失った回数。設定画面のページの開始の通知と再開の答えの順序を決めるものはない | `settings_resume_after_a_loss_of_mute_sync_answers_off`（`transcription.rs`の単体試験）、`a_declined_resume_answers_what_the_switch_shows`（`realtime_asr.rs`の単体試験）、`closing_settings_after_mute_sync_was_lost_does_not_resume_mic_input`、`a_start_of_mic_input_that_failed_after_mute_sync_was_lost_does_not_let_settings_resume_it`、`a_start_on_the_settings_page_after_mute_sync_was_lost_turns_mic_input_on`、`a_start_on_the_settings_page_does_not_turn_the_recorder_on_again_after_mute_sync_was_lost`（`native/core/tests/recognition_revocation.rs`）。ページの開始の通知と再開の答えの順序を固定するものはない |

## 危うい順序

次の割り込みは、2026-12-09にコードを読んで見つけた。どれも再現しておらず、試験もない。「確度」は、その割り込みが起こりうるとどれだけ確かに読めたかで、使っていて起きる頻度ではない。

| ID | 割り込み | コード | 起きること | 確度 |
|---|---|---|---|---|
| RR-04 | 開始が始まってから`Legacy`のロックを取るまでの間（たとえば`drain_realtime`の中）に、実行が終わる。`stop_transcription`は入力元のロックなしに`stop_legacy`を呼ぶ。 | `stop_transcription`、`set_enable_transcription` | 開始は停止のあとで取り込みを開き、プロセスが終わるまで動く。その出来事は捨てる。 | 中から低 |
| RR-06 | リアルタイムの開始がロックの外でエンドポイントの一覧を作っている間に、デバイスのページの選択が変わる。追従のスレッドはまだ持ち主を見つけられずに戻る。 | `start_realtime_session`、`follow_device_choice` | セッションは古い選択で始まり、もう一度確かめるものはない。 | 中 |
| RR-07 | ふつうの`/set/disable/transcription_*`が、同梱サーバーを待つ開始の後ろで待つ。両者は同じロックキーを使う。 | `dispatch.rs`、`enable_realtime_toggle` | オフは動かないまま、20秒後に423で答える。メイン画面は代わりに待ち行列を通らない`/run/stop_realtime_asr`で取り消すが、設定による一時停止はふつうのオフを使う。 | ふつうのオフを送るものについては高 |
| RR-08 | リアルタイムのセッションが自分で終わる。`requested`は無効化があるまでtrueのままで、外部のサーバーや設定のページから始めたサーバーでは、その無効化が来ない。 | `realtime_ended`、`realtime_active` | 音量計は断られたまま、代理会話とフローのパネルはその入力元を聞いているものとして扱い、ダウンロードはASRのモデルの置き換えを断る。 | 中 |
| RR-09 | 途中の字幕が`current`の確認を通り、スイッチがオフになり、そのあとロックなしで行を送る。 | `publish_caption` | スイッチがオフになったあとで、途中の字幕がUIに届きうる。UIがそれをどう扱うかは確かめていない。 | 低から中 |
| RR-11 | 新しいリアルタイムの確定結果にチャットボックスの場所を取られた入力したチャットも、読み上げは頼む。 | `process_message_stamped` | チャットボックスは新しいものだけを示したのに、声は新しいメッセージを読み、続いて古いものを読む。 | 仕組みは高。問題かどうかは設計の問い |
| RR-12 | チャットボックスの段階が送らなかったリアルタイムのマイクの確定結果は、順番で飛ばしたとき（`Chatbox::Superseded`）も、送るときに控えたとき（`Chatbox::Withheld`）も、`superseded`になる。 | `process_message_stamped`、`io_trace_chatbox` | 翻訳の間にVRChatのスイッチや経路がオフになったときや、OSCのつながりがないときも、リアルタイムの行は`vrchat_off`ではなく`superseded`になる。 | 中 |
| RR-13 | 送信はOSCのゲートを待つ間チャットボックスのミューテックスを持ち、OSCの送り先の変更は受信を起動し直す間ゲートを持つ。 | `process_message_stamped`、`admit_message`、OSCのアダプター | チャットボックスへの送信はすべて待つ。同じミューテックスが要る`realtime-captions`でのリアルタイムのマイクの確定結果の受け付けも待つ。その間、字幕の読み取りが止まる。 | 中から高 |
| RR-14 | オーバーレイは聞き取りとOCRの字幕の経路をスナップショットから読み、待ち行列にあるリアルタイムの小さいログの絵は実行の終わりだけを確かめる。 | `process_message_stamped` | 行の翻訳の間に経路をオフにしても、その行は描く。聞き取りをオフにしても、すでに待ち行列にある絵は止まらない。2つ目の場合は、コードのコメントにそう書いてある。 | 1つ目は中、2つ目は高 |
| RR-15 | クリップボード、WebSocket、UIへの送信は、それぞれ`current()`を読んでから、ロックなしに動く。 | `process_message_stamped` | その間に停止が来ても、その1つの出力は通る。 | 低 |
| RR-17 | `sending`が立つ前に（RO-23）、サービスが答えの音声を送る。 | `Audio::push` | その音声は捨てる。`the_answer_into_the_virtual_microphone_goes_quiet_while_the_voice_is_muted`（`native/core/tests/talk_ai.rs`）は、`sending_audio`を待たずに最初の答えを送るので、その答えは声のミュートではなく`push`で捨てられることがある。その場合に試験のあとの待ちが成り立つかは確かめていない。 | 捨てることは中、試験は低 |
| RR-18 | 音声の始めから、VRChatがマイクを止めている。 | `talk_ai/audio.rs`の取り込みのコールバック | `sending`が立たない。割り込みとターンの終わりは`talk_not_ready`で答え、答えは捨てる。一度立つと、VRChatがマイクを止めても`sending_audio`はtrueのままである。 | 中 |
| RR-19 | `stop_media`はすぐにマイクのリースを捨て、`talk-ai-audio`スレッドはあとで取り込みを閉じる。 | `stop_media`、`talk_ai/audio.rs`の`run` | おしゃべりAIの取り込みがまだ動いている間に、認識の開始がマイクを開きうる。プラットフォームごとの影響は確かめていない。 | 順序は中、影響は不明 |
| RR-20 | `/set/disable/talk_ai_proxy`は、ワーカーが`End`を処理する前に答える。 | `talk_ai/proxy.rs` | 答えはまだセッションが開いていると示し、その直後の`/set/enable/talk_ai`は`talk_already_running`で答えることがある。ワーカーは`End`を見る前に、取り込みを開く処理で最大5秒待つことがある。 | 中 |
| RR-21 | 古いセッションの`Closed`の通知が、新しい開始の答えのあとに来る。 | `on_update`、`src-ui/logics/talk_ai/talkView.ts` | UIは`session_id`を比べないので、新しいセッションを止まっているように示しうる。窓は取り消しのあと約20 msである。 | 低 |

## 過去の事故

2026-12-09までの2か月に、この経路で順序が原因になった事故とフレーキーな試験である。一覧はすべてではない。2026-11-30から12-06の週のフレーキーな試験の一覧は、項目ごとには読んでいない。あとの変更で直した危うい順序も、変更の欄にRRの番号を添えてここへ移す。

| 変更 | 日付 | 失敗したこと | 前提にしていた順序 | 直し |
|---|---|---|---|---|
| #2093 | 2026-12-10 | 使っていて起きたのではなく、コードを読んで見つけた（単体試験と`native/core/tests/recognition_revocation.rs`の試験で再現した）。設定画面は、開いている間スイッチを止め、閉じるときに戻す。その間にミュートの同期を失うと、中核はマイク入力をオフに書き、マイクを止めたことをUIに知らせたが、閉じるときの再開が、同期がオフのままマイク入力をオンに戻した | 設定画面が止めたものは、閉じるときにも戻すものであること。同期を失ったことで、マイク入力はその間に止まっていた | マイク入力が最後に始まってからミュートの同期を失ったときは、設定画面の再開を断る（RO-27） |
| #2090（RR-16） | 2026-12-10 | #1987で直したフレーキーな試験`talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server`が、スイッチの答えの直後に`sending_audio`のfalseを読んだ。中核は旗が立つ前に答え、立ったことを知らせなかったので、ウィンドウは次に状態を読むまで（最大1秒）それを知らなかった（`native/core/tests/talk_ai.rs`の試験で再現した） | 答えが声を送っていると示すこと、または立ったときに通知がそう示すこと | `talk-ai-audio`スレッドは、`sending`が立ったのを見ると、セッションのロックと状態のロックの下で`/run/talk_ai_status`を1回送る（RO-23）。答えは今もふつうfalseを示す |
| #2036（RR-03） | 2026-12-10 | 使っていて起きたのではなく、コードを読んで見つけた（単体試験と`native/core/tests/transcription.rs`の試験で再現した）。ミュートの同期を失ったあと、そのスレッドが入力元のロックを取る前にマイク入力をもう一度オンにすると、同期を失ったときに切った従来の録音を見て`true`で答えた。そのあとスレッドがその従来の録音を止め、何も知らせなかったので、スイッチはオンなのに何も録らなかった。同期を失ったときに途中だった開始は、スイッチがオフなのに`true`で答えた。マイク入力がオンのときは、スレッドがロックを取るまでリビジョンも進まなかったので、その間に従来の録音が渡したものは出力に届いた | スレッドが止めるのは、同期を失ったときに動いていた従来の録音であること。同期を失ったあとに来るものは、配送世代だけで断れること。スレッドはロックを取ったときに動いているものを止め、開始は切った従来の録音を動いているものとみなした | スイッチがオンなら、同期を失ったときに、リビジョンを進めてから配送世代を取り消す（RO-05）。入力元のロックの下では、スイッチのキーで決める。スレッドはキーがオフなのに残った認識だけを止め、スイッチがオフだとUIに知らせる。スイッチや音量計の要求は、先にその認識を止める。同期を失う前に受け取った開始と、同期を失ったときに途中だった開始は、`false`で答える（RO-26） |
| #2024（RR-02） | 2026-12-10 | 使っていて起きたのではなく、コードを読んで見つけた（`recognition_revocation.rs`の試験で再現した）。従来の録音のエンジンへの要求の間にVRChatがマイクを止めて戻すと、ミュートの前の発話が届いた。ミュートの前に待ち行列にあった音声も、ミュートの間にクラウドのエンジンへ送った | 結果が来たときに作る文字起こしの結果のガードが、取り消しの前に聞いたものを断ること。ガードはそのときの配送世代を読み、従来の録音は配送世代を知らなかった | 従来の録音が配送世代を読む。取り消しの前に聞いたものは、取り消しのあとに受け付ける要求ではエンジンに問い合わせない。文字起こしの結果はその音声を聞いたときの配送世代を持ち、ガードはそれを保つ（RD-05）。配送世代を進める前に従来の録音を一時停止し、一時停止を解く前にもう一度配送世代を進める（RO-08）。listenerを待つ音声は、来たときの配送世代と一時停止の印を持つ。サーバーのVADは、開いている途中のセッションのために持っていたものを、リセットで捨てる |
| #2010（RR-01） | 2026-12-09 | 使っていて起きたのではなく、コードを読んで見つけた（単体試験で再現した）。利用者がスイッチをオフにしたあと、オフが入力元のロックを取るまでに従来の録音が渡した文字起こしの結果が、すべての出力に届いた | オフの取り消しが、そのあとに来るものを断ること。リビジョンはロックの下でしか進まなかった。そのロックは、リビジョンを進める前のほかの要求が持つことがある。たとえば、デバイスを探している間の、同じ入力元のリアルタイムの音声認識の開始 | スイッチのキーがオンなら、オフはリビジョンを進めてから配送世代を取り消す。どちらもロックを待つ前に行う。音量計だけの従来の録音はリビジョンを保ち、音量を送り続ける。ロックを共有しないほかのオフがその間に音量計を動かし始めた場合も同じ |
| #2008（RR-10） | 2026-12-09 | 使っていて起きたのではなく、コードを読んで見つけた。あとで受け付けたメッセージにチャットボックスの順番を取られた従来の録音のマイクの行や入力したメッセージが、行に印もログにも何も残さずに飛ばされた | 順番を取られるほど待つのは、リアルタイムの確定結果だけであること。翻訳が遅ければ、どの入力でも、あとのメッセージが先に出る | 飛ばすことは変えない（RO-18）。利用者の自分の行は`superseded`を示し、`process.log`に文を含まない行を書く |
| #2003（RR-05） | 2026-12-09 | 使っていて起きたのではなく、コードを読んで見つけた。リアルタイムの開始が持ち主を置いてからセッションを始めるまでの間の停止で持ち主が残り、アプリを起動し直すまで、その入力元のあとの開始はどれも`realtime_previous_owner_busy`で失敗した | 持ち主として置いたセッションと配送は必ず始まること | 配送は自分が始めたスレッドだけを待ち、停止のあとは始めない。こうして止められた開始は`realtime_stale_start`で答える |
| #1987 | 2026-12-09 | `talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server`がWindowsのCIで`sending_audio`のfalseを読んだ | スイッチの409が来るころには立っていること | 試験がそれを待つようにした。中核は今も、立つ前に答えることがある（RR-16） |
| #1438 | 2026-11-29 | `/set/enable/talk_ai_audio`が最大で約2分待った | スイッチはおしゃべりAIのロックを短い間しか持たないこと。実際は、サーバーがモデルを読む間持っていた | マイクのarbiter（RO-03） |
| #1358 | 2026-11-28 | アプリを閉じると、30秒の強制終了まで待った | 終了が、待っているスイッチが持つロックを取れること | 実行が終わると待ちを終え、開始は古いものとして答える |
| #1702 | 2026-12-01 | UbuntuのCIでの`the_captions_listen_to_the_device_pages_microphone_unless_overridden` | 古いセッションの終わりが届く前に、起動し直しが結果を知らせること | スイッチのロックの下で結果を知らせる（RO-13） |
| #1707 | 2026-12-01 | 起動し直しの間にスイッチをオフにすると、400の`realtime_stale_start`になった | 起動し直しの間は何も世代を進めないこと | 古い起動し直しを失敗として知らせない |
| `dc4fd34d8`（#427） | 2026-11-17 | 2つのスイッチを一緒にオンにすると、2つ目が失敗した | 両方が開始のロックの前にサーバーの世代を読んだこと | ロックの下で世代を読み直す（RO-14） |
| `7d111570c` | 2026-11-19 | 字幕をオフにしてオンにすると、`realtime_previous_owner_busy`で失敗した | 古いセッションのスレッドが3秒以内に終わること。実際は停止を見ずにネットワークを待っていた | `Cancel`と20 msずつの読み取り（RO-11、RO-12） |
| `e1a8225cb`（#278） | 2026-11-19 | 古い従来の録音の文が、新しい実行のものとして通りえた | ガードを従来の録音の確認のあとで作ってもよいこと | ガードを先に作る（RO-05） |
| `e71ba875d`、`5a6bd58d4` | 2026-11-19 | 翻訳を待つ確定結果が、届いたあとに選んだ言語を使った | 翻訳のときに読む設定が、届いたときのものと同じであること | 届いたときのスナップショット（RO-16） |
| `b2b50d1f5` | 2026-11-18 | あとのメッセージを飛ばすと、前のメッセージがチャットボックスから落ちた | チャットボックスの順番を取ったメッセージは出ること | 出た送信だけが順番を進める（RO-18） |
| `c31c5e5b5` | 2026-11-19 | VRChatのミュートの前の文が、ミュートを戻したあとに出た | ミュートは、その間だけ配送を止めればよいこと | ミュートが配送世代を取り消す（RO-08） |
| #861、#967、#989 | 2026-11-18から11-23 | VRのオーバーレイの字幕の試験が、Windowsの実行の約30%で失敗した | その場で描いても速いこと。実際は最初の絵がフォントを2秒読んでいた | 専用のスレッドで描き、試験は出来事を待つ |
| #1077 | 2026-12-04 | 経路をオフにしたあとで、メッセージがチャットボックスへ行った | 受け付けたときに読んだ経路が、送るときにも成り立つこと | 送るときに経路を読み直す（RO-17） |
| #1249、#1776 | 2026-11-26、12-03 | 声の試験が409の`voice_route_not_ready`を受けた | ファイルにミュートが出たらミュートが終わっていること。実際は中核があとで確かめる | 試験は経路のphaseが`muted`になるのを待つ |
| #1867 | 2026-12-06 | 要求がまだ423で答えるうちに`wait_ready()`が戻った | 処理ワーカーが開いたあとで開始を知らせること | 処理ワーカーを先に開く |
| #1813（#1786） | 2026-12-03 | 負荷のかかったPCで読み上げのサーバーの停止が失敗し、サーバーをもう一度始められなかった | 停止の待ちの間にプロセスが終わること | サーバーは`Stopping`のままで、最大30秒プロセスを探す |

これらの事故には、4つの型が繰り返し出てくる。

- 答えや通知が、それが表す状態より先に出た（#1987、#1702、#1249、#1867）。
- いくつかの直しは、試験に出来事を待たせ、中核の順序はそのままにした（#1987、#1249）。#1987の出来事は、いまは起きたときに中核が知らせる（RR-16、#2090）。答えとの順序は変わらない。
- 中核が順序を守る手段は世代とチケットである。不具合は、ロックの外で番号を読んだり、ガードを取る前に読んだり、守る仕事が始まったあとに読んだりしたところから起きた（#427、`e1a8225cb`、RR-02）。
- メッセージの設定は2つの時点で取る。内容は届いたとき、スイッチは出力のときである（判断80と#1077）。どのフィールドがどちらの時点に属するかは、[メッセージの受付と出力](cross-cutting.md#メッセージの受付と出力)にしか書いておらず、フィールドごとには書いていない。

## コードと食い違う記述

このページを書く間に見つけた、2026-12-09のコードと違う記述である。仕様の更新の決まりに従い、それぞれ判断が出るまでここに記録する。ほかの文書はどれも変えていない。

| ID | 記述 | コード |
|---|---|---|
| RD-01 | [マイクの文字起こし](sequences.md#マイクの文字起こし)は、選んだマイクがないときのマイク入力に`400 /run/error_device {error_code: DEVICE_NO_MIC}`を示す。 | 従来の録音のマイク入力の開始は、デバイスがないとき何も知らせない（`reconfigure`の判断15 (2)）。`DEVICE_NO_MIC`を送るのは、聞き取りと音量計だけである。 |
| RD-02 | 同じ図は、「始めたかどうか」の200の答えを先に描く。 | ハンドラーの中で送る通知が先に出る（RO-02）。エンジンを選んでいないときの答えは400である。エンジンのエラーは、同じエンドポイントで400を送り、続いて200の`false`を送る。 |
| RD-03 | 同じ図の下のリアルタイムの項目は、スイッチをオフにしてオンにすると、止まったサーバーをもう一度始めると言う。 | オフは、ほかに使うものがないときだけサーバーを止める。サーバーがまだ止まる途中にオンにすると、`speech_server_busy`で断られる。 |
| RD-04 | [チャットの送信](sequences.md#チャットの送信)は、エンジンが失敗するたびにエンジンの変更と`error_translation_engine`を示す。 | それを送るのは、エンジンのあとに試すローカルのモデルも失敗したときだけである（`translation.rs`の`translate`）。ローカルのモデルが成功すると、エンジンはそのままで、UIには何も届かない。 |
| RD-07 | 同じ節は、従来のスピーカーは送信の設定がオンのときチャットボックスの番号を取ると言う。 | 設定にかかわらず番号を取る。送らない番号は順番を進めないので、効果は同じである。 |
| RD-08 | 同じ節は、出力のスイッチを各出力の前に読み直すと言う。 | オーバーレイは聞き取りとOCRの字幕の経路をスナップショットから読み、待ち行列にあるリアルタイムの小さいログの絵は実行の終わりだけを確かめる（RR-14）。マイクと入力したチャットのチャットボックスは、送るときだけでなく受け付けたときにも経路がオンである必要がある（RO-17）。 |
| RD-09 | [並行性とロック](ipc-protocol.md#並行性とロック)は、待ち行列を通らないエンドポイントを8つ挙げる。 | `IMMEDIATE_ENDPOINTS`は9つある。9つ目は`/run/stop_saved_phrases_recording`である。生成するエンドポイントの一覧は、すでにこれを待たないものと示している。 |
| RD-11 | [代理会話](ipc-protocol.md#代理会話)は、`/set/disable/talk_ai_proxy`がセッションを終えて状態を答えると言う。 | 答えは、ワーカーがセッションを終える前に出る（RR-20）。 |
| RD-12 | [おしゃべりAIの会話](reference/state-machines.md#おしゃべりaiの会話)は、割り込みの効果として`StopPlayback`と`Truncate`を示す。 | それを送るのは、答えの音声にまだ聞いていない部分があるときだけである（`native/talk-ai/src/conversation.rs`の`interrupt`）。その節は`tools/state_machines/talk-ai-conversation.toml`から生成する。 |
| RD-13 | [リアルタイム字幕と配送結果](data-and-persistence.md#リアルタイム字幕と配送結果)とデバイスのページの注記は、字幕が動いている間に保存した選択で字幕を起動し直すと言う。 | RR-06の窓では起動し直さない。 |

コードと違うコードのコメントは、次のとおりである。

| ID | コメント | コード |
|---|---|---|
| RD-14 | `microphone.rs`のモジュールのコメントは、開始が前のセッションを待つ待ちは、リアルタイムの音声認識の世代で終わると言う。 | `drain_realtime`は決まった3秒を待ち、世代は読まない。 |
| RD-15 | `transcription.rs`のモジュールのコメントは、入力元の従来の録音は入力元のロックの下でだけ変えると言う。 | 実行の終わりの`stop_transcription`は、そのロックなしに`stop_legacy`を呼ぶ（RR-04）。 |
| RD-16 | `lock_order.rs`の決まり3は、リアルタイムの音声認識の状態を、中核のすべてのロックのあとの1つのロックとして扱う。 | リアルタイムの音声認識には4つのロックがあり、その順序は書いていない。`credential_lock`（段は`Credentials`）は、入力元のロックと`Legacy`のロックを持ったまま取る。今は、逆の順に取る道はない。 |
| RD-17 | `messages.rs`のモジュールのコメントは読み上げを最後に挙げ、`SpeechStage::Translated`は出力と履歴のあとに来ると言う。 | 訳文の読み上げは、チャットボックスのすぐあとに頼む（RO-19）。 |
| RD-18 | `on_update`（`talk_ai.rs`）のコメントは、アバターの合図は状態を手放したあとで伝えると言う。 | 合図は、状態をロックする前に伝える。 |
| RD-19 | `recorder.rs`のモジュールのコメントは、取り込みのスレッドは待ち行列に入れるだけだと言う。 | 読み取りの失敗も知らせる。 |

## このページの更新

- 変更が[順序の前提](#順序の前提)の順序を動かすときは、同じPRでその行を変える。
- 直しが危うい順序をなくしたときは、その行をPRと一緒に[過去の事故](#過去の事故)へ移す。
- [コードと食い違う記述](#コードと食い違う記述)の記述に判断が出たら、文書かコードを直し、その行を消す。
- ずれたときに試験を落としたい状態機械は、コードの隣の試験と一緒に`tools/state_machines/`に置く（[状態機械](reference/state-machines.md)）。ここの図は確かめない。
