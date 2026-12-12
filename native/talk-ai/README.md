# astarot-talk-ai

The talk AI's connection to a realtime conversation service (#388, [ADR-018](../../docs/adr/adr-018-talk-ai-through-external-services.md)).
The core connects this crate to settings, credentials and consent in `native/core/src/controller/talk_ai.rs`. Its `talk_ai/audio.rs` and `talk_ai/screen.rs` send voice and pictures to the selected service. Spoken answers return over WebSocket. The app runs no conversation model.

## What it does

| File | What |
|---|---|
| `src/openai.rs` | The events sent (`session.update`, `input_audio_buffer.append`, `input_audio_buffer.commit`, `response.create`, `response.cancel`, `conversation.item.create` with a JPEG, `conversation.item.delete`, `conversation.item.truncate`) and the events read, by their GA names |
| `src/gemini.rs` | Gemini Live setup, audio and JPEG input, spoken replies and turn boundaries |
| `src/conversation.rs` | What the conversation is doing, without I/O: opening, listening, answering; how far the app played an answer; where an answer the user cut into is cut |
| `src/connection.rs` | Opening the WebSocket: `wss://` over TLS with the Mozilla roots, through the system proxy; `ws://` only to this PC and the LAN; `Authorization` for OpenAI-compatible services and `x-goog-api-key` for Gemini Live |
| `src/session.rs` | One conversation on a thread of its own: what the app sends, what it hears, and the right to stop it |

Audio is 16-bit PCM, mono, little-endian, at 24 kHz both ways. The OpenAI adapter keeps only the newest JPEG by default (`Options::keep_images`).

## Services

Gemini Live uses the Gemini Developer API (`gemini::URL` on `generativelanguage.googleapis.com`). It detects turns automatically and accepts PCM audio and JPEG frames in `realtimeInput`. The two services below use OpenAI Realtime events.

| | OpenAI | vLLM-Omni (v0.34.0, turn-based) |
|---|---|---|
| URL | `wss://api.openai.com/v1/realtime` | `ws://<host>:<port>/v1/realtime` |
| Model | `?model=` (required) | `?model=` may be left out; a name that is not the served one is refused |
| Key | `Authorization: Bearer` | Optional |
| Turns | Server VAD by default: the service answers and cancels an answer the user cuts into by itself | The app ends each turn (`Talk::end_turn`) |
| Instructions | In the session | Read only from `response.create`, so they go there too |
| Pictures | `conversation.item.create` with `input_image` (a JPEG as a data URL) and the `detail` the user chose | The same item without `detail`. It passes `input_image` on to the model it serves, so the core sends pictures only once the user says that model takes images (#388) |

What was checked of the OpenAI-compatible protocols, and where, is in the pull request of stage 1. The
pictures of vLLM-Omni were checked later, in the code of v0.34.0 (`entrypoints/openai/realtime/`)
and in its realtime example, which sends the same data URL.

## Interrupting an answer

Gemini Live has no item to truncate. When the app stops an answer, it discards the rest of that turn.

For OpenAI Realtime, the service makes an answer's audio faster than it plays. When the user cuts in, the app stops
playing it (`Event::StopPlayback`) and the answer's item is cut where the user stopped hearing
it (`conversation.item.truncate` with the milliseconds the app reported through
`Talk::played`), so that the model knows what was said. The cut is never past the audio that
came.

## Proxy conversation

`src/proxy/` is the proxy conversation mode (#980, #1093; the design is
`docs/design/talk-ai-proxy-conversation-2026-11-30.md`): the talk AI listens to the
people around the user and answers them on the user's behalf. It is pure, like
`src/conversation.rs`: no I/O and no clock; the core gives it the time.

| File | What |
|---|---|
| `src/proxy/trust.rs` | Whether something heard may reach the proxy (#1561): too little voice, no words, one character over and over, the recognition's vocabulary hint written out (#1508), anything heard while an answer plays and 400 ms after it, and a transcript that repeats one of the last two answers |
| `src/proxy/machine.rs` | The session's fixed states (`idle`, `connecting`, `listening`, `thinking`, `answering`, `yielded`, `muted`, `rate_limited`, `failed`) and what each input asks of it (#1562): the call names and the 45-second window, the 1-second pause, the user stepping in and the return after 20 seconds, mute, the 4-second cooldown and the rolling budget, the 15-second answer, the circuit breaker, the unattended limit and the in-memory transcript of 100 lines. Turn numbers drop anything late |
| `src/proxy/address.rs` | What a turn's words say: a call name, a backchannel, a goodbye, an attempt to steer the proxy, a question after the user's personal information |
| `src/proxy/engine.rs` | `ProxyEngine`, the boundary to the service that decides each turn: the turn and its context in, `Silent` or `Reply` out |
| `src/proxy/prompt.rs` | The three tiers a text engine is told (ASTAROT's policy, the user's note, what was heard as JSON data) and the reading of its JSON answer |
| `src/proxy/safety.rs` | The checks before an answer is spoken (two sentences, 120 characters in Japanese or 220 in other languages, no links, addresses or numbers, no blocked words), the spoken notice, the fixed deferral and the budget |

## Privacy

Nothing is logged. Audio, pictures, what was said and the key never go into errors or
updates; failures are fixed codes (`talk_*`), and a service's error keeps only its code. The
key's `Debug` shows `Key(..)`.

## Tests

`cargo test --manifest-path native/talk-ai/Cargo.toml`: the events and the conversation as pure
functions (with proptest for the reading of events), and a conversation through the real
WebSocket with a stand-in for the service on this PC (`tests/fake_service.rs`). No test reaches
a real service: `Network::LoopbackOnly` refuses any other host.
