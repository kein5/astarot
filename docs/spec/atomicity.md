# Read-decide-write atomicity

[日本語版](#読み判断書き込みの原子性日本語版)

This page sets the rules for a flow that reads a saved value or a running state, decides from it and then changes a setting or a state (a "read-decide-write" flow below). It also records an inventory of the flows of this shape in the code on `main` on 2026-12-10 (commit `09c398052`), and whether each keeps the rules.

The order of requests and the lock keys are in [Concurrency and locks](ipc-protocol.md#concurrency-and-locks), the order in which the core takes its own locks is in `native/core/src/controller/lock_order.rs`, the generations and the order of the realtime path are in [Realtime path: states and ordering](realtime-path.md), and the saving behavior promised to users is in [Saving settings](cross-cutting.md#saving-settings) and [Changing API keys](cross-cutting.md#changing-api-keys). This page does not repeat them. It says under which lock a new flow does what, and where the present flows do not keep the rules.

Code is named by file and function, not by line. Where this page and the code differ, the code is right.

## Flows this page covers

The rules cover a flow that does these three things in order:

1. Read: a saved setting, a running state (a connection, a session, a switch, a server) or an outside service's answer.
2. Decide: from what was read, whether to accept or refuse, what to write, or whether to start or stop something.
3. Write: change a setting or a running state. Actions toward the outside count too, such as starting to send, opening the microphone or starting a server.

If another writer changes what step 1 read before step 3, the flow breaks. It breaks in one of three ways.

| How it breaks | What happens | Example |
|---|---|---|
| Overwrite from an old decision | A value made from an old value is written back, and the other writes in between are lost | The engine status tables written back whole (RV-04) |
| Applying an old result | A result checked for an old value is applied after the value changed | Issue #2020 (RV-01) |
| Answer and state disagree | The flow answers success after another writer removed the state it committed | CodeRabbit's finding on PR #2019 |

These flows are not covered:

- A flow that writes one value without reading anything. A write decided only by checking the value is checked and saved together by `Config` inside its own lock, and no other write comes in between (`Config::set`).
- A flow that only reads for display. When it reads values that are used together, though, it reads them inside the lock their writers take (`Snapshot::capture` reads the languages and the engines inside `language_lock`).

## Rules

### AR-01: Keep the basis of a decision and the write in one lock

Read the values a decision uses inside the same lock as the write, or read them again there. Use a lock that every writer of those values and of the written values takes.

"Every writer" includes threads that are not requests: the message pipeline (the recorder's transcription thread, `realtime-finals` and the dispatcher's workers), the overlay threads, start-up, background checks, failure handling and the end of the run. If one writer does not take the lock, the flow is not kept even when the others take it. The race of Issue #2020 came from saving the URL, which takes `credential_lock`, together with checking the connection, which did not (found by reading the code, not reproduced).

### AR-02: Check slowly outside the lock, commit inside it

Do not hold a core lock while you wait for a network query, for a model to load or for files to be scanned. Make a decision that waits in this order:

1. Take the lock, note the basis of the decision (the key, the URL, the selected model and so on) and let the lock go.
2. Check outside the lock, with a candidate (a new session or client) apart from the running state (AR-03).
3. Take the lock again and compare the noted basis with the present values. If they differ, do not apply the result: refuse, and answer the saved value.
4. Commit inside the same lock.

In the code on the date above, `set_registry_key`, `set_compatible_key`, `set_compatible_key_and_url` and `set_custom_whisper_key_and_url` take this form (`native/core/src/controller/translation.rs`, `transcription.rs`). `set_papago_key` takes the same steps, but on that date its requests were not under the request lock of the key's delete, and a delete could run between the steps, so it is listed as RV-05.

### AR-03: A check does not change the running state

Check a new value with a separate candidate. Do not drop or replace the running connection, session, model list or selection while checking or when the check fails.

Before PR #2019, `set_server_url` checked a new URL in the slot of the running connection, so trying a URL that did not answer was enough to cut the running connection.

### AR-04: Read and write one setting inside `Config`

When the only value a decision uses is the setting it writes, use a function that reads and writes inside `Config`'s own lock:

- `Config::set_from`, `Config::update` and `write_json_from`: pass a function that makes the new value from the present one.
- `Config::set_many`: save several settings together, only when all of them pass their checks.
- Merging with the present value (`ctx`) inside the setting's check (`Check` in `schema.rs`): the settings whose requests send only some fields (`SAVED_PHRASES`, `ROUTE_SWITCHES`, `EXPERIMENTAL_FEATURES` and others) take this form.

Do not read a setting that other threads write with `read`, change it locally and write it back with `write` or `store_json`. A setting that keeps one entry per engine in one table (`SELECTABLE_TRANSLATION_ENGINE_STATUS` and the like) is the typical case.

### AR-05: In a commit, write the signal last

In a commit, write a value that other flows read as "changed" (a value that advances a generation or a number) after what that value assumes.

In PR #2019, saving the LM Studio or Ollama URL advances the generation of the translation history (`TRANSLATION_HISTORY_SETTINGS`), so the connection is replaced first and the URL saved after it. In the opposite order, a translation accepted in between is sent to the old server, and its answer stays in the history of the new generation.

Saving a translation API key takes the opposite order (the key is saved first, then the connection is replaced), and `AUTH_KEYS` advances the history's generation too. This order is kept as it is (option (b) of decision 2 in PR #2019), because the destination is the same service: only the history of the translations accepted while the connection is replaced is off, and they went to the same service. The code does not limit how many translations that can be. This flow is handled as AE-05.

### AR-06: Build answers and notices from what was committed

Build a request's answer and the notices to the UI from the values the flow committed inside the lock. Do not answer success from a state read after the lock was let go.

CodeRabbit's finding on PR #2019 was this: after `set_server_url` put in the new connection and before it told the UI the models, a check of the old URL failed and removed the connection, so the save answered success with no connection. If the connection check takes the same lock (AR-01), this disagreement cannot happen.

### AR-07: Writes from the UI send a difference or an expected value

A request that the UI builds whole from what it read before is a read-decide-write across processes. For a value that changes from several places, send it in one of these ways:

- Send only the fields that changed, and the core merges them with the present value inside a lock (`/set/data/voice_settings`, `SAVED_PHRASES`, `ROUTE_SWITCHES`).
- Add the value the UI assumed (`expected`), and the core refuses with `settings_changed` when the present value differs (applying a model download).

Whether to change the existing requests that send the whole value (`/set/data/speech_server_settings` and others) is not decided on this page (open).

## Choosing the lock

Decide in this order:

1. Write down the basis of the decision (the values read) and the results (the values written and the actions toward the outside).
2. List every writer of each, including request handlers, threads that are not requests, start-up and the end of the run.
3. Of the locks every writer takes, choose the narrowest. The present locks are in the table below.
4. When every writer is a request, one lock key for all of them is enough. Say so in a comment next to the writers (the comment on the desktop caption settings in `routes.rs` takes this form).
5. When a writer is not a request, use a core lock or a part's lock. A lock key orders only the requests.
6. When you add a lock to the core, add its place to `Level` in `lock_order.rs`. Prefer a lock that exists.

| Layer | Examples | What it keeps | What it does not cover |
|---|---|---|---|
| Request lock keys (`canonical_lock_key` in `dispatch.rs`) | `/lock/credential/<provider>`, `/lock/obs_websocket_lifecycle`, `/lock/set/<name>`, the endpoint itself | Requests with the same key run one at a time, in the order they came | Requests with other keys, threads that are not requests, work during start-up |
| The core's ordered locks (`OrderedMutex`) | `credential_lock`, `language_lock`, `vr_window_lock`, `talk_ai` | Writes from any thread are ordered | Cannot be held while waiting (AR-02) |
| A part's locks | `settings_lock` of reading aloud, of the speech servers and of realtime recognition, the realtime state, the mute lock, `log` of the conversation log, `control` of chat reading, `apply_lock` of model downloads | That part's state and settings | Writers outside the part |
| The settings' lock (inside `Config`) | `set_from`, `update`, `write_json_from`, `set_many`, merging inside a check | Reading and writing one setting (several with `set_many`) | State outside the settings (sessions, connections) |

A lock key makes requests with the same key wait behind a slow one. A request that waits more than about 20 seconds is answered 423 without running ([Concurrency and locks](ipc-protocol.md#concurrency-and-locks)). Take this wait into account when you put requests that wait under one key.

## Exceptions

A flow that meets one of these conditions need not keep AR-01 (AE-05 alone is an exception to the order of AR-05). List a flow you make an exception in this page's inventory with its ID and reason, and write the exception's ID in a comment at that place in the code.

"The overlap is short" or "a user rarely does both at once" does not make an exception by itself. The overlap of the race of Issue #2020 was short too.

| ID | Condition | Example |
|---|---|---|
| AE-01 | There is one writer: one endpoint (whose requests run one at a time under its lock key) or one thread that owns the value writes it, and a comment next to the writer says so | The desktop caption settings (the calls of `store_object` in `routes.rs`) |
| AE-02 | On a path that cannot hold a lock throughout, the generation or number read at the start is compared before each effect, and the work is dropped when it is old. The gap left between the comparison and the effect is listed, with what happens, in the tables (RO, RR) of [Realtime path: states and ordering](realtime-path.md) | The outputs of the realtime path (RR-09, RR-15) |
| AE-03 | Start-up writes the value before any request or thread that writes the same value can run. If a request that writes the same value can run before start-up ends (`OPEN`), this exception does not apply | Moving the hand reach position in `make_overlay`, moving `managed` in `Voice::new` |
| AE-04 | A derived value used for display, which the next check puts right, and the code says what puts it right and when. This exception does not apply if any of these can happen while the old value stands: sending data outside, starting to send, bringing back a deleted key or secret, changing a choice the user saved, opening the microphone, downloading a model, changing an audio route, or answering success about a state that is not there | None (not used now). Allowed by option (a) of decision 4 in PR #2044 (2026-12-10) |
| AE-05 | Only the order of AR-05 is not kept. The destination does not change across the signal, and only the result of work accepted on the old side stays slightly off. A decision record says to keep it, after weighing the work of aligning it against the size of the gap | Saving a translation API key (RW-03, RW-04 and the OpenAI-compatible case of RW-05; option (b) of decision 2 in PR #2019). The speech recognition keys (`TRANSCRIPTION_AUTH_KEYS`) do not advance a generation, so this does not concern them |

## Inventory

The inventory was made by reading the code of commit `09c398052` on `main`. No race was reproduced. It was made this way:

- The functions in `native/core/src` that read a setting and write one were listed mechanically (66 of them).
- The writers of credentials, connections, sessions, model lists and the engine status tables were followed one by one.
- Every place that takes a core lock (`credential_lock`, `language_lock`, `vr_window_lock`) was read. Of the parts' locks, only the places that write settings were read. The `talk_ai` lock and the inside of Talk AI's session were not read.
- The running state of the realtime path (switches, recorders, sessions, the microphone) is left to [Realtime path: states and ordering](realtime-path.md) and not counted in these tables ([Flows of the realtime path](#flows-of-the-realtime-path) below).

"Confidence" is how sure the reading is that the interleaving can happen, not how often it happens in use.

### Flows that keep the rules

| ID | Flow | Basis of the decision | What it writes | Lock | Notes |
|---|---|---|---|---|---|
| RW-01 | Saving one setting, and partial updates | The setting itself | That setting | Inside `Config` (AR-04) | Partial updates merge inside the check (`SAVED_PHRASES`, `ROUTE_SWITCHES`, `EXPERIMENTAL_FEATURES`) |
| RW-02 | Writing `config.json` | Every value saved | The file | The save lock and the OS file lock | [Saving in the core](cross-cutting.md#saving-in-the-core) |
| RW-03 | Saving a translation API key (`set_registry_key`, `set_compatible_key`) | The selected model, the URL | `AUTH_KEYS`, the session, the model list | Read again under `credential_lock` (AR-02) | `Config::update_key` reads and writes separately, so it relies on its caller holding `credential_lock` (all 10 callers hold it). Saving the key first is AE-05. `set_papago_key` takes the same form, but on the date above it is RV-05 |
| RW-04 | Saving the DeepL key (`set_deepl_key`) | None (the outside service's answer) | `AUTH_KEYS`, the session | Lock key `/lock/credential/deepl` and `credential_lock` | Saving and deleting run in the order they came under the same key. Saving the key first is AE-05 |
| RW-05 | Saving a URL and key pair (`set_compatible_key_and_url`, `set_custom_whisper_key_and_url`) | The URL, the key, the selected model | The URL, the key, the session, the models | Noted and read again under `credential_lock` (AR-02) | Saving the OpenAI-compatible key first is AE-05 |
| RW-06 | Changing a URL alone (`set_endpoint_url`), Papago's Client ID (`set_papago_client_id`) | The present URL, whether a key is saved | The URL, the Client ID | `credential_lock` | |
| RW-07 | Deleting a key (`delete_translation_key`, `delete_transcription_key`) | None | The key, the models, the status table | `credential_lock` | The status table it writes is RV-04 |
| RW-08 | Saving a speech recognition key (`set_transcription_key`) | The selected model, Custom Whisper's URL | The key, the models, the choice | Lock key `/lock/credential/<service>` and `credential_lock` | Reads the choice outside the lock, but does not run beside the requests with the same key. The writers outside the key are RV-06 and RV-12 |
| RW-09 | Saving the LM Studio or Ollama URL (`set_server_url`) | The candidate server's answer | The session, the URL, the models | `credential_lock` (AR-02, AR-03, AR-05) | The flow itself keeps the rules. The other request writers of the same session take turns with it since #2021 (RW-19, RW-20). The writers that are not requests are RV-03 and RV-15 |
| RW-10 | Choosing and swapping languages, tabs and engines, and the engine following them (`set_languages`, `set_engines`, `set_tab`, `swap_languages`, `update_translation_engine_and_list`, `fall_back_to_local`) | Languages, tabs, engines | The same | `language_lock` | `set_languages` builds from the value at the time it saves (`write_json_from`). The writer outside the lock is RV-07 |
| RW-11 | The VR windows' settings (`set_log_settings`, `set_vr_panel_opacity`, `set_vr_launcher_hand`, `reset_vr_launcher`, `on_overlay_position` on the overlay thread) | The saved window settings | The same | `vr_window_lock` | The UI's requests and the overlay thread take the same lock |
| RW-12 | Reading-aloud and output settings (`/set/data/voice_settings`, `apply_rvc_download`) | The present reading-aloud settings, the state of the conversion | The reading-aloud settings, the route | `settings_lock` of reading aloud | Lays only the fields sent over the present settings (AR-07) |
| RW-13 | Realtime recognition settings | The present settings | The settings, invalidating the session | `settings_lock` and the state lock of realtime recognition | |
| RW-14 | VRChat mute sync (`enable_mute_sync`, `disable_mute_sync`, `publish_osc_readiness`) | `VRC_MIC_MUTE_SYNC` | The same, the microphone's generation | The mute lock | |
| RW-15 | WebSocket and OBS settings and switches | Ports, host, switches | The same, the servers | Lock key `/lock/obs_websocket_lifecycle` | Kept among requests. Start-up is RV-14 |
| RW-16 | The conversation log's folder and switch | The folder, the switch | The same, the log file | `log` of the conversation log | |
| RW-17 | The chat reading switch | `ENABLE_OCR_CAPTURE` | The same, the worker | Lock key `/lock/set/ocr_capture` and `control` | |
| RW-18 | Saved phrases' audio (`set_saved_phrase_audio`) | `SAVED_PHRASES` | The same, the audio files | `Config::update` and `CHANGES` | |
| RW-19 | Checking the LM Studio or Ollama connection (`check_local_server`; `/run/lmstudio_connection`, `/run/ollama_connection`) | The saved URL | The session, the models, the status table | Lock key `/lock/credential/<server>`, shared with saving the URL and choosing a model | Was RV-01, fixed by #2021. The writers that are not requests are RV-03 and RV-15 |
| RW-20 | Choosing the LM Studio or Ollama model (`set_model`) | The copied session | The session, the choice | Lock key `/lock/credential/<server>` | Was RV-02, fixed by #2021. The pair with `ensure_translator` is RV-03 |

### Flows that do not keep the rules

The "Fix" column gives the state on 2026-12-10. A pull request named there was open on that day.

| ID | Flow | Interleaving | What happens | Confidence | Fix |
|---|---|---|---|---|---|
| RV-03 | The first check of a translation engine (`ensure_translator`, from a message's `attempt` and from `language_write` when an engine is chosen) | While it connects with the key or URL of that moment, a delete or change of the key, or `set_server_url`, comes in. The function takes no lock, and it also runs on the recorder's transcription thread and on `realtime-finals` | (1) It commits a session made with the deleted key and sets the status table back to true. Deleting a key does not drop the session, so the engine becomes selectable again, and choosing it sends translations with the deleted key. (2) For LM Studio and Ollama, a failed connection to the old URL removes the session `set_server_url` just put in. #2021 fixes neither, because a lock key does not order threads that are not requests | Medium. (2) was known (decision 1 of #2021); (1) was found in this inventory | (2): #2035, which carries out option (a) of decision 1 in #2021. The check asks the server apart from the connection and keeps its result under `credential_lock` only while the checked URL is still saved and no other connection came in. (1): not fixed. The check of a keyed engine (`check_engine`) also connects in the running session's slot, so the same fix needs a check with a candidate first (AR-03). Whether and how to fix it is open |
| RV-04 | The engine status tables (`SELECTABLE_TRANSLATION_ENGINE_STATUS`, `SELECTABLE_TRANSCRIPTION_ENGINE_STATUS`; `set_engine_status`, `mark_unavailable`, `commit_transcription_key`, `set_custom_whisper_key_and_url`, `ensure_transcription_engine`) | While a writer reads the whole table, changes one entry and writes it back, another writer changes another entry. Some writers hold `credential_lock` (saving and deleting keys) and some do not (`fall_back_to_local` on a message's thread, `check_local_server`, `ensure_translator`, `ensure_transcription_engine`) | Another engine's entry goes back to its old value. For example, the engine of a key just accepted goes back to false and cannot be selected until the key is saved again or the app restarts | Medium (the mechanism is certain, the overlap short) | Change one entry with `Config::update` (AR-04): #2039 |
| RV-05 | The Google Cloud and Papago keys (`/set/data/google_cloud_auth_key`, `/set/data/papago_auth_key` and their deletes) | They are not in the credential group of `canonical_lock_key`. Saving checks the key outside the lock and saves it under `credential_lock` without reading `AUTH_KEYS` again. A delete can run in between | A delete right after a save finishes first, and the save then commits, so the deleted key comes back | High (the mechanism). It happens when the key is deleted right after it is saved | Add `google_cloud` and `papago` to the group, as the spec promises (D1): #2038 |
| RV-06 | The first check of a speech recognition engine (`ensure_transcription_engine`, `apply_transcription_check`; from `/set/data/selected_transcription_engine`) | While it checks with the key of that moment, the engine's key is deleted or changed. The check takes no lock, and its lock key is a different one | After a delete, it writes the model list and the choice and sets the status table to true. The engine can be selected without a key, and turning on the switch fails. After a change, it overwrites the new key's list with the old key's | Medium | Take the form of AR-02 and read the key again under `credential_lock`: #2043 |
| RV-07 | Replacing languages to fit the speech recognition engine (`fallback_unsupported_transcription_languages`) | While it reads the two language tables, replaces languages and writes them with `set_many`, the user's change of a language (inside `language_lock`) comes in. The function does not take `language_lock` | A language the user chose goes back to the old value. The comment of `set_languages` covers only the other direction (the user's change does not erase the replacement) | Medium | Take `language_lock` (the order `Credentials` then `Language` is allowed) (D2): #2040 |
| RV-08 | Putting a downloaded model into the speech servers' settings (`apply_model_paths` in `downloads.rs`) | It reads `SPEECH_SERVER_SETTINGS`, compares it with `expected` and writes it back inside `apply_lock`. `/set/data/speech_server_settings` writes under the speech servers' `settings_lock`, so the two are not ordered | Speech server settings saved in between go back to the old values. `replace_model_file` does the same under `settings_lock`, but only tests call it | Medium | Read, compare and write under the speech servers' `settings_lock` (D4): #2041 |
| RV-09 | The table of downloaded translation models (`SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT`; `translation_model_downloaded`, `refresh_translation_weights`) | Applying a model download (which runs before it takes `apply_lock`) and adding or removing a translation catalog entry each read the table and write it back | A model just marked downloaded is marked not downloaded | Low to medium | `Config::update` (AR-04): #2039 |
| RV-10 | Starting and stopping the sending of usage data (`/set/enable/telemetry`, `/set/disable/telemetry`, `/set/data/telemetry_notice`, `start_telemetry` at start-up) | Each writes `ENABLE_TELEMETRY`, reads `telemetry_allowed()` and calls `init` or `shutdown`. The switch (`/lock/set/telemetry`), the answer to the notice (its own key) and start-up do not take one lock | If sending is turned off right after the notice is answered "send", `init(true)` can run after the stop, and sending starts. If it is the first start in that run, `app_started` is sent unless it was sent that day. Errors are sent too, until sending is turned off again. The setting stays "do not send". This concerns consent | Medium for the mechanism. It happens only when the two operations come almost at once | Not fixed. Do the setting's write, the reading of the permission and `init` or `shutdown` inside one lock (open) |
| RV-11 | Changing Talk AI's partner (`/set/data/talk_ai_provider`) | While it saves the partner, compares the old and new values and empties the voice, a save of the voice (`/set/data/talk_ai_voice`, another key) comes in | The voice just chosen is lost | Low | Save the partner and empty the voice inside the session's lock (`talk_ai`), which the voice's save takes: #2042 |
| RV-12 | Using a speech recognition catalog entry (`use_transcription_entry`) | After it commits the URL and the key, it reads the model list and writes the choice outside the lock | If another change of Custom Whisper comes in between, the entry's model is judged against another URL's list | Low | Choose the model under `credential_lock`, only while the URL and key it connected with are still saved: #2043 |
| RV-13 | Choosing a speech recognition model (`transcription_model`) | Between checking that the model is in the list and writing the choice, a writer outside the lock key (RV-06, RV-12, start-up) changes the list | A model that is not in the new list is saved | Low | Read the list and write the choice under `credential_lock`, which every writer of the list but start-up takes: #2043 |
| RV-14 | The start-up checks (`check_translation_engines` and `check_transcription_engines` in `init`, saving the status tables, `apply_checked`, `revalidate_selected_models`, `start_servers` of WebSocket and OBS) | None of them takes a lock. Meanwhile the requests that can run before start-up ends (the LM Studio and Ollama URLs, the OpenAI-compatible key and URL, the Google Cloud and Papago keys, the speech recognition keys, WebSocket and OBS) run | A key or URL saved during start-up is overwritten by start-up's result (checked with the value before it). The status tables are written whole, so an entry a save put in is lost too | Low (only when a setting is changed during start-up). AE-03 does not apply | Not fixed. Open: make the requests that can run during start-up wait until it ends, or merge start-up's results per engine |
| RV-15 | Reading the LM Studio or Ollama model list (`local_server_models`; `/get/data/selectable_lmstudio_model_list`, `/get/data/selectable_ollama_model_list`) | A read request, but it asks the copied session for its models and writes them to the recent list (`recent`, kept for 30 seconds). While it asks, `set_server_url` puts in a new session and list. The read ran under its own lock key | The old server's list stays as the new server's list for up to 30 seconds. A model choice in that time (`models_of` uses `recent`) refuses the new server's models | Low. Known (decision 1 of #2021) | Put the read in the same lock group (option (a) of decision 1 of #2021): #2035 |

The inventory found 15 rows. RV-01 and RV-02 (Issue #2020) were fixed by #2021 and moved to RW-19 and RW-20. RV-15 and part (2) of RV-03 were known from decision 1 of #2021. Part (1) of RV-03 and RV-04 to RV-14 (11 rows) were found in this inventory. On 2026-12-10, pull requests that fix RV-04 to RV-09, RV-11 to RV-13, RV-15 and part (2) of RV-03 were open. Part (1) of RV-03, RV-10 and RV-14 were not fixed.

### Flows handled as exceptions

| ID | Flow | Exception | Reason |
|---|---|---|---|
| RX-01 | The desktop caption settings and the flow display settings (`OVERLAY_DESKTOP_SETTINGS`, `OVERLAY_DESKTOP_PLACEMENT` and `IO_FLOW_OVERLAY_SETTINGS`, read and written with `store_object`) | AE-01 | Each is written only by its endpoint, and the comment in `routes.rs` says so. No other writer was found |
| RX-02 | Moving the hand reach position in `make_overlay`, moving `managed` in `Voice::new` | AE-03 | They run while the endpoints are made, before the dispatcher takes requests |
| RX-03 | The outputs of the realtime path (RR-09, RR-15) | AE-02 | The gap from comparing the generation to the effect is listed in [Risky orderings](realtime-path.md#risky-orderings). Accepted as this exception by option (a) of decision 5 in PR #2044 (2026-12-10) |
| RX-04 | The order that saves a translation API key first and replaces the connection after it (RW-03, RW-04 and the OpenAI-compatible case of RW-05) | AE-05 | Decision 2 of PR #2019 chose to keep it (option (b), 2026-12-10). Aligning it with the rule needs a way back to the previous connection when the write to the secret store fails |

### Flows of the realtime path

Some entries of "Risky orderings" in [Realtime path: states and ordering](realtime-path.md) have the read-decide-write shape. That page handles each of them, and they are not counted above.

| ID on that page | Shape | Rule on this page |
|---|---|---|
| RR-03 | After reading that the recorder runs and answering true, another thread stops it | Breaks AR-01 and AR-06 |
| RR-04 | The end of the run stops the recorder without the source's lock | Breaks AR-01 |
| RR-06 | The device list is read outside the locks, and the follow thread reads that there is no owner and returns | Breaks AR-01 |
| RR-09, RR-15 | After comparing the generation, the output goes out without a lock | The gap left by AE-02 (RX-03) |

## Example: PR #2019 and Issue #2020

These two led to AR-01, AR-03, AR-05 and AR-06 above, and to the exception AE-05.

Before PR #2019, `set_server_url` (saving the LM Studio or Ollama URL) checked the new URL in the slot of the running connection. When it did not answer, the saved URL stayed the old one, but the session was forgotten, the engine was made unusable and the model list and choice were emptied (against AR-03). PR #2019 checks the new URL with a separate candidate, and only when it lists at least one model does it change the session, the URL and the models together inside `credential_lock` (AR-02).

The first commit saved the URL before it replaced the connection. Saving the URL advances the generation of the translation history, so a translation accepted in between went to the old server. After CodeRabbit's finding, the connection was replaced first (AR-05). Saving a translation API key has the same gap of order, but it was decided to keep it as it is (option (b) of decision 2 in PR #2019, AE-05).

A race that PR #2019 did not fix remained. The check of the saved URL (`check_local_server`) rewrote the connection's slot without `credential_lock`, under a lock key apart from the save's. If the save put in a new connection while the check asked the old URL, the old URL's result removed or overwrote the new connection. After PR #2019, the save answered success without a connection in this race (against AR-06). This is Issue #2020. The fix chosen was to put saving the URL, checking the connection and choosing a model under `/lock/credential/<provider>` (option (a) of decision 1 in PR #2019, 2026-12-10). #2021 is that fix and was merged on 2026-12-10. It adds `lmstudio` and `ollama` to the credential group of `canonical_lock_key`, and puts saving the URL and checking the connection under the same key. It does not change the handlers.

The fix of Issue #2020 is a lock key, so it orders the requests but not the writers on threads that are not requests. Decision 1 of #2021 named the two paths left outside that lock: the reconnect of `ensure_translator` and the read of the model list (part (2) of RV-03, and RV-15). Both were then decided to be fixed in a separate pull request (option (a)), which is #2035. This inventory found that keyed engines have the same shape: `ensure_translator` commits the session of a deleted key again (part (1) of RV-03), and `ensure_transcription_engine` does the same for speech recognition (RV-06). To keep "every writer" of AR-01, committing a session also has to take `credential_lock` and read again the values the check used.

## Statements that disagree with the code

These statements in other documents and comments were found to disagree with the code while this page was written. This page does not change them. Each row names the pull request that fixes it, open on 2026-12-10.

| ID | Statement | Code | Fix |
|---|---|---|---|
| D1 | [Concurrency and locks](ipc-protocol.md#concurrency-and-locks) and [Changing API keys](cross-cutting.md#changing-api-keys) say that, for translation and speech recognition engines with API keys, changing and deleting a key of the same service and choosing a model run in the order they came under one lock | Saving and deleting the Google Cloud and Papago keys are not in the group of `canonical_lock_key` and run under each endpoint's own key (RV-05) | #2038 |
| D2 | "Shared state" in [Realtime path: states and ordering](realtime-path.md) gives the setters inside `language_lock` and `fall_back_to_local` as the writers of the language and engine settings | `fallback_unsupported_transcription_languages` writes languages without `language_lock` (RV-07). The comment of `set_languages` in `languages.rs` accepts this | #2040 |
| D3 | The comments of `Level::Credentials` in `lock_order.rs` and of `Core::credential_lock` say that a key, its URL and its models change together under this lock | The LM Studio and Ollama check and model choice, the read of the model list, `ensure_translator` and `ensure_transcription_engine` change sessions, models and the status tables without this lock (RV-03, RV-06, RV-15). #2021 orders the requests among them by a lock key but does not make them take this lock | In part: #2043 (`ensure_transcription_engine`) and #2035 (the LM Studio and Ollama checks). Open: `ensure_translator` of keyed engines (RV-03), and the LM Studio and Ollama model choice and model list read, which take turns by lock key only |
| D4 | The comment of `replace_model_file` in `speech.rs` says it is the function that puts a downloaded model into the settings (`applyModelDownload`) | Applying a model download (`apply_model_paths` in `downloads.rs`) does not call it, and does the same under another lock (RV-08) | #2041 |

## Updating this page

- When you add a read-decide-write flow, put it in the inventory. If it keeps the rules, give the lock it uses. If it is an exception, give the exception's ID and the reason.
- When you add a writer of a value, look again at the rows of the flows that decide from that value. With more writers, a flow that a lock key was enough for (such as AE-01 or RW-04) may no longer be kept.
- A change that fixes an RV row moves the row to "Flows that keep the rules" and gives the change's number. When the fix was opened before its row was on this page, move the row once the fix is merged.
- Remove a row of disagreeing statements when the document or the code is fixed.

---

# 読み→判断→書き込みの原子性（日本語版）

このページは、保存された値や動いている状態を読み、それをもとに判断し、設定や状態を書き換える流れ（以下「読み→判断→書き込み」）が守る決まりを定める。あわせて、2026-12-10の`main`のコード（コミット`09c398052`）でこの形をしている流れを棚卸しし、それぞれが決まりを満たすかを記録する。

要求の順序とロックキーは[並行性とロック](ipc-protocol.md#並行性とロック)、中核のロックを取る順番は`native/core/src/controller/lock_order.rs`、リアルタイム経路の世代と順序は[リアルタイム経路の状態と順序](realtime-path.md#リアルタイム経路の状態と順序日本語版)、利用者に約束する保存の振る舞いは[設定の保存](cross-cutting.md#設定の保存)と[APIキーの変更](cross-cutting.md#apiキーの変更)にある。このページはそれらを繰り返さない。新しい流れを書くときにどのロックの中で何をするか、今の流れのどこが決まりを満たしていないかを書く。

コードはファイル名と関数名で示し、行番号は書かない。このページとコードが食い違うときは、コードが正しい。

## 対象になる流れ

次の3つを順にする流れを対象にする。

1. 読む：保存された設定、動いている状態（接続、セッション、スイッチ、サーバー）、外のサービスの答えのどれかを読む。
2. 判断する：受け付けるか拒むか、何を書くか、何かを始めるか止めるかを、読んだ値から決める。
3. 書き込む：設定か動いている状態を書き換える。送信の開始、マイクを開く、サーバーの起動など、外に向けた動作も含める。

1で読んだ値を、3より前にほかの書き手が変えると、この流れは壊れる。壊れ方は3つある。

| 壊れ方 | 起きること | 例 |
|---|---|---|
| 古い判断での上書き | 古い値から作った値を書き戻し、その間のほかの書き込みを消す | 状態の表の書き戻し（RV-04） |
| 古い結果の反映 | 古い値について確かめた結果を、値が変わったあとで反映する | Issue #2020（RV-01） |
| 答えと状態の食い違い | 確定した状態がほかの書き手に消されたあとで、成功と答える | PR #2019へのCodeRabbitの所見 |

次の流れは対象にしない。

- 何も読まずに1つの値を書く流れ。値の検査だけで決まる書き込みは、`Config`が内部のロックの中で検査と保存をまとめてし、途中にほかの書き込みは入らない（`Config::set`）。
- 表示のために読むだけの流れ。ただし、組で使う値を読むときは、それらを書く側と同じロックの中で読む（`Snapshot::capture`は`language_lock`の中で言語とエンジンを読む）。

## 決まり

### AR-01：判断の根拠と書き込みを1つのロックの中に置く

判断に使う値を、書き込みと同じロックの中で読む（あるいは読み直す）。そのロックは、判断に使う値と書き込む値のすべての書き手が取るものにする。

「すべての書き手」には要求のハンドラーだけでなく、要求でないスレッドも入る。メッセージの処理（録音の文字起こしのスレッド、`realtime-finals`、ディスパッチャーのワーカー）、オーバーレイのスレッド、起動の処理、裏での確かめ、失敗の処理、終了の処理である。書き手の1つでもロックを取らなければ、ほかの書き手がロックを取っても流れは守られない。Issue #2020の競合は、URLの保存（`credential_lock`を取る）と接続の確認（取らなかった）の組み合わせから生じた（コードを読んで見つけたもので、再現はしていない）。

### AR-02：遅い確かめはロックの外で、確定はロックの中で

ネットワークの問い合わせ、モデルの読み込み、ファイルの走査のような待ちのある処理の間は、中核のロックを持たない。待ちのある判断は次の順にする。

1. ロックを取り、判断の根拠（キー、URL、選んだモデルなど）を控えて、ロックを放す。
2. ロックの外で、動いている状態とは別の候補（新しいセッションやクライアント）で確かめる（AR-03）。
3. もう一度ロックを取り、控えた根拠と今の値を比べる。違っていれば反映せずに拒み、保存されている値を答える。
4. 同じロックの中で確定する。

上の日付のコードでは、`set_registry_key`、`set_compatible_key`、`set_compatible_key_and_url`、`set_custom_whisper_key_and_url`がこの形をとる（`native/core/src/controller/translation.rs`、`transcription.rs`）。`set_papago_key`も同じ手順をとるが、その日付では要求がキーの削除と同じ要求のロックに入っておらず、手順の間に削除が動けたので、RV-05に挙げている。

### AR-03：確かめは動いている状態を書き換えない

新しい値を確かめるときは、別の候補で確かめる。確かめの途中や失敗で、動いている接続、セッション、モデルの一覧、選択を消したり入れ替えたりしない。

PR #2019の前の`set_server_url`は、新しいURLを動いている接続の枠で確かめていた。そのため、答えのないURLを試すだけで、動いている接続を切っていた。

### AR-04：1つの設定の読み書きは、`Config`の中でまとめる

判断に使う値が書き込む設定そのものだけなら、`Config`の内部のロックの中で読み書きする関数を使う。

- `Config::set_from`、`Config::update`、`write_json_from`：今の値から新しい値を作る関数を渡す。
- `Config::set_many`：複数の設定を、すべて検査を通ったときだけまとめて保存する。
- 設定の検査（`schema.rs`の`Check`）の中で今の値（`ctx`）と合わせる：要求が一部の項目だけを送る設定（`SAVED_PHRASES`、`ROUTE_SWITCHES`、`EXPERIMENTAL_FEATURES`など）がこの形をとる。

ほかのスレッドも書く設定を、`read`で読んで手元で変え、`write`や`store_json`で書き戻さない。エンジンごとの項目を1つの表に持つ設定（`SELECTABLE_TRANSLATION_ENGINE_STATUS`など）が典型である。

### AR-05：確定の中では、合図になる値を最後に書く

確定の中で、ほかの流れが「変わった」と読む値（世代や番号を進める値）は、その値が前提にするものを入れたあとに書く。

PR #2019では、LM StudioとOllamaのURLの保存が翻訳の履歴の世代を進める（`TRANSLATION_HISTORY_SETTINGS`）。そのため、接続を先に入れ替え、URLをあとで保存する。逆の順番だと、その間に受け付けた翻訳が古いサーバーへ送られ、答えが新しい世代の履歴に残る。

翻訳のAPIキーの保存は逆の順番（キーを先に保存し、そのあとで接続を入れ替える）で、`AUTH_KEYS`も履歴の世代を進める。この順番はそのままにすると決まっている（PR #2019の判断2の（b））。送り先は同じサービスで、ずれるのは、接続を入れ替える間に受け付けた翻訳の履歴だけだからである。その件数をコードは制限していない。この流れはAE-05として扱う。

### AR-06：答えと知らせは、確定した中身から作る

要求の答えと画面への知らせは、その流れがロックの中で確定した値から作る。ロックを放したあとに読んだ状態をもとに、成功と答えない。

PR #2019へのCodeRabbitの所見は、`set_server_url`が新しい接続を入れたあと、モデルを知らせる前に、古いURLの確認が失敗して接続を消すと、保存を成功と答えるのに接続がない、というものだった。この食い違いは、接続の確認が同じロックを取るようにすれば（AR-01）なくなる。

### AR-07：画面からの書き込みは、差分か期待する値を送る

画面が前に読んだ値をもとに全体を作って送る要求は、プロセスをまたいだ読み→判断→書き込みである。いくつかの場所から変わる値は、次のどちらかで送る。

- 変えた項目だけを送り、中核がロックの中で今の値と合わせる（`/set/data/voice_settings`、`SAVED_PHRASES`、`ROUTE_SWITCHES`）。
- 画面が前提にした値（`expected`）を添え、中核が今の値と違えば`settings_changed`で拒む（モデルの取得の適用）。

既存の要求のうち、全体を送るもの（`/set/data/speech_server_settings`など）を変えるかは、このページでは決めない（未決）。

## ロックの単位の決め方

次の順に決める。

1. 判断の根拠（読む値）と、結果（書く値、外に向けた動作）を書き出す。
2. それぞれの書き手をすべて挙げる。要求のハンドラー、要求でないスレッド、起動と終了の処理を含める。
3. 書き手のすべてが取るロックのうち、いちばん狭いものを選ぶ。今あるロックは下の表のとおりである。
4. 書き手がすべて要求なら、同じロックキーにまとめれば足りる。そのときは、書き手の横のコメントにそう書く（`routes.rs`のデスクトップ字幕の設定のコメントがこの形である）。
5. 書き手に要求でないものがあれば、中核のロックか部品のロックを使う。ロックキーは要求どうしの順番しか決めない。
6. 中核に新しいロックを足すときは、`lock_order.rs`の`Level`に位置を足す。なるべく今あるロックを使う。

| 層 | 例 | 守るもの | 足りないところ |
|---|---|---|---|
| 要求のロックキー（`dispatch.rs`の`canonical_lock_key`） | `/lock/credential/<provider>`、`/lock/obs_websocket_lifecycle`、`/lock/set/<name>`、エンドポイントそのもの | 同じキーの要求を、届いた順に1つずつ動かす | ほかのキーの要求、要求でないスレッド、起動中の処理 |
| 中核の順序付きロック（`OrderedMutex`） | `credential_lock`、`language_lock`、`vr_window_lock`、`talk_ai` | どのスレッドからの書き込みも並べる | 持ったまま待てない（AR-02） |
| 部品のロック | 読み上げの`settings_lock`、音声認識サーバーの`settings_lock`、リアルタイムの音声認識の`settings_lock`と状態、ミュートのロック、会話ログの`log`、チャット読み取りの`control`、モデルの取得の`apply_lock` | その部品の状態と設定 | 部品の外の書き手 |
| 設定のロック（`Config`の内部） | `set_from`、`update`、`write_json_from`、`set_many`、検査の中での合わせ | 1つの設定の読み書き（`set_many`は複数） | 設定の外の状態（セッション、接続） |

ロックキーにまとめると、遅い要求のうしろで同じキーの要求が待つ。待ちが約20秒を超えた要求は、動かずに423を返す（[並行性とロック](ipc-protocol.md#並行性とロック)）。待ちのある要求を同じキーにまとめるときは、この待ちも考える。

## 例外

次の条件のどれかを満たす流れは、AR-01を満たさなくてよい（AE-05だけはAR-05の順番の例外である）。例外にする流れは、このページの棚卸しの表にIDと理由を載せ、コードのその場所に例外のIDをコメントで書く。

「重なる幅が短い」「利用者が2つを同時にすることはまずない」だけでは、例外にしない。Issue #2020の競合も、重なる幅は短い。

| ID | 条件 | 例 |
|---|---|---|
| AE-01 | 書き手が1つだけである。1つのエンドポイント（その要求はロックキーで1つずつ動く）か、その値を持つ1つのスレッドだけが書く。書き手の横のコメントにそう書いてある | デスクトップ字幕の設定（`routes.rs`の`store_object`の呼び出し） |
| AE-02 | ロックを持ち続けられない経路で、始めに読んだ世代や番号を、それぞれの効果の前に比べ、古ければ捨てる。比べてから効果までに残る幅を、[リアルタイム経路の状態と順序](realtime-path.md#リアルタイム経路の状態と順序日本語版)の表（RO、RR）に、起きることと一緒に載せている | リアルタイム経路の出力（RR-09、RR-15） |
| AE-03 | 起動の処理の中で、同じ値を書く要求もスレッドもまだ動けないうちに書く。同じ値を書く要求が開始前にも動ける（`OPEN`）なら、この例外にならない | `make_overlay`の手の届く位置への移し替え、`Voice::new`の`managed`の移し替え |
| AE-04 | 表示に使う導かれた値で、次の確かめで正しい値に戻る。何がいつ戻すかをコードに書いてある。ただし、古い値の間に次のどれかが起きるなら、この例外にならない：データを外へ送る、送信を始める、消したキーや秘密を戻す、利用者が保存した選択を変える、マイクを開く、モデルを取る、音声の経路を変える、ない状態について成功と答える | なし（今は使っていない）。PR #2044の判断4の（a）で認められた（2026-12-10） |
| AE-05 | AR-05の順番だけを満たさない。合図の値の前後で送り先が変わらず、古い側で受け付けた処理の結果がずれて残るだけである。そろえる手間とずれの大きさを比べて、そのままにすると判断の記録で決まっている | 翻訳のAPIキーの保存（RW-03、RW-04、RW-05のOpenAI互換。PR #2019の判断2の（b））。音声認識のキー（`TRANSCRIPTION_AUTH_KEYS`）は世代を進めないので当たらない |

## 棚卸し

`main`のコミット`09c398052`のコードを読んで作った。どの競合も再現していない。調べ方は次のとおりである。

- `native/core/src`の関数のうち、設定を読んで書くものを機械的に洗い出した（66件）。
- 資格情報、接続、セッション、モデルの一覧、エンジンの状態の表は、書き手を1つずつ追った。
- 中核のロック（`credential_lock`、`language_lock`、`vr_window_lock`）を取る場所は、すべて読んだ。部品のロックは、設定を書く場所だけを読んだ。`talk_ai`のロックとおしゃべりAIのセッションの中は読んでいない。
- リアルタイム経路の動いている状態（スイッチ、録音、セッション、マイク）は、[リアルタイム経路の状態と順序](realtime-path.md#リアルタイム経路の状態と順序日本語版)に任せた。この表の数には入れていない（下の[リアルタイム経路の流れ](#リアルタイム経路の流れ)）。

「確からしさ」は、コードを読んでその割り込みが起きうると言える確かさで、使っていて起きる頻度ではない。

### 決まりを満たす流れ

| ID | 流れ | 判断の根拠 | 書くもの | ロック | 備考 |
|---|---|---|---|---|---|
| RW-01 | 設定1つの保存と部分更新 | 書く設定そのもの | その設定 | `Config`の内部（AR-04） | 部分更新は検査の中で合わせる（`SAVED_PHRASES`、`ROUTE_SWITCHES`、`EXPERIMENTAL_FEATURES`） |
| RW-02 | `config.json`への書き出し | 保存する値すべて | ファイル | 保存のロックとOSのファイルロック | [中核での保存](cross-cutting.md#中核での保存) |
| RW-03 | 翻訳のAPIキーの保存（`set_registry_key`、`set_compatible_key`） | 選んだモデル、URL | `AUTH_KEYS`、セッション、モデルの一覧 | `credential_lock`で読み直す（AR-02） | `Config::update_key`は読みと書きを別々にするので、呼び出し側が`credential_lock`を持つことに頼る（10か所の呼び出しはすべて持っている）。キーを先に保存する順番はAE-05。`set_papago_key`も同じ形だが、上の日付ではRV-05である |
| RW-04 | DeepLのキーの保存（`set_deepl_key`） | なし（外のサービスの答え） | `AUTH_KEYS`、セッション | ロックキー`/lock/credential/deepl`と`credential_lock` | 保存、削除が同じキーで届いた順に動く。キーを先に保存する順番はAE-05 |
| RW-05 | URLとキーの組の保存（`set_compatible_key_and_url`、`set_custom_whisper_key_and_url`） | URL、キー、選んだモデル | URL、キー、セッション、モデル | `credential_lock`で控えて読み直す（AR-02） | OpenAI互換でキーを先に保存する順番はAE-05 |
| RW-06 | URLだけの変更（`set_endpoint_url`）、PapagoのClient ID（`set_papago_client_id`） | 今のURL、キーの有無 | URL、Client ID | `credential_lock` | |
| RW-07 | キーの削除（`delete_translation_key`、`delete_transcription_key`） | なし | キー、モデル、状態の表 | `credential_lock` | 中で書く状態の表はRV-04 |
| RW-08 | 音声認識のキーの保存（`set_transcription_key`） | 選んだモデル、Custom WhisperのURL | キー、モデル、選択 | ロックキー`/lock/credential/<service>`と`credential_lock` | 選択をロックの外で読むが、同じキーの要求とは並ばない。キーの外の書き手はRV-06、RV-12 |
| RW-09 | LM StudioとOllamaのURLの保存（`set_server_url`） | 候補のサーバーの答え | セッション、URL、モデル | `credential_lock`（AR-02、AR-03、AR-05） | 流れそのものは満たす。同じセッションのほかの要求の書き手は、#2021から同じロックキーで並ぶ（RW-19、RW-20）。要求でない書き手はRV-03とRV-15 |
| RW-10 | 言語、タブ、エンジンの選択、入れ替え、エンジンの追従（`set_languages`、`set_engines`、`set_tab`、`swap_languages`、`update_translation_engine_and_list`、`fall_back_to_local`） | 言語、タブ、エンジン | 同じ | `language_lock` | `set_languages`は保存時の値から作る（`write_json_from`）。ロックの外の書き手はRV-07 |
| RW-11 | VRの窓の設定（`set_log_settings`、`set_vr_panel_opacity`、`set_vr_launcher_hand`、`reset_vr_launcher`、オーバーレイのスレッドの`on_overlay_position`） | 保存された窓の設定 | 同じ | `vr_window_lock` | 画面の要求とオーバーレイのスレッドが同じロックを取る |
| RW-12 | 読み上げと出力の設定（`/set/data/voice_settings`、`apply_rvc_download`） | 今の読み上げの設定、変換の状態 | 読み上げの設定、経路 | 読み上げの`settings_lock` | 送った項目だけを今の設定に重ねる（AR-07） |
| RW-13 | リアルタイムの音声認識の設定 | 今の設定 | 設定、セッションの無効化 | リアルタイムの`settings_lock`と状態のロック | |
| RW-14 | VRChatのミュートの同期（`enable_mute_sync`、`disable_mute_sync`、`publish_osc_readiness`） | `VRC_MIC_MUTE_SYNC` | 同じ、マイクの世代 | ミュートのロック | |
| RW-15 | WebSocketとOBSの設定とスイッチ | ポート、ホスト、スイッチ | 同じ、サーバー | ロックキー`/lock/obs_websocket_lifecycle` | 要求どうしは満たす。起動の処理はRV-14 |
| RW-16 | 会話ログの保存先とスイッチ | 保存先、スイッチ | 同じ、ログのファイル | 会話ログの`log` | |
| RW-17 | チャット読み取りのスイッチ | `ENABLE_OCR_CAPTURE` | 同じ、ワーカー | ロックキー`/lock/set/ocr_capture`と`control` | |
| RW-18 | 定型文の音声（`set_saved_phrase_audio`） | `SAVED_PHRASES` | 同じ、音声のファイル | `Config::update`と`CHANGES` | |
| RW-19 | LM StudioとOllamaの接続の確認（`check_local_server`。`/run/lmstudio_connection`、`/run/ollama_connection`） | 保存されたURL | セッション、モデル、状態の表 | ロックキー`/lock/credential/<server>`（URLの保存、モデルの選択と同じ） | 元はRV-01。#2021で直った。要求でない書き手はRV-03とRV-15 |
| RW-20 | LM StudioとOllamaのモデルの選択（`set_model`） | 写したセッション | セッション、選択 | ロックキー`/lock/credential/<server>` | 元はRV-02。#2021で直った。`ensure_translator`との組はRV-03 |

### 決まりを満たさない流れ

「直し」の列は2026-12-10の状態である。そこに挙げたPRは、その日に開いていた。

| ID | 流れ | 割り込み | 起きること | 確からしさ | 直し |
|---|---|---|---|---|---|
| RV-03 | 翻訳エンジンの初回の確かめ（`ensure_translator`。メッセージの`attempt`と、エンジンを選んだときの`language_write`から） | その時点のキーやURLで接続している間に、キーの削除か変更、`set_server_url`が入る。この関数はロックを取らず、録音の文字起こしのスレッドや`realtime-finals`でも動く | （1）消したキーで作ったセッションを確定し、状態の表をtrueに戻す。キーの削除はセッションを捨てないので、そのエンジンはまた選べるようになり、選ぶと消したキーで翻訳を送る。（2）LM StudioとOllamaでは、古いURLへの接続の失敗で、`set_server_url`が入れたばかりのセッションを消す。#2021はどちらも直さない（ロックキーは要求でないスレッドを並べない） | 中。（2）は既知（#2021の判断1）、（1）はこの棚卸しで見つけた | （2）：#2035。#2021の判断1の（a）の実施で、確かめは接続とは別にサーバーへ尋ね、確かめたURLがまだ保存されていて、その間にほかの接続が入っていないときだけ、`credential_lock`の中で結果を反映する。（1）：直していない。キーのあるエンジンの確かめ（`check_engine`）も動いているセッションの枠で接続するので、同じ直しには、先に別の候補で確かめる形が要る（AR-03）。直すか、どう直すかは未決 |
| RV-04 | エンジンの使える・使えないの表（`SELECTABLE_TRANSLATION_ENGINE_STATUS`、`SELECTABLE_TRANSCRIPTION_ENGINE_STATUS`。`set_engine_status`、`mark_unavailable`、`commit_transcription_key`、`set_custom_whisper_key_and_url`、`ensure_transcription_engine`） | 表全体を読み、1項目を変えて書き戻す間に、ほかの書き手が別の項目を変える。書き手には`credential_lock`を持つもの（キーの保存と削除）と持たないもの（メッセージのスレッドの`fall_back_to_local`、`check_local_server`、`ensure_translator`、`ensure_transcription_engine`）がある | ほかのエンジンの項目が前の値に戻る。たとえば、受け付けたばかりのキーのエンジンがfalseに戻り、キーを保存し直すか再起動するまで選べなくなる | 中（仕組みは確か、重なる幅は短い） | `Config::update`で1項目だけを変える（AR-04）：#2039 |
| RV-05 | Google CloudとPapagoのキー（`/set/data/google_cloud_auth_key`、`/set/data/papago_auth_key`、それぞれの削除） | `canonical_lock_key`の資格情報のまとまりに入っていない。保存はロックの外でキーを確かめ、`credential_lock`の中で`AUTH_KEYS`を読み直さずに保存する。その間に削除が動ける | 保存の直後に削除すると、削除のあとで保存が確定し、消したキーが戻る | 高（仕組み）。起きるのは保存の直後に削除したとき | まとまりに`google_cloud`と`papago`を足す（仕様の約束どおりにする。食い違いD1）：#2038 |
| RV-06 | 音声認識エンジンの初回の確かめ（`ensure_transcription_engine`、`apply_transcription_check`。`/set/data/selected_transcription_engine`から） | その時点のキーで確かめている間に、そのエンジンのキーの削除か変更が入る。確かめはロックを取らず、ロックキーも別 | 削除のあとで、モデルの一覧と選択を書き、状態の表をtrueにする。キーがないのに選べ、スイッチを入れると失敗する。変更のあとなら、古いキーの一覧で上書きする | 中 | AR-02の形にし、`credential_lock`の中で読み直す：#2043 |
| RV-07 | 音声認識エンジンに合わせた言語の置き換え（`fallback_unsupported_transcription_languages`） | 2つの言語の表を読み、置き換えて`set_many`で書く間に、利用者の言語の変更（`language_lock`の中）が入る。この関数は`language_lock`を取らない | 利用者が選んだ言語が、前の値に戻る。`set_languages`のコメントが書くのは逆向き（置き換えを利用者の変更が消さない）だけ | 中 | `language_lock`を取る（`Credentials`→`Language`の順は許されている。食い違いD2）：#2040 |
| RV-08 | 取得したモデルを音声認識サーバーの設定に入れる（`downloads.rs`の`apply_model_paths`） | `SPEECH_SERVER_SETTINGS`を読んで`expected`と比べ、書き戻すまでを`apply_lock`の中でする。`/set/data/speech_server_settings`は音声認識サーバーの`settings_lock`の中で書くので、並ばない | その間に保存された音声認識サーバーの設定が、前の値に戻る。同じことを`settings_lock`の中でする`replace_model_file`はあるが、試験からしか呼ばれていない | 中 | 読み、比べ、書き込みを音声認識サーバーの`settings_lock`の中でする（食い違いD4）：#2041 |
| RV-09 | 翻訳モデルの「取得済み」の表（`SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT`。`translation_model_downloaded`、`refresh_translation_weights`） | モデルの取得の適用（`apply_lock`を取る前に動く）と、翻訳のカタログの追加・削除が、表を読んで書き戻す | 取得済みにしたばかりのモデルが、取得していないことになる | 低〜中 | `Config::update`（AR-04）：#2039 |
| RV-10 | 使用状況のデータの送信の開始と停止（`/set/enable/telemetry`、`/set/disable/telemetry`、`/set/data/telemetry_notice`、起動の`start_telemetry`） | どれも`ENABLE_TELEMETRY`を書き、`telemetry_allowed()`を読んで`init`か`shutdown`を呼ぶ。スイッチ（`/lock/set/telemetry`）と案内への答え（別のキー）と起動の処理は、同じロックを取らない | 案内に「送る」と答えた直後に送信を切ると、切ったあとで`init(true)`が動き、送信が始まることがある。その起動で初めての開始なら、その日まだ送っていなければ`app_started`を送る。送信を切り直すまで、エラーも送る。設定は「送らない」のままである。同意にかかわる | 仕組みは中。起きるのは2つの操作がほぼ同時のときだけ | 直していない。設定の書き込み、許可の読み、`init`と`shutdown`を1つのロックの中でする（未決） |
| RV-11 | おしゃべりAIの相手の変更（`/set/data/talk_ai_provider`） | 相手を保存し、前後の値を比べて声を空にする間に、声の保存（`/set/data/talk_ai_voice`、別のキー）が入る | 選んだばかりの声が消える | 低 | 声の保存が取るセッションのロック（`talk_ai`）の中で、相手の保存と声を空にすることをする：#2042 |
| RV-12 | 文字起こしのカタログの項目を使う（`use_transcription_entry`） | URLとキーを確定したあと、ロックの外でモデルの一覧を読み、選択を書く | ほかのCustom Whisperの変更が間に入ると、項目のモデルを別のURLの一覧で判断する | 低 | 接続に使ったURLとキーがまだ保存されているときだけ、`credential_lock`の中でモデルを選ぶ：#2043 |
| RV-13 | 音声認識のモデルの選択（`transcription_model`） | 一覧にあるかを確かめてから選択を書く間に、ロックキーの外の書き手（RV-06、RV-12、起動）が一覧を変える | 新しい一覧にないモデルを保存する | 低 | 一覧の読みと選択の書き込みを、起動のほかは一覧の書き手がすべて取る`credential_lock`の中でする：#2043 |
| RV-14 | 起動の確かめ（`init`の`check_translation_engines`、`check_transcription_engines`、状態の表の保存、`apply_checked`、`revalidate_selected_models`、WebSocketとOBSの`start_servers`） | どれもロックを取らない。その間も開始前に動ける要求（LM StudioとOllamaのURL、OpenAI互換のキーとURL、Google CloudとPapagoのキー、音声認識のキー、WebSocketとOBS）は動く | 起動中に保存したキーやURLを、起動の結果（その前の値で確かめたもの）が上書きする。状態の表は全体を書くので、保存で入れた項目も消える | 低（起動中に設定を変えたときだけ）。AE-03の条件を満たさない | 直していない。未決（起動中に動ける要求を起動のあとまで待たせるか、起動の結果をエンジンごとに合わせるか） |
| RV-15 | LM StudioとOllamaのモデルの一覧の読み取り（`local_server_models`。`/get/data/selectable_lmstudio_model_list`、`/get/data/selectable_ollama_model_list`） | 読み取りの要求だが、写したセッションにモデルを尋ね、最近の一覧（`recent`、30秒保つ）に書く。尋ねている間に`set_server_url`が新しいセッションと一覧を入れる。読み取りは自分のロックキーで動いていた | 古いサーバーの一覧が、新しいサーバーの一覧として最大30秒残る。その間のモデルの選択（`models_of`は`recent`を使う）が、新しいサーバーのモデルを拒む | 低。既知（#2021の判断1） | 読み取りを同じロックの組に足す（#2021の判断1の（a））：#2035 |

棚卸しで見つけたのは15件である。RV-01とRV-02（Issue #2020）は#2021で直り、RW-19とRW-20に移した。RV-15とRV-03の（2）は#2021の判断1で分かっていた。RV-03の（1）とRV-04〜RV-14の11件は、この棚卸しで見つけたものである。2026-12-10の時点で、RV-04〜RV-09、RV-11〜RV-13、RV-15、RV-03の（2）を直すPRが開いている。RV-03の（1）、RV-10、RV-14は直していない。

### 例外として扱う流れ

| ID | 流れ | 例外 | 理由 |
|---|---|---|---|
| RX-01 | デスクトップの字幕の設定と流れの表示の設定（`OVERLAY_DESKTOP_SETTINGS`、`OVERLAY_DESKTOP_PLACEMENT`、`IO_FLOW_OVERLAY_SETTINGS`を`store_object`で読んで書く） | AE-01 | 書き手はそれぞれのエンドポイントだけで、`routes.rs`のコメントがそう書く。ほかの書き手がないことを確かめた |
| RX-02 | `make_overlay`の手の届く位置への移し替え、`Voice::new`の`managed`の移し替え | AE-03 | エンドポイントを作るときに動き、ディスパッチャーはまだ要求を受けない |
| RX-03 | リアルタイム経路の出力（RR-09、RR-15） | AE-02 | 世代の比べから効果までの幅を[危うい順序](realtime-path.md#危うい順序)に載せている。PR #2044の判断5の（a）で、この例外として認められた（2026-12-10） |
| RX-04 | 翻訳のAPIキーを先に保存し、そのあとで接続を入れ替える順番（RW-03、RW-04、RW-05のOpenAI互換） | AE-05 | PR #2019の判断2で、そのままにすると決まった（（b）、2026-12-10）。決まりの順番にそろえるには、秘密の保管場所への書き込みが失敗したときに前の接続へ戻す処理が要る |

### リアルタイム経路の流れ

[リアルタイム経路の状態と順序](realtime-path.md#リアルタイム経路の状態と順序日本語版)の「危うい順序」には、読み→判断→書き込みの形のものがある。それぞれの扱いはそのページに任せ、上の数には入れない。

| そのページのID | 形 | このページの決まり |
|---|---|---|
| RR-03 | 録音が動いていると読んでtrueと答えたあと、別のスレッドがそれを止める | AR-01、AR-06に反する |
| RR-04 | 終了の処理が入力元のロックを取らずに録音を止める | AR-01に反する |
| RR-06 | ロックの外でデバイスの一覧を読み、追従のスレッドは持ち主がないと読んで戻る | AR-01に反する |
| RR-09、RR-15 | 世代を比べたあと、ロックなしで出力する | AE-02の残る幅（RX-03） |

## 実例：PR #2019とIssue #2020

この2つは、上の決まりのうちAR-01、AR-03、AR-05、AR-06と、例外のAE-05のもとになった。

PR #2019の前の`set_server_url`（LM StudioとOllamaのURLの保存）は、新しいURLを動いている接続の枠で確かめていた。答えがなければ、保存されたURLは前のままなのに、セッションを忘れ、エンジンを使えない状態にし、モデルの一覧と選択を空にしていた（AR-03に反する）。PR #2019は、新しいURLを別の候補で確かめ、モデルを1つ以上返したときだけ、`credential_lock`の中でセッション、URL、モデルを一緒に変えるようにした（AR-02）。

最初のコミットは、URLを保存してから接続を入れ替えていた。URLの保存は翻訳の履歴の世代を進めるので、その間に受け付けた翻訳が古いサーバーへ送られる。CodeRabbitの所見を受けて、接続を先に入れ替えた（AR-05）。同じ順番の隙間は翻訳のAPIキーの保存にもあるが、そろえずにそのままにすると決まった（PR #2019の判断2の（b）。AE-05）。

PR #2019では直さなかった競合が残った。保存されたURLの確認（`check_local_server`）は`credential_lock`を取らずに接続の枠を書き換え、ロックキーも保存とは別だった。確認が古いURLを問い合わせている間に保存が新しい接続を入れると、古いURLの確認の結果が新しい接続を消すか、上書きする。PR #2019のあとは、この競合のときに保存が成功と答えるのに接続がない（AR-06に反する）。これがIssue #2020で、直し方はURLの保存、接続の確認、モデルの選択を`/lock/credential/<provider>`にまとめると決まった（PR #2019の判断1の（a）、2026-12-10）。#2021がこの直しで、2026-12-10にマージされた。`canonical_lock_key`の資格情報のまとまりに`lmstudio`と`ollama`を足し、URLの保存と接続の確認も同じキーにする。ハンドラーは変えていない。

Issue #2020の直し方はロックキーなので、要求どうしは並ぶが、要求でないスレッドの書き手は並ばない。#2021は判断1で、このロックの外に残る2つの経路（`ensure_translator`の接続し直しと、モデルの一覧の読み取り）を挙げた（RV-03の（2）、RV-15）。どちらも別のPRで直すと決まり（（a））、#2035がその直しである。この棚卸しでは、同じ形がキーのあるエンジンにもあることが分かった。`ensure_translator`は消したキーのセッションを確定し直し（RV-03の（1））、`ensure_transcription_engine`は音声認識で同じことをする（RV-06）。AR-01の「すべての書き手」を満たすには、セッションの確定にも`credential_lock`を取らせ、確かめに使った値を読み直す必要がある。

## コードと食い違う記述

このページを書く中で見つけた、ほかの文書やコメントとコードの食い違いである。このページでは直していない。それぞれを直すPR（2026-12-10に開いていたもの）を挙げる。

| ID | 記述 | コード | 直し |
|---|---|---|---|
| D1 | [並行性とロック](ipc-protocol.md#並行性とロック)と[APIキーの変更](cross-cutting.md#apiキーの変更)は、APIキーのある翻訳と音声認識のエンジンについて、同じサービスのキーの変更、削除、モデルの選択を同じロックで届いた順に動かすと書く | Google CloudとPapagoのキーの保存と削除は`canonical_lock_key`のまとまりに入っておらず、それぞれのエンドポイントのキーで動く（RV-05） | #2038 |
| D2 | [リアルタイム経路の状態と順序](realtime-path.md#リアルタイム経路の状態と順序日本語版)の「共有する状態」は、言語とエンジンの設定の書き手を、`language_lock`の中の設定の関数と`fall_back_to_local`とする | `fallback_unsupported_transcription_languages`が`language_lock`を取らずに言語を書く（RV-07）。`languages.rs`の`set_languages`のコメントはこれを認めている | #2040 |
| D3 | `lock_order.rs`の`Level::Credentials`と`Core::credential_lock`のコメントは、キー、URL、モデルがこのロックの中で一緒に変わると書く | LM StudioとOllamaの確認とモデルの選択、モデルの一覧の読み取り、`ensure_translator`、`ensure_transcription_engine`は、このロックを取らずにセッション、モデル、状態の表を変える（RV-03、RV-06、RV-15）。#2021はそのうちの要求どうしをロックキーで並べるが、このロックは取らせない | 一部：#2043（`ensure_transcription_engine`）と#2035（LM StudioとOllamaの確認）。未決：キーのあるエンジンの`ensure_translator`（RV-03）と、ロックキーだけで並ぶLM StudioとOllamaのモデルの選択とモデルの一覧の読み取り |
| D4 | `speech.rs`の`replace_model_file`のコメントは、取得したモデルを設定に入れる関数（`applyModelDownload`）だと書く | モデルの取得の適用（`downloads.rs`の`apply_model_paths`）はこれを呼ばず、同じことを別のロックでする（RV-08） | #2041 |

## このページの更新

- 読み→判断→書き込みの新しい流れを足すときは、その流れを棚卸しの表に載せる。満たすなら使うロックを、例外なら例外のIDと理由を書く。
- 値に新しい書き手を足すときは、その値を判断に使う流れの行を見直す。書き手が増えると、ロックキーだけで足りていた流れ（AE-01やRW-04のような流れ）が足りなくなる。
- RVの行を直した変更は、その行を「決まりを満たす流れ」に移し、変更の番号を書く。この行がページに載る前に直しを出していたときは、直しがマージされたあとで行を移す。
- 食い違いの行は、文書かコードを直したときに消す。
