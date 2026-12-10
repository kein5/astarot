# Realtime path risks and incidents (2026-12-11)

[日本語版](#リアルタイム経路の危うい順序と事故2026-12-11日本語版)

This record holds the risky orderings (RR), the past incidents and the statements that disagreed with the code (RD) that [Realtime path: states and ordering](../spec/realtime-path.md) listed until they were moved here (option (a) of item 10 in decision set 271, 2026-12-11). The states, the threads, the generations, the shared state and the ordering assumptions (RO) stay on that page. The IDs here (RR and RD) are those that code comments name, some of them with `docs/spec/realtime-path.md`.

This record is not updated any more: a later finding or the fix of a row goes to an Issue, and a later review of the path is a new record. It shows the tables as that page had them on `main` at commit `92e83cd50` (2026-12-11). A row that a later change makes wrong stays as it is.

## How it was made

The risky orderings and the statements that disagreed with the code were found by reading the code on `main` at commit `3c123e95e` (2026-12-09), when that page was written. None of the risky orderings was reproduced. As fixes were merged up to 2026-12-10, the page moved their rows from the risky orderings to the past incidents and removed the statements that were decided. The rows were not read against the code again when they were moved here.

To find the Issue that tracks the open statements, search the repository's issues for an RD ID, such as `RD-08`.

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

Incidents and flaky tests on this path in the two months before 2026-12-09 whose cause was an order. The list is not complete: the weekly list of flaky tests for 2026-11-30 to 12-06 was not read item by item. Risky orderings that changes fixed up to 2026-12-10 are here too, with their RR numbers beside the changes.

| Change | Date | What failed | The order assumed | Fix |
|---|---|---|---|---|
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
- A message's settings are taken at two moments: on arrival for the content and at the output for the switches (decision 80 and #1077). Which fields belong to which moment is written only in [Accepting and outputting messages](../spec/cross-cutting.md#accepting-and-outputting-messages), not field by field.

## Statements that disagreed with the code

Statements found while writing [Realtime path: states and ordering](../spec/realtime-path.md) that differed from the code on 2026-12-09. That page recorded them until each was decided and removed the rows decided before this record was made; none was changed in the other documents. The rows below were still open when this record was made. They are tracked in one Issue, with a checkbox for each row.

| ID | Statement | The code |
|---|---|---|
| RD-01 | [Microphone transcription](../spec/sequences.md#microphone-transcription) shows `400 /run/error_device {error_code: DEVICE_NO_MIC}` for Mic input when the chosen microphone is missing. | The recorder's Mic input start tells nothing when it has no device (decision 15 (2) in `reconfigure`); only Listening and the volume meter send `DEVICE_NO_MIC`. |
| RD-02 | The same diagram draws the 200 answer "whether it started" first. | Notifications sent inside the handler go first (RO-02). With no engine selected, the answer is a 400; an engine error sends a 400 on the same endpoint, then a 200 `false`. |
| RD-03 | The realtime bullet under the same diagram says that turning a switch off and on starts a hung server again. | Turning it off stops the server only when nothing else uses it, and turning it on while the server is still stopping is refused with `speech_server_busy`. |
| RD-04 | [Sending a chat message](../spec/sequences.md#sending-a-chat-message) shows the engine change and `error_translation_engine` whenever the engine fails. | They are sent only when the local model, tried after the engine, also fails (`translate` in `translation.rs`). When the local model succeeds, the engine stays and the UI hears nothing. |
| RD-07 | The same section says the conventional speaker gets a chatbox number when its send setting is on. | It gets one whatever that setting is. A number that is never sent does not move the order, so the effect is the same. |
| RD-08 | The same section says the output switches are read again before each output. | The overlay reads the speaker and OCR caption routes from the snapshot, and a queued realtime small-log picture checks only the end of the run (RR-14). The chatbox of the microphone and of typed chat needs its route on at admission as well as at the send (RO-17). |
| RD-09 | [Concurrency and locks](../spec/ipc-protocol.md#concurrency-and-locks) lists eight endpoints that skip the queue. | `IMMEDIATE_ENDPOINTS` has nine: `/run/stop_saved_phrases_recording` is the ninth. The generated endpoint list already says it is immediate. |
| RD-11 | [Proxy conversation](../spec/ipc-protocol.md#proxy-conversation) says `/set/disable/talk_ai_proxy` ends the session and answers its status. | The answer comes before the worker ends the session (RR-20). |
| RD-12 | [Talk AI conversation](../spec/reference/state-machines.md#talk-ai-conversation) gives `StopPlayback` and `Truncate` as the effect of an interrupt. | They are sent only when some of the answer's audio is unheard (`interrupt` in `native/talk-ai/src/conversation.rs`). That section is generated from `tools/state_machines/talk-ai-conversation.toml`. |
| RD-13 | [Realtime captions and delivery outcomes](../spec/data-and-persistence.md#realtime-captions-and-delivery-outcomes) and the Device page's notes say that a choice saved while captions run restarts them. | Not in the window of RR-06. |

Comments in the code that differed from it:

| ID | Comment | The code |
|---|---|---|
| RD-14 | The module comment of `microphone.rs` says a start's wait for the previous session ends through realtime recognition's generation. | `drain_realtime` waits a fixed 3 s and does not read the generation. |
| RD-15 | The module comment of `transcription.rs` says a source's recorder is changed only under the source's lock. | `stop_transcription` at the end of the run calls `stop_legacy` without it (RR-04). |
| RD-16 | Rule 3 of `lock_order.rs` treats realtime recognition's state as one lock, after all the core's locks. | Realtime recognition has four locks whose order is not written down, and `credential_lock` (level `Credentials`) is taken while the source's lock and the `Legacy` lock are held. No path takes them the other way round today. |
| RD-18 | A comment in `on_update` (`talk_ai.rs`) says the avatar's cue is told after the state is let go. | The cue is told before the state is locked. |
| RD-19 | The module comment of `recorder.rs` says the capture thread only queues. | It also reports read failures. |

---

# リアルタイム経路の危うい順序と事故（2026-12-11）（日本語版）

この記録は、[リアルタイム経路の状態と順序](../spec/realtime-path.md#リアルタイム経路の状態と順序日本語版)が載せていた危うい順序（RR）、過去の事故、コードと食い違っていた記述（RD）を、そのページから移したものである（判断セット271の★10の（a）、2026-12-11）。状態、スレッド、世代、共有する状態、順序の前提（RO）は、そのページに残す。ここのID（RRとRD）は、コードのコメントが挙げるIDで、`docs/spec/realtime-path.md`と一緒に挙げるものもある。

この記録は、もう更新しない。あとで見つけたことや、行の直しはIssueにし、経路をあとで見直したら新しい記録にする。この記録は、2026-12-11の`main`のコミット`92e83cd50`で、そのページにあったとおりの表を示す。あとの変更で正しくなくなった行も、そのまま残す。

## 調べ方

危うい順序とコードと食い違っていた記述は、そのページを書いたときに、2026-12-09の`main`のコミット`3c123e95e`のコードを読んで見つけた。危うい順序は、どれも再現していない。2026-12-10までに直しがマージされるたび、そのページは直った行を危うい順序から過去の事故へ移し、判断が出た記述を消した。ここへ移すときには、行をコードと読み直していない。

判断が出ていない記述を追うIssueは、リポジトリのIssueをRDのID（たとえば`RD-08`）で探すと見つかる。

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

2026-12-09までの2か月に、この経路で順序が原因になった事故とフレーキーな試験である。一覧はすべてではない。2026-11-30から12-06の週のフレーキーな試験の一覧は、項目ごとには読んでいない。2026-12-10までの変更で直した危うい順序も、変更の欄にRRの番号を添えて載せている。

| 変更 | 日付 | 失敗したこと | 前提にしていた順序 | 直し |
|---|---|---|---|---|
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
- メッセージの設定は2つの時点で取る。内容は届いたとき、スイッチは出力のときである（判断80と#1077）。どのフィールドがどちらの時点に属するかは、[メッセージの受付と出力](../spec/cross-cutting.md#メッセージの受付と出力)にしか書いておらず、フィールドごとには書いていない。

## コードと食い違っていた記述

[リアルタイム経路の状態と順序](../spec/realtime-path.md#リアルタイム経路の状態と順序日本語版)を書く間に見つけた、2026-12-09のコードと違う記述である。そのページは、それぞれ判断が出るまで記録し、この記録を作る前に判断が出た行を消した。ほかの文書はどれも変えていない。下の行は、この記録を作ったときにまだ判断が出ていなかった。1つのIssueで、行ごとのチェックボックスにして追う。

| ID | 記述 | コード |
|---|---|---|
| RD-01 | [マイクの文字起こし](../spec/sequences.md#マイクの文字起こし)は、選んだマイクがないときのマイク入力に`400 /run/error_device {error_code: DEVICE_NO_MIC}`を示す。 | 従来の録音のマイク入力の開始は、デバイスがないとき何も知らせない（`reconfigure`の判断15 (2)）。`DEVICE_NO_MIC`を送るのは、聞き取りと音量計だけである。 |
| RD-02 | 同じ図は、「始めたかどうか」の200の答えを先に描く。 | ハンドラーの中で送る通知が先に出る（RO-02）。エンジンを選んでいないときの答えは400である。エンジンのエラーは、同じエンドポイントで400を送り、続いて200の`false`を送る。 |
| RD-03 | 同じ図の下のリアルタイムの項目は、スイッチをオフにしてオンにすると、止まったサーバーをもう一度始めると言う。 | オフは、ほかに使うものがないときだけサーバーを止める。サーバーがまだ止まる途中にオンにすると、`speech_server_busy`で断られる。 |
| RD-04 | [チャットの送信](../spec/sequences.md#チャットの送信)は、エンジンが失敗するたびにエンジンの変更と`error_translation_engine`を示す。 | それを送るのは、エンジンのあとに試すローカルのモデルも失敗したときだけである（`translation.rs`の`translate`）。ローカルのモデルが成功すると、エンジンはそのままで、UIには何も届かない。 |
| RD-07 | 同じ節は、従来のスピーカーは送信の設定がオンのときチャットボックスの番号を取ると言う。 | 設定にかかわらず番号を取る。送らない番号は順番を進めないので、効果は同じである。 |
| RD-08 | 同じ節は、出力のスイッチを各出力の前に読み直すと言う。 | オーバーレイは聞き取りとOCRの字幕の経路をスナップショットから読み、待ち行列にあるリアルタイムの小さいログの絵は実行の終わりだけを確かめる（RR-14）。マイクと入力したチャットのチャットボックスは、送るときだけでなく受け付けたときにも経路がオンである必要がある（RO-17）。 |
| RD-09 | [並行性とロック](../spec/ipc-protocol.md#並行性とロック)は、待ち行列を通らないエンドポイントを8つ挙げる。 | `IMMEDIATE_ENDPOINTS`は9つある。9つ目は`/run/stop_saved_phrases_recording`である。生成するエンドポイントの一覧は、すでにこれを待たないものと示している。 |
| RD-11 | [代理会話](../spec/ipc-protocol.md#代理会話)は、`/set/disable/talk_ai_proxy`がセッションを終えて状態を答えると言う。 | 答えは、ワーカーがセッションを終える前に出る（RR-20）。 |
| RD-12 | [おしゃべりAIの会話](../spec/reference/state-machines.md#おしゃべりaiの会話)は、割り込みの効果として`StopPlayback`と`Truncate`を示す。 | それを送るのは、答えの音声にまだ聞いていない部分があるときだけである（`native/talk-ai/src/conversation.rs`の`interrupt`）。その節は`tools/state_machines/talk-ai-conversation.toml`から生成する。 |
| RD-13 | [リアルタイム字幕と配送結果](../spec/data-and-persistence.md#リアルタイム字幕と配送結果)とデバイスのページの注記は、字幕が動いている間に保存した選択で字幕を起動し直すと言う。 | RR-06の窓では起動し直さない。 |

コードと違っていたコードのコメントは、次のとおりである。

| ID | コメント | コード |
|---|---|---|
| RD-14 | `microphone.rs`のモジュールのコメントは、開始が前のセッションを待つ待ちは、リアルタイムの音声認識の世代で終わると言う。 | `drain_realtime`は決まった3秒を待ち、世代は読まない。 |
| RD-15 | `transcription.rs`のモジュールのコメントは、入力元の従来の録音は入力元のロックの下でだけ変えると言う。 | 実行の終わりの`stop_transcription`は、そのロックなしに`stop_legacy`を呼ぶ（RR-04）。 |
| RD-16 | `lock_order.rs`の決まり3は、リアルタイムの音声認識の状態を、中核のすべてのロックのあとの1つのロックとして扱う。 | リアルタイムの音声認識には4つのロックがあり、その順序は書いていない。`credential_lock`（段は`Credentials`）は、入力元のロックと`Legacy`のロックを持ったまま取る。今は、逆の順に取る道はない。 |
| RD-18 | `on_update`（`talk_ai.rs`）のコメントは、アバターの合図は状態を手放したあとで伝えると言う。 | 合図は、状態をロックする前に伝える。 |
| RD-19 | `recorder.rs`のモジュールのコメントは、取り込みのスレッドは待ち行列に入れるだけだと言う。 | 読み取りの失敗も知らせる。 |
