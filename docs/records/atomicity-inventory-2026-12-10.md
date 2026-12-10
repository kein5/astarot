# Read-decide-write inventory (2026-12-10)

[日本語版](#読み判断書き込みの棚卸し2026-12-10日本語版)

This is the inventory of the core's read-decide-write flows that [Read-decide-write atomicity](../spec/atomicity.md) listed until it was moved here (option (a) of J1 in decision set 264, 2026-12-10). The rules (AR), the exceptions (AE) and how to choose a lock stay on that page. The IDs here (RW, RV, RX and D) are those that code comments name with `docs/spec/atomicity.md`.

This record is not updated any more: a later inventory is a new record. It shows `main` at commit `8a085b863` (2026-12-10). A row that a later change makes wrong stays as it is.

## How it was made

The inventory was made by reading the code of commit `09c398052` on `main`. No race was reproduced. The rows that the fixes merged on 2026-12-10 resolved were moved to "Flows that keep the rules" after reading `main` at `ce3a40194`, and the rows of the fixes merged after them on the same day after reading `main` at `16140aade`. It was made this way:

- The functions in `native/core/src` that read a setting and write one were listed mechanically (66 of them).
- The writers of credentials, connections, sessions, model lists and the engine status tables were followed one by one.
- Every place that takes a core lock (`credential_lock`, `language_lock`, `vr_window_lock`) was read. Of the parts' locks, only the places that write settings were read. The `talk_ai` lock and the inside of Talk AI's session were not read.
- The running state of the realtime path (switches, recorders, sessions, the microphone) is left to [Realtime path: states and ordering](../spec/realtime-path.md) and not counted in these tables ([Flows of the realtime path](#flows-of-the-realtime-path) below).

"Confidence" is how sure the reading is that the interleaving can happen, not how often it happens in use.

The rows of D3, RW-31 and RW-34 were last written after reading `main` at `8a085b863`, when #2079 had fixed the comments of D3 (option (a) of item 2 in decision set 263, 2026-12-10).

## Flows that keep the rules

| ID | Flow | Basis of the decision | What it writes | Lock | Notes |
|---|---|---|---|---|---|
| RW-01 | Saving one setting, and partial updates | The setting itself | That setting | Inside `Config` (AR-04) | Partial updates merge inside the check (`SAVED_PHRASES`, `ROUTE_SWITCHES`, `EXPERIMENTAL_FEATURES`) |
| RW-02 | Writing `config.json` | Every value saved | The file | The save lock and the OS file lock | [Saving in the core](../spec/cross-cutting.md#saving-in-the-core) |
| RW-03 | Saving a translation API key (`set_registry_key`, `set_compatible_key`) | The selected model, the URL | `AUTH_KEYS`, the session, the model list | Read again under `credential_lock` (AR-02) | `Config::update_key` reads and writes separately, so it relies on its caller holding `credential_lock` (all 10 callers hold it). Saving the key first is AE-05. `set_papago_key` takes the same form (RW-23) |
| RW-04 | Saving the DeepL key (`set_deepl_key`) | None (the outside service's answer) | `AUTH_KEYS`, the session | Lock key `/lock/credential/deepl` and `credential_lock` | Saving and deleting run in the order they came under the same key. Saving the key first is AE-05 |
| RW-05 | Saving a URL and key pair (`set_compatible_key_and_url`, `set_custom_whisper_key_and_url`) | The URL, the key, the selected model | The URL, the key, the session, the models | Noted and read again under `credential_lock` (AR-02) | Saving the OpenAI-compatible key first is AE-05 |
| RW-06 | Changing a URL alone (`set_endpoint_url`), Papago's Client ID (`set_papago_client_id`) | The present URL, whether a key is saved | The URL, the Client ID | `credential_lock` | |
| RW-07 | Deleting a key (`delete_translation_key`, `delete_transcription_key`) | None | The key, the models, the status table | `credential_lock` | It changes its engine's entry of the status table alone (RW-22). Deleting a translation key also drops the session made with it, since #2059 |
| RW-09 | Saving the LM Studio or Ollama URL (`set_server_url`) | The candidate server's answer | The session, the URL, the models | `credential_lock` (AR-02, AR-03, AR-05) | The flow itself keeps the rules. The other request writers of the same session take turns with it since #2021 (RW-19, RW-20). The first check keeps its result under `credential_lock` (RW-21), and the model list read takes the same lock key (RW-31) |
| RW-10 | Choosing and swapping languages, tabs and engines, and the engine following them (`set_languages`, `set_engines`, `set_tab`, `swap_languages`, `update_translation_engine_and_list`, `fall_back_to_local`) | Languages, tabs, engines | The same | `language_lock` | `set_languages` builds from the value at the time it saves (`write_json_from`). Replacing languages to fit the recognition engine takes the same lock (RW-25) |
| RW-11 | The VR windows' settings (`set_log_settings`, `set_vr_panel_opacity`, `set_vr_launcher_hand`, `reset_vr_launcher`, `on_overlay_position` on the overlay thread) | The saved window settings | The same | `vr_window_lock` | The UI's requests and the overlay thread take the same lock. The lock only orders the writes: a request that sent the position the UI read before would put back a log moved in VR. Since PR #2078, the settings window sends the fields it edited and null for the others (AR-07) |
| RW-12 | Reading-aloud and output settings (`/set/data/voice_settings`, `apply_rvc_download`) | The present reading-aloud settings, the state of the conversion | The reading-aloud settings, the route | `settings_lock` of reading aloud | Lays only the fields sent over the present settings (AR-07) |
| RW-13 | Realtime recognition settings | The present settings | The settings, invalidating the session | `settings_lock` and the state lock of realtime recognition | |
| RW-14 | VRChat mute sync (`enable_mute_sync`, `disable_mute_sync`, `publish_osc_readiness`) | `VRC_MIC_MUTE_SYNC` | The same, the microphone's generation | The mute lock | |
| RW-15 | WebSocket and OBS settings and switches | Ports, host, switches | The same, the servers | Lock key `/lock/obs_websocket_lifecycle` | Kept among requests. These requests wait for start-up to end since #2061 (RW-34) |
| RW-16 | The conversation log's folder and switch | The folder, the switch | The same, the log file | `log` of the conversation log | |
| RW-17 | The chat reading switch | `ENABLE_OCR_CAPTURE` | The same, the worker | Lock key `/lock/set/ocr_capture` and `control` | |
| RW-18 | Saved phrases' audio (`set_saved_phrase_audio`) | `SAVED_PHRASES` | The same, the audio files | `Config::update` and `CHANGES` | |
| RW-19 | Checking the LM Studio or Ollama connection (`check_local_server`; `/run/lmstudio_connection`, `/run/ollama_connection`) | The saved URL | The session, the models, the status table | Lock key `/lock/credential/<server>`, shared with saving the URL and choosing a model | Was RV-01, fixed by #2021. The first check and the model list read take turns with it since #2035 (RW-21, RW-31) |
| RW-20 | Choosing the LM Studio or Ollama model (`set_model`) | The copied session | The session, the choice | Lock key `/lock/credential/<server>` and `credential_lock` | Was RV-02, fixed by #2021. The first check keeps its result under `credential_lock` since #2035 (RW-21). Since #2059, `set_model` copies the session under `credential_lock` and keeps the choice under it only while no save or delete has put in or dropped a session since, for the models of every translation service |
| RW-21 | The first check of LM Studio or Ollama (`ensure_local_server`, from `ensure_translator`) | The saved URL and the count of connection changes, read under `credential_lock` | The session, the models, the status table | Asks the server apart from the connection, and keeps the answer under `credential_lock` only while the URL and the count are unchanged (AR-02, AR-03) | Was part (2) of RV-03, fixed by #2035. Part (1), for engines with a key, was fixed by #2059 (RW-32) |
| RW-22 | The engine status tables (`SELECTABLE_TRANSLATION_ENGINE_STATUS`, `SELECTABLE_TRANSCRIPTION_ENGINE_STATUS`; `set_engine_status`, `mark_unavailable` and the other writers) | The engine's own entry | That entry | Inside `Config` (`Config::update`, AR-04) | Was RV-04, fixed by #2039. Once start-up has ended, a writer changes its engine's entry alone, so the other entries stay. Start-up writes each table whole, before the requests that write under a service's lock key run (RW-34) |
| RW-23 | Saving and deleting the Google Cloud and Papago keys, and Papago's Client ID | The outside service's answer, the Client ID | `AUTH_KEYS`, the Client ID, the session | Lock key `/lock/credential/<service>` and `credential_lock` | Was RV-05, fixed by #2038 |
| RW-24 | The first check of a speech recognition engine (`ensure_transcription_engine`, `apply_transcription_check`) | The key, read under `credential_lock` | The models, the choice, the status table | Checks outside the lock, and keeps the result under `credential_lock` only while the key is unchanged (AR-02) | Was RV-06, fixed by #2043 |
| RW-25 | Replacing languages to fit the speech recognition engine (`fallback_unsupported_transcription_languages`) | The two language tables | The same | `language_lock` | Was RV-07, fixed by #2040 |
| RW-26 | Putting a downloaded model into the speech servers' settings (`apply_model_paths` in `downloads.rs`) | `SPEECH_SERVER_SETTINGS` and the value expected | `SPEECH_SERVER_SETTINGS` | The speech servers' `settings_lock`, which `/set/data/speech_server_settings` takes | Was RV-08, fixed by #2041 |
| RW-27 | The table of downloaded translation models (`SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT`; `translation_model_downloaded`, `refresh_translation_weights`) | The table | One entry, or what the refresh found laid over the table read again | Inside `Config` (`Config::update`, AR-04) | Was RV-09, fixed by #2039 |
| RW-28 | Changing Talk AI's partner (`/set/data/talk_ai_provider`) | The old and the new partner | The partner, the voice | The session's lock (`talk_ai`), which saving the voice takes | Was RV-11, fixed by #2042 |
| RW-29 | Using a speech recognition catalog entry (`use_transcription_entry`) | The model list of the URL and key it connected with | The choice | `credential_lock`, only while that URL and key are still saved | Was RV-12, fixed by #2043 |
| RW-30 | Choosing a speech recognition model (`transcription_model`) | The model list | The choice | `credential_lock`, which every writer of the list but start-up takes | Was RV-13, fixed by #2043. Start-up writes the list without it, and the choice waits for start-up to end (RW-34) |
| RW-31 | Reading the LM Studio or Ollama model list (`local_server_models`; `/get/data/selectable_lmstudio_model_list`, `/get/data/selectable_ollama_model_list`) | The live session | The recent list (`recent`) | Lock key `/lock/credential/<server>`, shared with saving and checking the URL | Was RV-15, fixed by #2035. The read keeps the list as recent without `credential_lock`, and takes turns with saving and checking the URL by the lock key only. It does not wait for start-up to end, and can run once start-up has put in the server's session (RW-34). The comments of `Level::Credentials` and `Core::credential_lock` say so since #2079 (D3). A narrow race is left: start-up's commit (`commit`) puts in the session before it writes the recent list, so a read that runs between the two can have its list replaced by start-up's older one, which the model choice then checks against for up to 30 seconds (`RECENT`). Both lists come from the same server a few milliseconds apart. The race was there before #2079, and no fix was decided (RV-17) |
| RW-32 | The first check of a translation engine with a key (`ensure_translator` and `ensure_keyed_engine`, from a message's `attempt` and from `language_write` when an engine is chosen) | The key, the OpenAI-compatible URL, Papago's Client ID, the chosen model and the count of connection changes, read under `credential_lock` | The session, the models, the status table | Connects apart from the live session, and keeps what it found under `credential_lock` only while those values and the count are unchanged (AR-02, AR-03) | Was part (1) of RV-03, fixed by #2059. Deleting the key drops the session made with it (RW-07) |
| RW-33 | Starting and stopping the sending of usage data (`/set/enable/telemetry`, `/set/disable/telemetry`, `/set/data/telemetry_notice`, `start_telemetry` at start-up, `stop_telemetry` at the end of the run) | `ENABLE_TELEMETRY` and the notice's answer (`telemetry_allowed()`) | The setting, the answer, starting or stopping the sending | `telemetry_lock` | Was RV-10, fixed by #2058. The end of the run waits under the lock for a start in progress, then stops sending outside it. Nothing starts once the run is ending |
| RW-34 | The start-up checks (`check_translation_engines` and `check_transcription_engines` in `init`, saving the status tables, `apply_checked`, `revalidate_selected_models`, `start_servers` of WebSocket and OBS) | The settings start-up read | The status tables, the sessions, the models and choices, the servers | None of its own. Every request that writes the same values under a service's lock key (`/lock/credential/<service>`) or under `/lock/obs_websocket_lifecycle` waits until start-up ends (`WAIT`) | Was RV-14, fixed by #2061. Start-up writes before those requests run, as AE-03 asks. The tab's engine choice (`/set/data/selected_translation_engines`) does not wait: an engine not checked yet is checked when chosen and writes its entry of the status table, which start-up's whole-table write can replace. The next use checks it again (option (a) of item 1 in decision set 254, 2026-12-10). Stopping the servers and making a new token wait too (option (a) of item 4 in decision set 257, 2026-12-10). The read of the LM Studio or Ollama model list does not wait: it can run once start-up has put in the server's session, and keeps the list as recent (RW-31; the narrow race noted there is RV-17) |
| RW-35 | Saving a speech recognition key (`set_transcription_key`) | The service's answer (the model list), then the Custom Whisper URL and the chosen model, read under `credential_lock` | The key, the models, the choice, the status table | Checks outside the lock, and reads the URL and the choice again and saves under `credential_lock` (AR-02) | Was RV-16, fixed by #2071. Before that it was RW-08. The choice is kept when the new model list has it, else the first model is chosen |

## Flows that do not keep the rules

RV-17 is open. The other rows were fixed by pull requests merged on 2026-12-10 and moved to "Flows that keep the rules" (RW-32 to RW-35). The "Fix" column gives the state on 2026-12-10.

| ID | Flow | Interleaving | What happens | Confidence | Fix |
|---|---|---|---|---|---|
| RV-17 | Reading the LM Studio or Ollama model list (`local_server_models`, RW-31) while start-up commits that server's check (`commit` in `controller/translation.rs`, RW-34) | `commit` puts in the server's session before it writes the recent list (`recent`), against the order of AR-05. The read does not wait for start-up, needs only the session, and writes `recent` without `credential_lock`, so it can run between the two writes | Start-up's list, a few milliseconds older, replaces the list the read wrote, and the model choice checks against it for up to 30 seconds (`RECENT`). The read and start-up write `recent` outside one lock (AR-01). AE-03 does not apply, because the read can run before start-up ends | Low. It happens only when the list is read in the moment between the two writes at start-up, and both lists come from the same server | Not decided. RW-31 and RW-34 noted the race (option (a) of item 2 in decision set 261), and the review of PR #2092 listed it here |

The inventory found 15 rows. RV-01 and RV-02 (Issue #2020) were fixed by #2021 and moved to RW-19 and RW-20. RV-15 and part (2) of RV-03 were known from decision 1 of #2021. Part (1) of RV-03 and RV-04 to RV-14 (11 rows) were found in this inventory. #2035 and #2038 to #2043, merged on 2026-12-10, fixed RV-04 to RV-09, RV-11 to RV-13, RV-15 and part (2) of RV-03, and those rows moved to RW-21 to RW-31. Part (1) of RV-03, RV-10 and RV-14 were decided in PR #2044 (option (a) of decisions 1 to 3). The review of PR #2062 found that RW-08 breaks AR-01, and it moved to RV-16, whose fix was decided in decision set 254. #2058, #2059, #2061 and #2071, merged on 2026-12-10, fixed them, and those rows moved to RW-32 to RW-35. The review of PR #2092 found that the race noted in RW-31 breaks AR-01, and it is listed as RV-17.

## Flows handled as exceptions

| ID | Flow | Exception | Reason |
|---|---|---|---|
| RX-01 | The desktop caption settings and the flow display settings (`OVERLAY_DESKTOP_SETTINGS`, `OVERLAY_DESKTOP_PLACEMENT` and `IO_FLOW_OVERLAY_SETTINGS`, read and written with `store_object`) | AE-01 | In the core, each is written only by its endpoint, and the comment in `routes.rs` says so. No other writer was found. The UI sends the desktop caption settings from two windows, by three senders (the settings page, the main window's Ctrl and + / -, and the first-run setup). Since PR #2078, each request gives the fields it changes and null for the others (AR-07) |
| RX-02 | Moving the hand reach position in `make_overlay`, moving `managed` in `Voice::new` | AE-03 | They run while the endpoints are made, before the dispatcher takes requests |
| RX-03 | The outputs of the realtime path (RR-09, RR-15) | AE-02 | The gap from comparing the generation to the effect is listed in [Risky orderings](https://github.com/kein5/astarot/blob/92e83cd50899f295a793c5bce423791553c23e42/docs/spec/realtime-path.md#risky-orderings). Accepted as this exception by option (a) of decision 5 in PR #2044 (2026-12-10) |
| RX-04 | The order that saves a translation API key first and replaces the connection after it (RW-03, RW-04 and the OpenAI-compatible case of RW-05) | AE-05 | Decision 2 of PR #2019 chose to keep it (option (b), 2026-12-10). Aligning it with the rule needs a way back to the previous connection when the write to the secret store fails |

## Flows of the realtime path

Some entries of "Risky orderings" in [Realtime path: states and ordering](../spec/realtime-path.md) have the read-decide-write shape. That page handles each of them, and they are not counted above.

| ID on that page | Shape | Rule |
|---|---|---|
| RR-03 | After reading that the recorder runs and answering true, another thread stops it | Breaks AR-01 and AR-06 |
| RR-04 | The end of the run stops the recorder without the source's lock | Breaks AR-01 |
| RR-06 | The device list is read outside the locks, and the follow thread reads that there is no owner and returns | Breaks AR-01 |
| RR-09, RR-15 | After comparing the generation, the output goes out without a lock | The gap left by AE-02 (RX-03) |

## Example: PR #2019 and Issue #2020

These two led to AR-01, AR-03, AR-05 and AR-06 of [the rules](../spec/atomicity.md#rules), and to the exception AE-05.

Before PR #2019, `set_server_url` (saving the LM Studio or Ollama URL) checked the new URL in the slot of the running connection. When it did not answer, the saved URL stayed the old one, but the session was forgotten, the engine was made unusable and the model list and choice were emptied (against AR-03). PR #2019 checks the new URL with a separate candidate, and only when it lists at least one model does it change the session, the URL and the models together inside `credential_lock` (AR-02).

The first commit saved the URL before it replaced the connection. Saving the URL advances the generation of the translation history, so a translation accepted in between went to the old server. After CodeRabbit's finding, the connection was replaced first (AR-05). Saving a translation API key has the same gap of order, but it was decided to keep it as it is (option (b) of decision 2 in PR #2019, AE-05).

A race that PR #2019 did not fix remained. The check of the saved URL (`check_local_server`) rewrote the connection's slot without `credential_lock`, under a lock key apart from the save's. If the save put in a new connection while the check asked the old URL, the old URL's result removed or overwrote the new connection. After PR #2019, the save answered success without a connection in this race (against AR-06). This is Issue #2020. The fix chosen was to put saving the URL, checking the connection and choosing a model under `/lock/credential/<provider>` (option (a) of decision 1 in PR #2019, 2026-12-10). #2021 is that fix and was merged on 2026-12-10. It adds `lmstudio` and `ollama` to the credential group of `canonical_lock_key`, and puts saving the URL and checking the connection under the same key. It does not change the handlers.

The fix of Issue #2020 is a lock key, so it orders the requests but not the writers on threads that are not requests. Decision 1 of #2021 named the two paths left outside that lock: the reconnect of `ensure_translator` and the read of the model list (part (2) of RV-03, and RV-15). Both were then decided to be fixed in a separate pull request (option (a)), which is #2035. This inventory found that keyed engines have the same shape: `ensure_translator` commits the session of a deleted key again (part (1) of RV-03), and `ensure_transcription_engine` does the same for speech recognition (RV-06). To keep "every writer" of AR-01, committing a session also has to take `credential_lock` and read again the values the check used. #2043 did so for speech recognition (RW-24), and #2059 for translation (Issue #2054, RW-32).

## Statements that disagreed with the code

These statements in other documents and comments were found to disagree with the code while the inventory was made. D1, D2 and D4 were fixed by #2038, #2040 and #2041, and D3 by #2059 and #2079, all merged on 2026-12-10. None is open. A disagreement found later is filed as an Issue.

| ID | Statement | Code | Fix |
|---|---|---|---|
| D3 | The comments of `Level::Credentials` in `lock_order.rs` and of `Core::credential_lock` said that a key, its URL and its models change together under this lock | The read of the LM Studio and Ollama model list (`local_server_models`) changes the recent list (`recent`) without this lock, and takes turns with saving the URL by lock key only (RW-31). Start-up keeps what it found without it, before the requests that write the same values run (RW-34) | Fixed. #2059 made the first checks and the model choice take the lock (RW-24, RW-21, RW-32, RW-20, with #2043 and #2035). #2079 changed the comments to name the two writers that do not take it, the model list read and start-up (option (a) of item 2 in decision set 263, 2026-12-10) |

---

# 読み→判断→書き込みの棚卸し（2026-12-10）（日本語版）

これは、[読み→判断→書き込みの原子性](../spec/atomicity.md#読み判断書き込みの原子性日本語版)が載せていた、中核の読み→判断→書き込みの流れの棚卸しを、ここへ移したものである（判断セット264のJ1の（a）、2026-12-10）。決まり（AR）、例外（AE）、ロックの選び方は、そのページに残る。ここのID（RW、RV、RX、D）は、コードのコメントが`docs/spec/atomicity.md`と一緒に挙げるものである。

この記録は、もう更新しない。あとの棚卸しは、新しい記録にする。ここに書いたのは、コミット`8a085b863`（2026-12-10）の`main`である。あとの変更で合わなくなった行も、そのままにする。

## 調べ方

`main`のコミット`09c398052`のコードを読んで作った。どの競合も再現していない。2026-12-10にマージした直しで解けた行は、`main`の`ce3a40194`を読んで「決まりを満たす流れ」に移した。同じ日にそのあとでマージした直しの行は、`main`の`16140aade`を読んで移した。調べ方は次のとおりである。

- `native/core/src`の関数のうち、設定を読んで書くものを機械的に洗い出した（66件）。
- 資格情報、接続、セッション、モデルの一覧、エンジンの状態の表は、書き手を1つずつ追った。
- 中核のロック（`credential_lock`、`language_lock`、`vr_window_lock`）を取る場所は、すべて読んだ。部品のロックは、設定を書く場所だけを読んだ。`talk_ai`のロックとおしゃべりAIのセッションの中は読んでいない。
- リアルタイム経路の動いている状態（スイッチ、録音、セッション、マイク）は、[リアルタイム経路の状態と順序](../spec/realtime-path.md#リアルタイム経路の状態と順序日本語版)に任せた。この表の数には入れていない（下の[リアルタイム経路の流れ](#リアルタイム経路の流れ)）。

「確からしさ」は、コードを読んでその割り込みが起きうると言える確かさで、使っていて起きる頻度ではない。

D3、RW-31、RW-34の行は、`main`の`8a085b863`を読んで最後に書いた。このときには、#2079がD3のコメントを直していた（判断セット263の★2の（a）、2026-12-10）。

## 決まりを満たす流れ

| ID | 流れ | 判断の根拠 | 書くもの | ロック | 備考 |
|---|---|---|---|---|---|
| RW-01 | 設定1つの保存と部分更新 | 書く設定そのもの | その設定 | `Config`の内部（AR-04） | 部分更新は検査の中で合わせる（`SAVED_PHRASES`、`ROUTE_SWITCHES`、`EXPERIMENTAL_FEATURES`） |
| RW-02 | `config.json`への書き出し | 保存する値すべて | ファイル | 保存のロックとOSのファイルロック | [中核での保存](../spec/cross-cutting.md#中核での保存) |
| RW-03 | 翻訳のAPIキーの保存（`set_registry_key`、`set_compatible_key`） | 選んだモデル、URL | `AUTH_KEYS`、セッション、モデルの一覧 | `credential_lock`で読み直す（AR-02） | `Config::update_key`は読みと書きを別々にするので、呼び出し側が`credential_lock`を持つことに頼る（10か所の呼び出しはすべて持っている）。キーを先に保存する順番はAE-05。`set_papago_key`も同じ形である（RW-23） |
| RW-04 | DeepLのキーの保存（`set_deepl_key`） | なし（外のサービスの答え） | `AUTH_KEYS`、セッション | ロックキー`/lock/credential/deepl`と`credential_lock` | 保存、削除が同じキーで届いた順に動く。キーを先に保存する順番はAE-05 |
| RW-05 | URLとキーの組の保存（`set_compatible_key_and_url`、`set_custom_whisper_key_and_url`） | URL、キー、選んだモデル | URL、キー、セッション、モデル | `credential_lock`で控えて読み直す（AR-02） | OpenAI互換でキーを先に保存する順番はAE-05 |
| RW-06 | URLだけの変更（`set_endpoint_url`）、PapagoのClient ID（`set_papago_client_id`） | 今のURL、キーの有無 | URL、Client ID | `credential_lock` | |
| RW-07 | キーの削除（`delete_translation_key`、`delete_transcription_key`） | なし | キー、モデル、状態の表 | `credential_lock` | 状態の表は、そのエンジンの項目だけを変える（RW-22）。翻訳のキーの削除は、#2059から、そのキーで作ったセッションも捨てる |
| RW-09 | LM StudioとOllamaのURLの保存（`set_server_url`） | 候補のサーバーの答え | セッション、URL、モデル | `credential_lock`（AR-02、AR-03、AR-05） | 流れそのものは満たす。同じセッションのほかの要求の書き手は、#2021から同じロックキーで並ぶ（RW-19、RW-20）。初回の確かめは結果を`credential_lock`の中で反映し（RW-21）、モデルの一覧の読み取りは同じロックキーで動く（RW-31） |
| RW-10 | 言語、タブ、エンジンの選択、入れ替え、エンジンの追従（`set_languages`、`set_engines`、`set_tab`、`swap_languages`、`update_translation_engine_and_list`、`fall_back_to_local`） | 言語、タブ、エンジン | 同じ | `language_lock` | `set_languages`は保存時の値から作る（`write_json_from`）。音声認識エンジンに合わせた言語の置き換えも同じロックを取る（RW-25） |
| RW-11 | VRの窓の設定（`set_log_settings`、`set_vr_panel_opacity`、`set_vr_launcher_hand`、`reset_vr_launcher`、オーバーレイのスレッドの`on_overlay_position`） | 保存された窓の設定 | 同じ | `vr_window_lock` | 画面の要求とオーバーレイのスレッドが同じロックを取る。ロックは書く順番をそろえるだけなので、画面が前に読んだ位置を送れば、VRで動かした字幕を戻してしまう。PR #2078から、設定画面は変えた項目を送り、ほかの項目をnullにする（AR-07） |
| RW-12 | 読み上げと出力の設定（`/set/data/voice_settings`、`apply_rvc_download`） | 今の読み上げの設定、変換の状態 | 読み上げの設定、経路 | 読み上げの`settings_lock` | 送った項目だけを今の設定に重ねる（AR-07） |
| RW-13 | リアルタイムの音声認識の設定 | 今の設定 | 設定、セッションの無効化 | リアルタイムの`settings_lock`と状態のロック | |
| RW-14 | VRChatのミュートの同期（`enable_mute_sync`、`disable_mute_sync`、`publish_osc_readiness`） | `VRC_MIC_MUTE_SYNC` | 同じ、マイクの世代 | ミュートのロック | |
| RW-15 | WebSocketとOBSの設定とスイッチ | ポート、ホスト、スイッチ | 同じ、サーバー | ロックキー`/lock/obs_websocket_lifecycle` | 要求どうしは満たす。これらの要求は、#2061から起動の終わりを待つ（RW-34） |
| RW-16 | 会話ログの保存先とスイッチ | 保存先、スイッチ | 同じ、ログのファイル | 会話ログの`log` | |
| RW-17 | チャット読み取りのスイッチ | `ENABLE_OCR_CAPTURE` | 同じ、ワーカー | ロックキー`/lock/set/ocr_capture`と`control` | |
| RW-18 | 定型文の音声（`set_saved_phrase_audio`） | `SAVED_PHRASES` | 同じ、音声のファイル | `Config::update`と`CHANGES` | |
| RW-19 | LM StudioとOllamaの接続の確認（`check_local_server`。`/run/lmstudio_connection`、`/run/ollama_connection`） | 保存されたURL | セッション、モデル、状態の表 | ロックキー`/lock/credential/<server>`（URLの保存、モデルの選択と同じ） | 元はRV-01。#2021で直った。初回の確かめとモデルの一覧の読み取りは、#2035から並ぶ（RW-21、RW-31） |
| RW-20 | LM StudioとOllamaのモデルの選択（`set_model`） | 写したセッション | セッション、選択 | ロックキー`/lock/credential/<server>`と`credential_lock` | 元はRV-02。#2021で直った。初回の確かめは、#2035から結果を`credential_lock`の中で反映する（RW-21）。`set_model`は、#2059から`credential_lock`の中でセッションを写し、そのあとで保存や削除がセッションを入れ替えていないときだけ、そのロックの中で選択を反映する。どの翻訳サービスのモデルも同じである |
| RW-21 | LM StudioとOllamaの初回の確かめ（`ensure_local_server`。`ensure_translator`から） | `credential_lock`の中で読む、保存されたURLと接続の変更の回数 | セッション、モデル、状態の表 | 接続とは別にサーバーへ尋ね、URLと回数が変わっていないときだけ、`credential_lock`の中で答えを反映する（AR-02、AR-03） | 元はRV-03の（2）。#2035で直った。キーのあるエンジンの（1）は#2059で直った（RW-32） |
| RW-22 | エンジンの使える・使えないの表（`SELECTABLE_TRANSLATION_ENGINE_STATUS`、`SELECTABLE_TRANSCRIPTION_ENGINE_STATUS`。`set_engine_status`、`mark_unavailable`ほかの書き手） | そのエンジンの項目 | その項目 | `Config`の内部（`Config::update`、AR-04） | 元はRV-04。#2039で直った。起動のあとは、書き手は自分のエンジンの項目だけを変えるので、ほかの項目は残る。起動の処理は、サービスのロックキーで書く要求が動く前に、表を全体で書く（RW-34） |
| RW-23 | Google CloudとPapagoのキーの保存と削除、PapagoのClient ID | 外のサービスの答え、Client ID | `AUTH_KEYS`、Client ID、セッション | ロックキー`/lock/credential/<service>`と`credential_lock` | 元はRV-05。#2038で直った |
| RW-24 | 音声認識エンジンの初回の確かめ（`ensure_transcription_engine`、`apply_transcription_check`） | `credential_lock`の中で読むキー | モデル、選択、状態の表 | ロックの外で確かめ、キーが変わっていないときだけ`credential_lock`の中で結果を反映する（AR-02） | 元はRV-06。#2043で直った |
| RW-25 | 音声認識エンジンに合わせた言語の置き換え（`fallback_unsupported_transcription_languages`） | 2つの言語の表 | 同じ | `language_lock` | 元はRV-07。#2040で直った |
| RW-26 | 取得したモデルを音声認識サーバーの設定に入れる（`downloads.rs`の`apply_model_paths`） | `SPEECH_SERVER_SETTINGS`と期待する値 | `SPEECH_SERVER_SETTINGS` | 音声認識サーバーの`settings_lock`（`/set/data/speech_server_settings`も取る） | 元はRV-08。#2041で直った |
| RW-27 | 翻訳モデルの「取得済み」の表（`SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT`。`translation_model_downloaded`、`refresh_translation_weights`） | 表 | 1項目、または読み直した表に重ねた見直しの結果 | `Config`の内部（`Config::update`、AR-04） | 元はRV-09。#2039で直った |
| RW-28 | おしゃべりAIの相手の変更（`/set/data/talk_ai_provider`） | 前と後の相手 | 相手、声 | 声の保存も取るセッションのロック（`talk_ai`） | 元はRV-11。#2042で直った |
| RW-29 | 文字起こしのカタログの項目を使う（`use_transcription_entry`） | 接続に使ったURLとキーのモデルの一覧 | 選択 | `credential_lock`。そのURLとキーがまだ保存されているときだけ | 元はRV-12。#2043で直った |
| RW-30 | 音声認識のモデルの選択（`transcription_model`） | モデルの一覧 | 選択 | 起動のほかは一覧の書き手がすべて取る`credential_lock` | 元はRV-13。#2043で直った。起動の処理はこのロックを取らずに一覧を書き、選択は起動の終わりを待つ（RW-34） |
| RW-31 | LM StudioとOllamaのモデルの一覧の読み取り（`local_server_models`。`/get/data/selectable_lmstudio_model_list`、`/get/data/selectable_ollama_model_list`） | 動いているセッション | 最近の一覧（`recent`） | ロックキー`/lock/credential/<server>`（URLの保存と確認と同じ） | 元はRV-15。#2035で直った。読み取りは`credential_lock`を取らずに一覧を最近の一覧として残し、URLの保存と確認とは、ロックキーだけで並ぶ。起動が終わるのを待たず、起動の処理がサーバーのセッションを入れたあとなら動ける（RW-34）。#2079から、`Level::Credentials`と`Core::credential_lock`のコメントがそう書く（D3）。狭い競合が残る。起動の処理の確定（`commit`）は、セッションを入れてから最近の一覧を書く。その間に読み取りが動くと、読み取りの一覧が起動の処理の古い一覧で上書きされることがあり、モデルの選択は最長30秒（`RECENT`）その一覧で確かめられる。2つの一覧は、同じサーバーから数ミリ秒違いで得たものである。#2079の前からある競合で、直し方は決めていない（RV-17） |
| RW-32 | キーのある翻訳エンジンの初回の確かめ（`ensure_translator`と`ensure_keyed_engine`。メッセージの`attempt`と、エンジンを選んだときの`language_write`から） | `credential_lock`の中で読む、キー、OpenAI互換のURL、PapagoのClient ID、選んだモデルと、接続の変更の回数 | セッション、モデル、状態の表 | 動いているセッションとは別に接続し、それらの値と回数が変わっていないときだけ、`credential_lock`の中で結果を反映する（AR-02、AR-03） | 元はRV-03の（1）。#2059で直った。キーの削除は、そのキーで作ったセッションを捨てる（RW-07） |
| RW-33 | 使用状況のデータの送信の開始と停止（`/set/enable/telemetry`、`/set/disable/telemetry`、`/set/data/telemetry_notice`、起動の`start_telemetry`、実行の終わりの`stop_telemetry`） | `ENABLE_TELEMETRY`と案内への答え（`telemetry_allowed()`） | 設定、答え、送信の開始と停止 | `telemetry_lock` | 元はRV-10。#2058で直った。実行の終わりは、そのロックの中で進行中の開始を待ってから、ロックの外で送信を止める。実行の終わりが始まったあとは、送信を始めない |
| RW-34 | 起動の確かめ（`init`の`check_translation_engines`、`check_transcription_engines`、状態の表の保存、`apply_checked`、`revalidate_selected_models`、WebSocketとOBSの`start_servers`） | 起動の処理が読んだ設定 | 状態の表、セッション、モデルと選択、サーバー | 自分では取らない。同じ値をサービスのロックキー（`/lock/credential/<service>`）か`/lock/obs_websocket_lifecycle`で書く要求は、どれも起動が終わるまで待つ（`WAIT`） | 元はRV-14。#2061で直った。起動の処理は、AE-03のとおり、それらの要求が動く前に書く。タブのエンジンの選択（`/set/data/selected_translation_engines`）は待たない。まだ確かめていないエンジンは選んだときに確かめ、状態の表のその項目を書くので、起動の処理が表を全体で書くと、その項目が替わることがある。次に使うときにもう一度確かめる（判断セット254の★1の（a）、2026-12-10）。サーバーの停止とトークンの作り直しも待つ（判断セット257の★4の（a）、2026-12-10）。LM StudioとOllamaのモデルの一覧の読み取りは待たない。起動の処理がサーバーのセッションを入れたあとなら動け、一覧を最近の一覧として残す（RW-31。そこに書いた狭い競合はRV-17） |
| RW-35 | 音声認識のキーの保存（`set_transcription_key`） | サービスの答え（モデルの一覧）と、`credential_lock`の中で読む、Custom WhisperのURLと選んだモデル | キー、モデル、選択、状態の表 | ロックの外で確かめ、`credential_lock`の中でURLと選択を読み直して保存する（AR-02） | 元はRV-16。#2071で直った。その前はRW-08だった。新しいモデルの一覧に選択があれば残し、なければ最初のモデルにする |

## 決まりを満たさない流れ

RV-17が残っている。ほかの行は、2026-12-10にマージしたPRで直り、「決まりを満たす流れ」に移した（RW-32〜RW-35）。「直し」の列は2026-12-10の状態である。

| ID | 流れ | 割り込み | 起きること | 確からしさ | 直し |
|---|---|---|---|---|---|
| RV-17 | 起動の処理がサーバーの確かめを確定する（`controller/translation.rs`の`commit`、RW-34）間の、LM StudioとOllamaのモデルの一覧の読み取り（`local_server_models`、RW-31） | `commit`は、サーバーのセッションを入れてから最近の一覧（`recent`）を書く。AR-05の順番と逆である。読み取りは起動を待たず、セッションだけを要り、`credential_lock`を取らずに`recent`を書くので、2つの書き込みの間に動けることがある | 読み取りが書いた一覧を、数ミリ秒古い起動の処理の一覧が置き換え、モデルの選択は最長30秒（`RECENT`）その一覧で確かめられる。読み取りと起動の処理は、1つのロックの外で`recent`を書く（AR-01）。読み取りは起動が終わる前に動けるので、AE-03にならない | 低。起動のときの2つの書き込みの間に一覧を読んだときだけ起き、2つの一覧は同じサーバーから得たものである | 決めていない。RW-31とRW-34がこの競合を書き（判断セット261の★2の（a））、PR #2092のレビューでここに挙げた |

棚卸しで見つけたのは15件である。RV-01とRV-02（Issue #2020）は#2021で直り、RW-19とRW-20に移した。RV-15とRV-03の（2）は#2021の判断1で分かっていた。RV-03の（1）とRV-04〜RV-14の11件は、この棚卸しで見つけたものである。2026-12-10にマージした#2035と#2038〜#2043が、RV-04〜RV-09、RV-11〜RV-13、RV-15、RV-03の（2）を直し、それらの行はRW-21〜RW-31に移した。RV-03の（1）、RV-10、RV-14は、PR #2044で直し方が決まった（判断1〜3の（a））。PR #2062のレビューで、RW-08がAR-01を満たさないと分かり、RV-16に移した。その直し方は判断セット254で決まった。2026-12-10にマージした#2058、#2059、#2061、#2071がこれらを直し、それらの行はRW-32〜RW-35に移した。PR #2092のレビューで、RW-31に書いた競合がAR-01を満たさないと分かり、RV-17に挙げた。

## 例外として扱う流れ

| ID | 流れ | 例外 | 理由 |
|---|---|---|---|
| RX-01 | デスクトップの字幕の設定と流れの表示の設定（`OVERLAY_DESKTOP_SETTINGS`、`OVERLAY_DESKTOP_PLACEMENT`、`IO_FLOW_OVERLAY_SETTINGS`を`store_object`で読んで書く） | AE-01 | 中核での書き手はそれぞれのエンドポイントだけで、`routes.rs`のコメントがそう書く。ほかの書き手がないことを確かめた。デスクトップの字幕の設定は、画面の2つの窓の3つの送り手が送る（設定画面、メインの画面のCtrlと+ / -、初回の準備）。PR #2078から、どの要求も変えた項目と、ほかの項目のnullを送る（AR-07） |
| RX-02 | `make_overlay`の手の届く位置への移し替え、`Voice::new`の`managed`の移し替え | AE-03 | エンドポイントを作るときに動き、ディスパッチャーはまだ要求を受けない |
| RX-03 | リアルタイム経路の出力（RR-09、RR-15） | AE-02 | 世代の比べから効果までの幅を[危うい順序](https://github.com/kein5/astarot/blob/92e83cd50899f295a793c5bce423791553c23e42/docs/spec/realtime-path.md#危うい順序)に載せている。PR #2044の判断5の（a）で、この例外として認められた（2026-12-10） |
| RX-04 | 翻訳のAPIキーを先に保存し、そのあとで接続を入れ替える順番（RW-03、RW-04、RW-05のOpenAI互換） | AE-05 | PR #2019の判断2で、そのままにすると決まった（（b）、2026-12-10）。決まりの順番にそろえるには、秘密の保管場所への書き込みが失敗したときに前の接続へ戻す処理が要る |

## リアルタイム経路の流れ

[リアルタイム経路の状態と順序](../spec/realtime-path.md#リアルタイム経路の状態と順序日本語版)の「危うい順序」には、読み→判断→書き込みの形のものがある。それぞれの扱いはそのページに任せ、上の数には入れない。

| そのページのID | 形 | 決まり |
|---|---|---|
| RR-03 | 録音が動いていると読んでtrueと答えたあと、別のスレッドがそれを止める | AR-01、AR-06に反する |
| RR-04 | 終了の処理が入力元のロックを取らずに録音を止める | AR-01に反する |
| RR-06 | ロックの外でデバイスの一覧を読み、追従のスレッドは持ち主がないと読んで戻る | AR-01に反する |
| RR-09、RR-15 | 世代を比べたあと、ロックなしで出力する | AE-02の残る幅（RX-03） |

## 実例：PR #2019とIssue #2020

この2つは、[決まり](../spec/atomicity.md#決まり)のうちAR-01、AR-03、AR-05、AR-06と、例外のAE-05のもとになった。

PR #2019の前の`set_server_url`（LM StudioとOllamaのURLの保存）は、新しいURLを動いている接続の枠で確かめていた。答えがなければ、保存されたURLは前のままなのに、セッションを忘れ、エンジンを使えない状態にし、モデルの一覧と選択を空にしていた（AR-03に反する）。PR #2019は、新しいURLを別の候補で確かめ、モデルを1つ以上返したときだけ、`credential_lock`の中でセッション、URL、モデルを一緒に変えるようにした（AR-02）。

最初のコミットは、URLを保存してから接続を入れ替えていた。URLの保存は翻訳の履歴の世代を進めるので、その間に受け付けた翻訳が古いサーバーへ送られる。CodeRabbitの所見を受けて、接続を先に入れ替えた（AR-05）。同じ順番の隙間は翻訳のAPIキーの保存にもあるが、そろえずにそのままにすると決まった（PR #2019の判断2の（b）。AE-05）。

PR #2019では直さなかった競合が残った。保存されたURLの確認（`check_local_server`）は`credential_lock`を取らずに接続の枠を書き換え、ロックキーも保存とは別だった。確認が古いURLを問い合わせている間に保存が新しい接続を入れると、古いURLの確認の結果が新しい接続を消すか、上書きする。PR #2019のあとは、この競合のときに保存が成功と答えるのに接続がない（AR-06に反する）。これがIssue #2020で、直し方はURLの保存、接続の確認、モデルの選択を`/lock/credential/<provider>`にまとめると決まった（PR #2019の判断1の（a）、2026-12-10）。#2021がこの直しで、2026-12-10にマージされた。`canonical_lock_key`の資格情報のまとまりに`lmstudio`と`ollama`を足し、URLの保存と接続の確認も同じキーにする。ハンドラーは変えていない。

Issue #2020の直し方はロックキーなので、要求どうしは並ぶが、要求でないスレッドの書き手は並ばない。#2021は判断1で、このロックの外に残る2つの経路（`ensure_translator`の接続し直しと、モデルの一覧の読み取り）を挙げた（RV-03の（2）、RV-15）。どちらも別のPRで直すと決まり（（a））、#2035がその直しである。この棚卸しでは、同じ形がキーのあるエンジンにもあることが分かった。`ensure_translator`は消したキーのセッションを確定し直し（RV-03の（1））、`ensure_transcription_engine`は音声認識で同じことをする（RV-06）。AR-01の「すべての書き手」を満たすには、セッションの確定にも`credential_lock`を取らせ、確かめに使った値を読み直す必要がある。#2043が音声認識で、#2059が翻訳で、そうした（RW-24、Issue #2054、RW-32）。

## コードと食い違っていた記述

棚卸しの中で見つけた、ほかの文書やコメントとコードの食い違いである。D1、D2、D4は#2038、#2040、#2041で、D3は#2059と#2079で直った。どれも2026-12-10にマージされた。残っているものはない。あとで見つけた食い違いは、Issueにする。

| ID | 記述 | コード | 直し |
|---|---|---|---|
| D3 | `lock_order.rs`の`Level::Credentials`と`Core::credential_lock`のコメントは、キー、URL、モデルがこのロックの中で一緒に変わると書いていた | LM StudioとOllamaのモデルの一覧の読み取り（`local_server_models`）は、このロックを取らずに最近の一覧（`recent`）を変える。URLの保存とは、ロックキーだけで並ぶ（RW-31）。起動の処理は、同じ値を書く要求が動く前に、このロックを取らずに結果を反映する（RW-34） | 直った。#2059が、初回の確かめとモデルの選択にこのロックを取らせた（#2043、#2035とあわせてRW-24、RW-21、RW-32、RW-20）。#2079が、ロックを取らない2つの書き手（モデルの一覧の読み取りと起動の処理）をコメントに書いた（判断セット263の★2の（a）、2026-12-10） |
