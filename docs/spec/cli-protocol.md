# CLI protocol (`astarot-cli-2`)

[日本語版](#cliプロトコルastarot-cli-2日本語版)

This page specifies the contract of `astarot-cli` (`native/graph-cli`) and the live control service (`controller::live` in `native/core`) under `astarot-cli-2` (Issue #3033, Decisions D1-D6; originally introduced as `astarot-cli-1` in [ADR-029](../adr/adr-029-live-graph-cli-and-shipping-contract.md)). It covers offline file mode, opt-in live mode over OS-native IPC, capabilities, safety invariants, Schema 3 editing, normalized JSON envelopes and responses, exit codes, localization, and migration from earlier versions.

## Modes and distribution

`astarot-cli` runs in one of two explicit modes:

- **File mode (`--mode file`, default)**: edits saved workflow files directly in the resolved configuration directory under `config.json.lock` without connecting to a running app.
- **Live mode (`--mode live`)**: connects to a running ASTAROT instance over OS-native IPC. Live mode never falls back to file mode automatically.

`astarot-cli` ships alongside the app binary in Windows archives and installers (`astarot-cli.exe`), Linux `tar.gz`, `deb`, `rpm` (`/opt/astarot/astarot-cli`), and Linux AppImage (`AppDir/usr/bin/astarot-cli`). In an AppImage, a leading `--cli` argument is stripped by `AppRun` before GUI setup and the remaining arguments, working directory, standard streams, and exit code are forwarded to `astarot-cli`. Without a leading `--cli`, the AppImage launches the desktop GUI as before.

## Local MCP tools

Added in 0.11.0. Enable live control in ASTAROT. Configure the local MCP client to launch `astarot-cli --mode live live mcp` without `--json`. The client owns the standard streams, so this adapter runs as its child. Registering it as a resident ASTAROT node would give those streams to the app instead.

The adapter speaks MCP `2025-11-25` over standard input and output. After `initialize` and `notifications/initialized`, the client can list and call the tools. Both tools take no arguments.

- `astarot_pipeline_activity` reports which features are active.
- `astarot_pipeline_readiness` reports whether each feature meets the static conditions to start. It cannot guarantee that startup will succeed.

Each call makes one local `Status` request under [ADR-029](../adr/adr-029-live-graph-cli-and-shipping-contract.md). Both tools return only the booleans `tts`, `rvc`, `asrMic`, `asrListening` and `translation` as structured content and JSON text. Workflow names, device details and block reasons stay private. If the app cannot answer or any flag is missing, the tool returns `isError: true`. The adapter opens no network listener and never falls back to file mode.

Frames over 256 KiB or containing invalid UTF-8 end the session with a diagnostic on standard error and exit code `3`; the client must restart the adapter to continue. JSON syntax errors within the frame limit return `-32700` and keep the session open. String request IDs over 1024 bytes return `-32600` with `id: null`.

## Permanent prohibitions

No setting, startup option, or CLI flag can enable the following operations. The live RPC schema omits them structurally:

- Reading, writing, or deleting API keys or authentication tokens (`secrets`, `*_auth_key`, `WEBSOCKET_AUTH_TOKEN`).
- Granting consent (`consentConfirmed`, `consentVersion`, `SEND_MESSAGE_TO_VRC`, Talk AI start consent, or plugin registration and approval).
- Stopping any running feature, stopping voice output, running Stop All, or shutting down the app.
- Switching the applied workflow while any feature, voice conversion, Talk AI, file saving, finalization, stop transition, phrase recording, or feature startup is active.
- Starting Talk AI (requires per-start UI consent) or file recording (requires destination confirmation).
- Reading recognized speech text, translated text, OCR text, or conversation logs.

## Opt-in acceptance and startup options

Live control is disabled by default (`LIVE_CLI_ENABLED = false`). While disabled, the app opens no socket or pipe and creates no discovery file.

Launching the desktop app with `--enable-live-cli` enables live acceptance for that launch only:

- It does not write back to `config.json`, grant additional capabilities, grant consent, start inputs, or unmute output.
- Individual operation capabilities during that launch are capped at the intersection of what was already allowed in settings at launch and the current in-memory setting. If no individual capability was allowed in settings, only Stage 1 read-only inspection is available.
- Missing, malformed, or unreadable settings never grant fallback permissions. Command-line flags, environment variables, client requests, or another config directory cannot override the running app's capabilities.
- Disabling live acceptance in the UI overrides `--enable-live-cli` immediately and ends the temporary acceptance. Revoking any individual capability advances the capability generation; in-flight and queued requests re-check the capability right before commit and fail with `CapabilityDenied` (exit code 5).
- Single-instance forwarding from a second launch never re-enables live acceptance in the existing process.

## Capabilities

All live capability settings are stored in `config.json` and default to `false`. No toggle implies another.

| Setting key | Default | Stage | Operations allowed |
|---|---|---|---|
| `LIVE_CLI_ENABLED` | `false` | Stage 1 | Starts the live IPC server and allows read-only status, watch, list, show, validate, and graph JSON reads |
| `LIVE_CLI_ALLOW_WORKFLOW_WRITE` | `false` | Stage 2 | Live workflow creation, Schema 3 editing, saving, duplication, preset import, deletion, `plan undo-delete`, and `plan reorder` |
| `LIVE_CLI_ALLOW_WORKFLOW_SWITCH` | `false` | Stage 2 | `plan apply <PLAN>` only when the app is completely idle |
| `LIVE_CLI_ALLOW_START_PASSIVE` | `false` | Stage 3 | Starting translation (`translation`), listening (`listening`), and chat reading (`ocr`) |
| `LIVE_CLI_ALLOW_START_MIC` | `false` | Stage 3 | Starting microphone input (`mic`) |
| `LIVE_CLI_ALLOW_START_VOICE_OUT` | `false` | Stage 3 | Starting TTS (`tts`) and voice conversion (`rvc`) |
| `LIVE_CLI_ALLOW_VOICE_MUTE` | `false` | Stage 3 | Output-only mute (`live voice mute`) |
| `LIVE_CLI_ALLOW_VOICE_UNMUTE` | `false` | Stage 3 | Output unmute (`live voice unmute`), including mute set by the user |

When starting a feature, the core traverses the applied graph from inputs to outputs and checks every required capability. For example, starting voice conversion driven by the microphone requires both `LIVE_CLI_ALLOW_START_MIC` and `LIVE_CLI_ALLOW_START_VOICE_OUT`. Starting a feature never auto-starts another feature, unmutes output, grants consent, or downloads models. If destination or consent scope cannot be determined, the start is refused.

## Discovery and OS-native IPC

When live acceptance is active, the app writes `<state_dir>/live-endpoint.json` atomically (`0o600` on Unix, current-user SID ACL on Windows) and removes only its own generation's file when live acceptance stops or the app exits cleanly.

```json
{
  "protocol": 2,
  "transport": "unix",
  "endpoint": "/run/user/1000/astarot/live-a1b2c3d4e5f67890-12345.sock",
  "pid": 12345,
  "instance": "<128-bit random hex nonce>",
  "appVersion": "0.11.0"
}
```

- **Handshake**: the client sends `protocol` (`2`) and `instance` as its first frame. The server verifies `instance` in constant time and rejects mismatched protocols (including legacy `protocol: 1` peers, `ProtocolMismatch`, exit code 5) or stale endpoints. Current capabilities are returned from live in-memory settings in the handshake response and in `live status`, not cached in the discovery file.
- **Linux**: Unix domain socket under `$XDG_RUNTIME_DIR/astarot/live-<sha256(canonical_state_dir)[..16]>-<pid>.sock` (directory `0o700`, socket `0o600`). The path length is checked in bytes; if `XDG_RUNTIME_DIR` is unset or the full path including the directory and filename suffix would exceed the 108-byte `sun_path` limit, the server falls back to a shorter `0o700` user-private temporary directory. After `accept()`, `SO_PEERCRED` checks that the peer UID equals the server UID and closes mismatched connections immediately.
- **Windows**: Named Pipe `\\.\pipe\astarot-live-<sha256(canonical_state_dir)[..16]>-<pid>-<random8>` created with `PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first instance, and a DACL granting only the current user SID client read/write access (denying creation of extra pipe instances by other clients).
- **Framing and limits**: UTF-8 NDJSON, 256 KiB maximum per line (saved workflow files keep their 64 KiB limit). Lines above the limit are rejected without partial application (`SizeLimitExceeded`). At most 8 concurrent connections; 2-second connect timeout; 5-second read/write timeout per ordinary request; up to 30 seconds for Stage 3 start requests that wait on model or server startup.
- **State directory resolution**: `--config-dir` -> `ASTAROT_CONFIG_DIR` -> `VRCT_CONFIG_DIR` -> platform default, matching the desktop app's folder rules (`native/app/src/folders.rs` and `astarot_core::storage::linux`). On packaged Linux builds (`ASTAROT_LINUX_BUNDLE=1`), the default is `$XDG_CONFIG_HOME/astarot` (or `$HOME/.config/astarot`) and never falls back beside the executable; if the legacy `$XDG_CONFIG_HOME/vrct-vox` (or `$HOME/.config/vrct-vox`) directory exists and `astarot/storage_migration.json` is absent, the legacy `vrct-vox` directory is used instead. On unpackaged Linux development builds and on Windows, the default is beside the executable.
- **Trust boundary**: another process running as the same OS user can read `live-endpoint.json`. The `instance` nonce identifies the running server generation and does not authenticate the official CLI binary. Permission checks run both at connection time and immediately before commit.

## Live conflict, delete, reorder, and undo rules

### Idle switching

`plan apply <PLAN>` in live mode checks idle state atomically under the delivery lifecycle lock and delivery epoch:

- If any of `active_features`, non-idle RVC, active Talk AI, `saving_files`, non-empty `finalizing`, `stopping`, `recording_phrase`, or `starting != 0` is active, the switch is refused with exit code 5 (`WorkflowBusy`) and a `details.reasons` list without stopping anything.
- When all of those are idle, switching succeeds even if a workflow is currently applied in standby (`state.running == true`).
- Live standby apply never triggers microphone or listening auto-start.

### Unsaved UI editor conflict

The UI pushes `(open_plan_id, dirty, editor_generation)` to a lightweight shared state in `native/core`. Live RPC handlers check that state without blocking on the UI thread:

- `plan apply <PLAN>` and `plan rm <PLAN>` fail with exit code 4 (`EditorDirty`) when the target workflow is dirty in the UI.
- If a target is both dirty and the app is busy, `WorkflowBusy` (exit code 5) takes precedence.
- `graph ...` edits verify `--expected-rev` in the core and notify the UI through `AppCommands`. A clean editor follows the saved version; a dirty editor keeps its unsaved draft and marks the file as changed on disk.

### Delete, undo-delete, and reorder

- **Delete (`plan rm <ID> --expected-rev <REV> --confirm-name <NAME>`)**: requires ID, revision, and exact name match (no whitespace trimming, case folding, or Unicode normalization; no `--yes` shortcut). Default workflow (`id:0`), applied workflow, running workflow, UI-dirty workflow, and read-only workflows with `unresolved` nodes are all rejected. `--dry-run` previews ID, revision, name, node count, and whether the CLI undo slot will be replaced. Missing arguments return `Usage` (2); missing workflow returns `NotFound` (3); revision or name mismatch returns `RevisionConflict` (4).
- **Separate undo slots**: the core keeps one in-memory deletion undo slot for the UI and one separate slot for the CLI. A CLI deletion never overwrites the UI's undo slot, and a UI deletion or reorder does not invalidate the CLI's undo slot. Both slots reserve their IDs in `workflow-order.json` and `workflow-reserved.json`.
- **Undo delete (`plan undo-delete`)**: requires `LIVE_CLI_ALLOW_WORKFLOW_WRITE`, verifies the undo token returned at deletion, refuses to overwrite an existing workflow file of the same ID, and restores the original ID and bytes without applying or starting inputs. The CLI undo slot expires when another CLI deletion succeeds or when the app exits.
- **Reorder (`plan reorder <ID>... --expected-order <ID,...>`)**: takes an exact permutation of all saved workflow IDs (excluding `id:0`, which stays first). `--expected-order` checks the prior full order and rejects stale updates with `RevisionConflict` (4). Success triggers an immediate sidebar refresh via `AppCommands`.

## Stage 3 start, mute, and unmute

### Asymmetric start-only control

- Supported targets for `live start <FEATURE>`: `translation`, `listening`, `ocr`, `mic`, `tts`, `rvc`.
- Every `live start <FEATURE>` call returns the uniform minimal object `{"feature": "<FEATURE>", "active": true, "changed": true|false}` (Decision D2). Already-running targets return `changed: false` without restarting.
- The server captures the stop generation, capability generation, and applied revision on receipt and re-checks them before commit so a user stop always beats a slow start request.
- If starting direct voice would preempt an audition or recording, the live service rejects the request with `WorkflowBusy` (5) before calling start.
- Clients never auto-retry a timed-out start request; they query `live status` instead.
- Every successful external start emits a UI notice and writes a diagnostic log entry (operation kind, target, result, timestamp; never speech text or secrets).

### Output mute and unmute

- **`live voice mute`**: requires `LIVE_CLI_ALLOW_VOICE_MUTE`. Blocks voice output only, without stopping audition, virtual microphone checks, or Talk AI replies. If already muted, leaves state and original mute origin intact.
- **`live voice unmute --expected-observation <TOKEN>`**: requires `LIVE_CLI_ALLOW_VOICE_UNMUTE`. May unmute output muted by either the CLI or the user. Settings UI and help warn that external tools can unmute even after the user mutes output.
  - The client obtains the current output route and observation token from `live status`.
  - Only ASTAROT's own voice output is affected. VRChat mute, OSC microphone sync settings, stopped inputs, and active OSC microphone suppression remain unchanged.
  - Any subsequent mute advances the observation generation even if already muted. Stale tokens fail with `RevisionConflict` (4); revoked permission fails with `CapabilityDenied` (5); unknown state, route errors, or route transitions fail without opening output. No auto-retry and no automatic unmute on client disconnect.
  - Before opening output, the core writes a mandatory pre-unmute audit record (timestamp, actor, previous mute origin, internal route ID, request ID, outcome/reason; never speech text, API keys, nonces, or full argument strings) and registers a mandatory UI notice (without holding the voice lock while waiting on UI registration). If either fails, output remains muted and the call returns `Io` (6).
  - After registration, the core re-checks boot generation, route, observation generation, and capability before unmuting. On success, the UI shows a persistent notice (retained even while minimized) with a one-click re-mute action.
  - If finalizing the audit outcome or updating the notice fails after output was already unmuted, the response distinguishes the committed unmute state from the recording failure and queues notice recovery from the pending audit record without re-executing unmute.

## Schema 3 native editing

Workflow files use [Schema 4](data-and-persistence.md). The CLI keeps Schema 3 for graph exports and resolved workflow snapshots, including the version reported by `plan list` and `plan show`.

File mode and live mode share one `FreeGraph` editing engine in `native/core`. The legacy schema 1/2 fixed four-route projection (`projection.rs`) is removed without a compatibility flag.

### Graph commands and batching

| Command | Behavior and checks |
|---|---|
| `graph json <PLAN> [--with-ports]` | Outputs Schema 3 graph (`nodes`, `edges`, `requires`, `templateOrigin`); `--with-ports` adds port definitions and cardinality |
| `graph validate <PLAN \| ->` | Validates a saved Schema 3 or 4 workflow or stdin JSON (Schema 3 graph or `astarot-workflow-1` preset). Rejects legacy projection JSON with `ValidationFailed` (3) and guides re-export from the saved workflow |
| `graph add <PLAN> <KIND> [--xy X,Y] [--name NAME]` | Adds any addable node kind; consent-requiring kinds start with `enabled: false`; returns generated `nodeId` |
| `graph dup <PLAN> <NODE_ID> [--offset DX,DY]` | Duplicates a node, stripping `consentConfirmed` and `consentVersion` and setting `enabled: false` |
| `graph rm <PLAN> <NODE_ID> [--splice]` | Removes a node; refuses `requiredGuard`; `--splice` rejects `SafetyGuardBypass` and `SpliceAmbiguousInputs` |
| `graph connect <PLAN> <FROM:PORT> <TO:PORT>` | Connects ports with type, cycle, privacy, and guard checks (`Multi` appends, `Single` replaces); returns `added`, `replaced`, or `unchanged` |
| `graph disconnect <PLAN> <FROM:PORT> <TO:PORT>` | Disconnects an existing edge; returns error when absent |
| `graph node enable\|disable <PLAN> <NODE_ID>` | Toggles node enabled state; rejects enabling unconsented `core.chatbox` / `core.talk_ai` or unregistered `core.plugin` |
| `graph node set <PLAN> <NODE_ID> <KEY=VALUE>...` | Sets validated `NodeValue` fields (`device`, `languagePreset`, `voice`, `engineVoice`, `pitch` in `-24..=24`, `indexRate` in `0..=1`, `protect` in `0..=0.5`, integer `filterRadius` in `0..=7`, `rmsMixRate` in `0..=1`); hard-rejects `consentConfirmed`, `consentVersion`, `guard`, `bypassGuard`, `requiredGuard` |
| `graph node clear <PLAN> <NODE_ID>` | Clears per-node overrides back to common settings |
| `graph node rename <PLAN> <NODE_ID> <NAME>` | Renames a node with control-character stripping and length limits |
| `graph node mv <PLAN> <NODE_ID> <X> <Y>` | Moves a node, clamping coordinates to `±50_000` |
| `graph set <PLAN> <KEY=VALUE>...` | Updates workflow-level fields (`plan.name`, `translate.tab`, `translate.tab{1..3}.engine`, `own.*`, `targets.*`) |
| `graph batch <PLAN> -` | Applies a JSON array of `GraphOp` steps in one atomic transaction (supports `$new0`-style references to nodes added earlier in the batch); any failure rolls back completely and reports the failing step index |

Before saving, the engine clones the saved revision, validates every step and the final diff against the original graph (preventing disconnect-then-bypass tricks), runs runtime sync, consent checks, graph validation, and the 64 KiB file size check, re-verifies the saved revision under lock, and saves once. Legacy Schema 3 workflows with four translation nodes (`tx.mic`, `tx.chat`, `tx.speaker`, `tx.ocr`) remain readable and editable without rewriting.

## JSON envelope, exit codes, and localization

### JSON envelope (`astarot-cli-2`)

- Success: `{"ok": true, "schema": "astarot-cli-2", "data": ..., "warnings": [...]}`. The `warnings` array is always present (empty `[]` when there are no warnings, Decision D3).
- Failure: `{"ok": false, "schema": "astarot-cli-2", "error": {"code": "...", "message": "...", "details": ...}}`. When present, `error.details` is always an object (for example `{"issues": [...]}` for `ValidationFailed`, `{"reasons": [...]}` for `WorkflowBusy`, `{"capability": "..."}` for `CapabilityDenied`, or `{"reason": "..."}` for `GraphEditError` and `ConsentRequired`).
- With `--json`, stdout emits one JSON object per command across live mode, file mode, and `plugin` commands (Decision D1). `live watch --json` streams one `astarot-cli-2` success envelope per line (`{"ok": true, "schema": "astarot-cli-2", "data": {"seq": ..., "bootGeneration": ..., "kind": "...", "payload": {...}}, "warnings": []}`, Decision D5); clients re-fetch `live status` on gaps or reconnects, and `afterSeq` resume support can be added later as a backwards-compatible optional field on the `watch` frame.
- Normalized response shapes in `astarot-cli-2`:
  - `live start <FEATURE>` returns `{"feature", "active", "changed"}` uniformly across all six features (Decision D2).
  - `plan save --name`, `plan apply --preset` (command name unchanged per Decision D4), and all `graph *` mutations return the uniform `WorkflowWriteResponse` (`{"action": "saved"|"imported"|"mutated", "dryRun", "valid", "before", "document", "outcomes"}`) for both committed writes and `--dry-run`.
  - `plan show` returns the uniform `PlanDocumentResponse` (`{"projectId", "revision", "name", "schema", "unresolved", "providerMatches", "document"}`) across live default, file default, saved, and unresolved workflows.
  - `plan rm` returns the uniform `DeleteWorkflowResponse` (`{"dryRun", "deleted", "id", "revision", "name", "nodeCount", "undoToken", "replacedCliUndo"}`) for both committed deletes and `--dry-run`.
  - `live voice mute` and `live voice unmute` use `changed: bool` and uniform objects (`UnmuteVoiceResponse` always includes `committed`, `requestId`, `previousMuteOrigin`, `routeId`, `observationGeneration`, `observationToken`, `route`, and `recordingErrors: [...]`).
  - `live status` uses canonical feature keys (`translation`, `mic`, `listening`, `ocr`, `tts`, `rvc`) in both `features` and `featureReadiness`, uniform 5-key `FeatureReadinessEntry` objects (`ready`, `reason`, `action`, `missing`, `budget`), and `camelCase` keys in `voice.route` (always including `notice`).
- Compatibility within `astarot-cli-2`: `astarot-cli-2` (`protocol: 2`) is the default immediately without a phased `astarot-cli-1` compatibility layer (Decision D6). Within `astarot-cli-2`, only additive fields, additive subcommands, and new `error.code` values are allowed. Removing fields, changing field types, or changing exit code meanings requires a new schema version.

### Exit codes

| Exit code | Meaning | `error.code` values |
|---|---|---|
| `0` | Success | — |
| `2` | Invalid arguments or usage | `Usage` |
| `3` | Missing target, validation failure, size limit, or policy refusal | `NotFound`, `ValidationFailed`, `UnresolvedNodes`, `SizeLimitExceeded`, `PolicyDenied`, `GraphEditError`, `ConsentRequired` |
| `4` | State or revision conflict | `RevisionConflict`, `OutputExists`, `EditorDirty` |
| `5` | Live mode unavailable, disabled, forbidden, incompatible, or busy | `LiveUnavailable`, `LiveDisabled`, `CapabilityDenied`, `ProtocolMismatch`, `WorkflowBusy` |
| `6` | Timeout, lock timeout, or I/O error | `LockTimeout`, `Timeout`, `Io` |

### Localization

Language resolution order: `--lang en|ja` -> connected app's `UI_LANGUAGE` (live mode) -> `LC_ALL` / `LANG` (or `GetUserDefaultUILanguage` on Windows) -> `en`.

`schema`, `error.code`, enum values in `data`, and exit codes are always fixed English regardless of `--lang`. Human-readable `error.message`, `--help`, and stderr guidance localize to English or Japanese.

## Migration from experimental `astarot-graph` and retention policy

- **Command rename (D19)**: `astarot-cli` replaces the unshipped developer binary `astarot-graph`. No `astarot-graph` compatibility shim is bundled; only `astarot-cli` is shipped, and documentation guides existing developer scripts to switch to `astarot-cli` and Schema 3 commands. File names (`<id>.astarot-graph.json`), storage directories, and PipeWire worker names (`astarot-graph-feed`, `astarot-graph-receiver`) do not change.
- **Audit log retention (D18)**: output-unmute audit records follow the same retention period as existing diagnostic logs, while still persisting mandatory unmute audit entries even when normal diagnostic logging is turned off.

---

# CLIプロトコル（`astarot-cli-2`）（日本語版）

このページは、`astarot-cli-2`（Issue #3033、判断D1〜D6。初版`astarot-cli-1`は[ADR-029](../adr/adr-029-live-graph-cli-and-shipping-contract.md#adr-029-astarot-cliを安定したschema-3契約とオプトインのosネイティブipcライブ操作付きで同梱する日本語版)）における`astarot-cli`（`native/graph-cli`）とライブ操作サービス（`native/core`の`controller::live`）の契約を定める。オフラインのファイルモード、OSネイティブIPCによるオプトインのライブモード、権限、安全境界、Schema 3編集、正規化したJSONエンベロープと応答、終了コード、日英対応、旧版からの移行を扱う。

## モードと配布

`astarot-cli`は明示的な2つのモードのいずれかで動く。

- **ファイルモード（`--mode file`、既定）**: 実行中のアプリへ接続せず、解決した設定ディレクトリ内の保存済みワークフローファイルを`config.json.lock`の下で直接編集する。
- **ライブモード（`--mode live`）**: OSネイティブIPCで実行中のASTAROTへ接続する。ライブモードからファイルモードへ自動で切り替えることはしない。

`astarot-cli`はWindowsアーカイブ・インストーラー（`astarot-cli.exe`）、Linux `tar.gz`・`deb`・`rpm`（`/opt/astarot/astarot-cli`）、Linux AppImage（`AppDir/usr/bin/astarot-cli`）にアプリ本体と同梱する。AppImageでは`AppRun`がGUI起動前の段階で先頭の`--cli`だけを取り除き、残りの引数、作業ディレクトリ、標準入出力、標準エラー、終了コードを保ったまま`astarot-cli`へ転送する。先頭に`--cli`がない場合は従来どおりGUIを起動する。

## 同じPCで使えるMCPツール

0.11.0で導入します。ASTAROTでライブ操作を有効にします。同じPCのMCPクライアントから `astarot-cli --mode live live mcp` を起動するように設定します。`--json` は付けません。MCPクライアントが子プロセスの標準入出力を使って通信します。ASTAROTの常駐ノードとして登録すると、アプリが標準入出力を使うため通信できません。

アダプターはMCPの `2025-11-25` 版に対応します。`initialize` と `notifications/initialized` のあとにツールの一覧を取得して呼び出せます。どちらのツールも引数は不要です。

- `astarot_pipeline_activity` は各機能が動作中かどうかを返します。
- `astarot_pipeline_readiness` は各機能が起動前に確認できる条件を満たすかどうかを返します。実際に起動できるとは限りません。

呼び出すたびに[ADR-029](../adr/adr-029-live-graph-cli-and-shipping-contract.md)に従い、同じPCのアプリに `Status` を1回要求します。どちらも `tts`、`rvc`、`asrMic`、`asrListening`、`translation` の真偽値だけを構造化データとJSON文字列で返します。ワークフロー名、機器の詳細、起動できない理由は渡しません。アプリが応答できない場合や値が1つでも欠けている場合は `isError: true` を返します。ネットワークからの接続は受け付けません。ファイルモードにも切り替えません。

256 KiBを超える行や不正なUTF-8の行では、標準エラーに診断を出力して終了コード `3` でセッションを終了します。続けるにはクライアントがアダプターを再起動します。上限内のJSON構文エラーでは `-32700` を返してセッションを続けます。1024バイトを超える文字列の要求IDでは `id: null` の `-32600` を返します。

## 恒久禁止

どの設定、起動オプション、CLIフラグでも次の操作は有効にできない。ライブRPCのスキーマ自体に経路を持たせない。

- APIキーおよび認証トークン（`secrets`、`*_auth_key`、`WEBSOCKET_AUTH_TOKEN`）の読み書き・削除。
- 同意の付与（`consentConfirmed`、`consentVersion`、`SEND_MESSAGE_TO_VRC`、おしゃべりAIの開始同意、プラグインの登録と許可）。
- 稼働中機能の停止、音声出力の停止、「すべて停止」、アプリの終了。
- いずれかの機能、声質変換、おしゃべりAI、ファイル保存、終了処理、停止処理、定型文録音、起動処理が動作中のワークフロー切り替え。
- おしゃべりAIの開始（都度同意が必要）とファイル録画の開始（保存先確認が必要）。
- 認識テキスト、翻訳テキスト、OCRテキスト、会話ログの読み出し。

## 受け付けの有効化と起動オプション

ライブ操作の受け付けは既定でオフである（`LIVE_CLI_ENABLED = false`）。無効な間、アプリはソケットやパイプを開かず、発見ファイルも作らない。

デスクトップアプリを`--enable-live-cli`付きで起動すると、その起動に限りライブ受け付けを有効にする。

- `config.json`への書き戻し、権限の追加、同意付与、入力開始、ミュート解除は行わない。
- その起動で使える個別操作の上限は、起動時に設定で許可済みだった集合と現在のメモリ上設定の共通部分である。設定で個別許可がない場合はStage 1の読み取り専用参照に限る。
- 設定の欠損、不正、読み込み不能時に権限を補わない。引数、環境変数、接続要求、別の設定ディレクトリ指定で実行中アプリの権限を上書きできない。
- 画面でライブ受け付けを無効化すると`--enable-live-cli`より優先され、その起動の一時有効化も終了する。個別許可の撤回時は権限世代を進め、接続済み・処理中の要求も確定直前に再検査して`CapabilityDenied`（終了コード5）で拒否する。
- 二重起動の引数を既存プロセスへ転送してライブ受け付けを再有効化することは認めない。

## 権限一覧

ライブ操作の権限はすべて`config.json`に保存し、既定値は`false`とする。どのトグルもほかの権限を兼ねない。

| 設定キー | 既定値 | 段階 | 許可される操作 |
|---|---|---|---|
| `LIVE_CLI_ENABLED` | `false` | Stage 1 | ライブIPCサーバーの起動と、読み取り専用の状態参照・イベント購読・一覧・表示・検証・グラフJSON取得 |
| `LIVE_CLI_ALLOW_WORKFLOW_WRITE` | `false` | Stage 2 | ライブ経由のワークフロー作成、Schema 3編集、保存、複製、プリセット取り込み、削除、`plan undo-delete`、`plan reorder` |
| `LIVE_CLI_ALLOW_WORKFLOW_SWITCH` | `false` | Stage 2 | 完全待機時のみの`plan apply <PLAN>` |
| `LIVE_CLI_ALLOW_START_PASSIVE` | `false` | Stage 3 | 翻訳（`translation`）、リスニング（`listening`）、チャット読み取り（`ocr`）の開始 |
| `LIVE_CLI_ALLOW_START_MIC` | `false` | Stage 3 | マイク入力（`mic`）の開始 |
| `LIVE_CLI_ALLOW_START_VOICE_OUT` | `false` | Stage 3 | 読み上げ（`tts`）と声質変換（`rvc`）の開始 |
| `LIVE_CLI_ALLOW_VOICE_MUTE` | `false` | Stage 3 | 出力のみのミュート（`live voice mute`） |
| `LIVE_CLI_ALLOW_VOICE_UNMUTE` | `false` | Stage 3 | 利用者ミュートを含む出力ミュート解除（`live voice unmute`） |

機能の開始時は、適用中グラフを入力から出力までたどり必要な権限をすべて照合する。例えばマイク入力を使う声質変換は`LIVE_CLI_ALLOW_START_MIC`と`LIVE_CLI_ALLOW_START_VOICE_OUT`の両方を要求する。開始に伴う別機能の自動起動、既存ミュートの解除、同意の追加、モデルの取得は行わない。送信先や同意範囲を判定できない場合は開始を拒否する。

## 発見ファイルとOSネイティブIPC

ライブ受け付けが有効な間、アプリは`<state_dir>/live-endpoint.json`を原子的に作成し（Unixは`0o600`、Windowsは現在ユーザーSID限定ACL）、無効化時または正常終了時に自分の世代のファイルだけを削除する。

```json
{
  "protocol": 2,
  "transport": "unix",
  "endpoint": "/run/user/1000/astarot/live-a1b2c3d4e5f67890-12345.sock",
  "pid": 12345,
  "instance": "<128-bit random hex nonce>",
  "appVersion": "0.11.0"
}
```

- **ハンドシェイク**: クライアントは最初のフレームで`protocol`（`2`）と`instance`を送る。サーバーは`instance`を定数時間比較で検証し、旧`protocol: 1`を含むプロトコル不一致（`ProtocolMismatch`、終了コード5）や古い発見ファイルへの誤接続を拒否する。現在の権限は発見ファイルへ固定せず、ハンドシェイク応答と`live status`でメモリ上の最新設定から返す。
- **Linux**: `$XDG_RUNTIME_DIR/astarot/live-<sha256(canonical_state_dir)[..16]>-<pid>.sock`（ディレクトリ`0o700`、ソケット`0o600`）にUnixドメインソケットを作る。パスの長さはバイト単位で検査し、`$XDG_RUNTIME_DIR`が未設定のときだけでなく、ディレクトリと接尾辞を含めた完全なパスが`sun_path`の108バイト上限を超えるときも、より短いユーザー専用の`0o700`一時ディレクトリへ切り替える。`accept()`後に`SO_PEERCRED`でクライアントUIDと自プロセスUIDの一致を検証し、不一致なら即切断する。
- **Windows**: `\\.\pipe\astarot-live-<sha256(canonical_state_dir)[..16]>-<pid>-<random8>`を`PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS`、初回インスタンス時`FILE_FLAG_FIRST_PIPE_INSTANCE`、現在ユーザーSIDにクライアント読み書き権限だけを与えるDACLで作成する（他クライアントによる別インスタンス作成を拒否する）。
- **フレームと上限**: UTF-8のNDJSONとし、1行の上限は256 KiBとする（保存済みワークフローの64 KiB上限は維持）。超過時は途中まで適用せず`SizeLimitExceeded`を返す。同時接続は最大8本、接続タイムアウト2秒、通常要求の読み書きタイムアウト5秒、モデルやサーバー起動を伴うStage 3開始要求は最長30秒とする。
- **設定ディレクトリの解決順**: `--config-dir` -> `ASTAROT_CONFIG_DIR` -> `VRCT_CONFIG_DIR` -> OS既定とし、デスクトップアプリのフォルダ規則（`native/app/src/folders.rs`および`astarot_core::storage::linux`）と一致させる。パッケージ版Linuxビルド（`ASTAROT_LINUX_BUNDLE=1`）では`$XDG_CONFIG_HOME/astarot`（または`$HOME/.config/astarot`）を既定とし、実行ファイル隣へはフォールバックしない。旧名の`$XDG_CONFIG_HOME/vrct-vox`（または`$HOME/.config/vrct-vox`）が存在し`astarot/storage_migration.json`が未作成の場合は旧名`vrct-vox`側を使う。開発用LinuxビルドとWindowsでは実行ファイル隣を既定とする。
- **信頼境界**: 同じOSユーザーの別プロセスも`live-endpoint.json`を読める。`instance`は接続先サーバーの世代識別子であり、公式CLIバイナリの身元証明ではない。権限検査は接続時と確定直前の両方で行う。

## ライブ競合・削除・並び替え・復元の規則

### 待機切り替え

ライブモードの`plan apply <PLAN>`は、配信ライフサイクルロックと配信世代の下で待機状態を原子的に判定する。

- `active_features`、RVCの非アイドル、おしゃべりAI稼働、`saving_files`、`finalizing`非空、`stopping`、`recording_phrase`、`starting != 0`のいずれかが真なら、停止処理を一切呼ばずに終了コード5（`WorkflowBusy`）と要因一覧`details.reasons`を返して拒否する。
- 上記がすべてオフであれば、ワークフローが適用済み待機状態（`state.running == true`）でも切り替えを許可する。
- ライブの待機適用では、マイクやリスニングの自動開始を行わない。

### 画面の未保存編集との競合

UIは`(open_plan_id, dirty, editor_generation)`を`native/core`側の軽量な共有状態へプッシュ同期する。ライブRPCスレッドはUIスレッドを待たずに参照する。

- 対象ワークフローがUI上で未保存編集中（`dirty`）のとき、`plan apply <PLAN>`と`plan rm <PLAN>`は終了コード4（`EditorDirty`）で拒否する。
- 対象が編集中かつアプリが稼働中のときは、`WorkflowBusy`（終了コード5）を優先する。
- `graph ...`編集は中核で`--expected-rev`を照合し、成功後に`AppCommands`でUIへ通知する。未編集の画面は新しい保存版へ追従し、編集中の画面は下書きを保持してディスク変更として扱う。

### 削除・削除取り消し・並び替え

- **削除（`plan rm <ID> --expected-rev <REV> --confirm-name <NAME>`）**: ID、版、名前の完全一致を必須とする（空白除去、大小文字変換、Unicode正規化は行わず、`--yes`による省略も設けない）。既定ワークフロー（`id:0`）、適用中、稼働中、UI未保存編集中、`unresolved`ノードを含む読み取り専用ワークフローはすべて拒否する。`--dry-run`はID、版、名前、ノード数、置き換わるCLI取り消し枠を返す。引数不足は`Usage`（2）、対象なしは`NotFound`（3）、版や名前の不一致は`RevisionConflict`（4）とする。
- **取り消し枠の分離**: 中核は画面用とCLI用にそれぞれ1件のメモリ内削除取り消し枠を持つ。CLIの削除は画面の取り消し枠を上書きせず、画面の削除や並び替えはCLIの取り消し枠を失効させない。両枠のIDは`workflow-order.json`と`workflow-reserved.json`の両方で予約する。
- **削除取り消し（`plan undo-delete`）**: `LIVE_CLI_ALLOW_WORKFLOW_WRITE`を要求し、削除時に返した識別子と照合し、同IDの既存ファイルがあれば上書きを拒否して元のIDと内容を復元する。復元で適用や入力開始はしない。CLIの取り消し枠は別のCLI削除の成功またはアプリ終了で失効する。
- **並び替え（`plan reorder <ID>... --expected-order <ID,...>`）**: 既定（`id:0`）を除いた保存済み全ワークフローIDの厳密な順列を受け取る。`--expected-order`で変更前の全順序を照合し、競合時は`RevisionConflict`（4）を返す。成功時は`AppCommands`でサイドバーを即時再読み込みする。

## Stage 3の開始・ミュート・解除

### 非対称な開始専用操作

- `live start <FEATURE>`の対象は`translation`、`listening`、`ocr`、`mic`、`tts`、`rvc`の6種とする。
- どの`live start <FEATURE>`も均一な最小オブジェクト`{"feature": "<FEATURE>", "active": true, "changed": true|false}`を返す（判断D2）。すでに稼働中の対象は再起動せず`changed: false`で成功を返す。
- サーバーは要求受理時に停止世代、権限世代、適用版を控え、確定直前に再照合することで、利用者の停止が遅延した開始要求に必ず勝つようにする。
- 直接音声の開始が試聴や録音を退ける状態なら、開始呼び出し前に`WorkflowBusy`（5）で拒否する。
- タイムアウトした開始要求をクライアントが自動再送してはならない。状態は`live status`で照会する。
- 外部からの開始が成功するたびにUI通知を出し、診断ログへ操作種別・対象・結果・時刻を記録する（発話内容や秘密情報は記録しない）。

### 出力ミュートと解除

- **`live voice mute`**: `LIVE_CLI_ALLOW_VOICE_MUTE`を要求する。音声送出だけを遮断し、試聴、仮想マイク確認、おしゃべりAI返信を取り消さない。すでに無音なら状態と元のミュート操作元を上書きしない。
- **`live voice unmute --expected-observation <TOKEN>`**: `LIVE_CLI_ALLOW_VOICE_UNMUTE`を要求する。CLIと利用者のどちらがかけた出力ミュートも解除できる。設定画面とヘルプに、利用者がミュートした後でも外部ツールが解除すると声が届くことがある旨を明記する。
  - クライアントは`live status`から現在の出力経路と状態観測トークンを取得して指定する。
  - 影響範囲はASTAROT内の音声出力に限る。VRChat本体のミュート、OSCマイク同期設定、停止した入力、OSC同期によるマイク抑制は変更しない。
  - 観測後の再ミュートはすでに無音でも世代を進める。古いトークンは`RevisionConflict`（4）、許可撤回は`CapabilityDenied`（5）、状態不明・出力障害・経路変更中は出力を開かずに拒否する。自動再試行や切断時の自動解除は禁止する。
  - 出力を開く前に、必須の事前監査記録（時刻、操作元、解除前のミュート元、対象経路の内部ID、要求番号、結果と理由。発話・APIキー・接続nonce・引数全文は含めない）を書き込み、必須の画面通知を登録する（通知登録待ちの間は音声ロックを保持しない）。どちらかに失敗した場合は無音のまま`Io`（6）を返す。
  - 登録後に起動世代、出力経路、状態観測世代、解除許可を再照合してから解除する。解除後は最小化中も保持される画面通知を出し、すぐに再ミュートできる操作を添える。
  - 解除確定後に監査結果の追記や通知更新へ失敗した場合は、確定済みの出力状態と記録障害を区別して返し、未完了記録から通知を再処理する。解除操作自体は再実行しない。

## Schema 3のネイティブ編集

ワークフローの保存には[Schema 4](data-and-persistence.md)を使います。CLIでグラフを書き出すときや解決済みのワークフローを返すときはSchema 3を使います。`plan list`と`plan show`がこれらに対して返す版も3です。

ファイルモードとライブモードは`native/core`の単一の`FreeGraph`編集エンジンを共有する。固定4経路の旧射影（`projection.rs`）は互換フラグを残さず廃止する。

### グラフコマンドとバッチ

| コマンド | 振る舞いと検査 |
|---|---|
| `graph json <PLAN> [--with-ports]` | Schema 3グラフ（`nodes`、`edges`、`requires`、`templateOrigin`）を出力する。`--with-ports`でポート定義と多重度を付与する |
| `graph validate <PLAN \| ->` | 保存済みのSchema 3または4のワークフローまたは標準入力JSON（Schema 3グラフまたは`astarot-workflow-1`プリセット）を検証する。旧射影JSONは`ValidationFailed`（3）で拒否し、保存ファイルからの再出力を案内する |
| `graph add <PLAN> <KIND> [--xy X,Y] [--name NAME]` | 追加可能な全ノード種類を追加する。同意必須種類は`enabled: false`で生成し、生成した`nodeId`を返す |
| `graph dup <PLAN> <NODE_ID> [--offset DX,DY]` | ノードを複製し、`consentConfirmed`と`consentVersion`を剥奪して`enabled: false`にする |
| `graph rm <PLAN> <NODE_ID> [--splice]` | ノードを削除する。`requiredGuard`は拒否し、`--splice`は`SafetyGuardBypass`と`SpliceAmbiguousInputs`を拒否する |
| `graph connect <PLAN> <FROM:PORT> <TO:PORT>` | 型・循環・非公開出力・必須ガードを検査して接続する（`Multi`は追記、`Single`は置換）。`added`、`replaced`、`unchanged`を返す |
| `graph disconnect <PLAN> <FROM:PORT> <TO:PORT>` | 既存の辺を切断する。存在しない辺はエラーを返す |
| `graph node enable\|disable <PLAN> <NODE_ID>` | ノードの有効・無効を切り替える。未同意の`core.chatbox`・`core.talk_ai`、未登録の`core.plugin`の有効化は拒否する |
| `graph node set <PLAN> <NODE_ID> <KEY=VALUE>...` | 検証済みの`NodeValue`（`device`・`languagePreset`・`voice`・`engineVoice`・`-24..=24`の`pitch`・`0..=1`の`indexRate`・`0..=0.5`の`protect`・整数`0..=7`の`filterRadius`・`0..=1`の`rmsMixRate`）を設定する。`consentConfirmed`・`consentVersion`・`guard`・`bypassGuard`・`requiredGuard`は受け付けない |
| `graph node clear <PLAN> <NODE_ID>` | ノード固有設定を消去して共通設定へ戻す |
| `graph node rename <PLAN> <NODE_ID> <NAME>` | 制御文字を除去し文字数上限を守って改名する |
| `graph node mv <PLAN> <NODE_ID> <X> <Y>` | 座標を`±50_000`へクランプして移動する |
| `graph set <PLAN> <KEY=VALUE>...` | ワークフロー全体設定（`plan.name`、`translate.tab`、`translate.tab{1..3}.engine`、`own.*`、`targets.*`）を更新する |
| `graph batch <PLAN> -` | `GraphOp`のJSON配列を1トランザクションで適用する（バッチ内で直前に追加したノードを`$new0`形式で参照可）。途中失敗時は全ロールバックし、失敗した操作番号を返す |

保存前に保存版を複製し、各ステップと元グラフとの差分（切断してから保護を外す操作の検出）を検査し、ランタイム同期、同意検査、グラフ検証、64 KiBサイズ上限を通し、ロック下で保存版を再照合してから一度だけ保存する。旧4翻訳ノード（`tx.mic`、`tx.chat`、`tx.speaker`、`tx.ocr`）を持つ既存のSchema 3ワークフローは自動書き換えせず、そのまま読み書き・編集できる。

## JSONエンベロープ・終了コード・日英対応

### JSONエンベロープ（`astarot-cli-2`）

- 成功: `{"ok": true, "schema": "astarot-cli-2", "data": ..., "warnings": [...]}`。`warnings`配列は警告がない場合も`[]`として常時出力する（判断D3）。
- 失敗: `{"ok": false, "schema": "astarot-cli-2", "error": {"code": "...", "message": "...", "details": ...}}`。`error.details`は値がある場合つねにオブジェクト形式とする（`ValidationFailed`は`{"issues": [...]}`、`WorkflowBusy`は`{"reasons": [...]}`、`CapabilityDenied`は`{"capability": "..."}`、`GraphEditError`と`ConsentRequired`は`{"reason": "..."}`）。
- `--json`指定時は、ライブモード・ファイルモード・`plugin`コマンドのすべてで`astarot-cli-2`のJSONエンベロープを出力する（判断D1）。`live watch --json`は1イベントにつき1行の`astarot-cli-2`成功エンベロープ（`{"ok": true, "schema": "astarot-cli-2", "data": {"seq": ..., "bootGeneration": ..., "kind": "...", "payload": {...}}, "warnings": []}`）をNDJSONで出力する（判断D5）。欠番や再接続時はクライアントが`live status`を取り直し、将来の`afterSeq`再開機能は`watch`フレームへの互換な任意フィールド追加で拡張する。
- `astarot-cli-2`で正規化した応答形状:
  - `live start <FEATURE>`は6機能すべてで`{"feature", "active", "changed"}`を返す（判断D2）。
  - `plan save --name`、`plan apply --preset`（コマンド名は維持、判断D4）、全`graph *`編集は、確定実行と`--dry-run`の両方で均一な`WorkflowWriteResponse`（`{"action": "saved"|"imported"|"mutated", "dryRun", "valid", "before", "document", "outcomes"}`）を返す。
  - `plan show`はライブ既定・ファイル既定・保存済み・未解決のすべてで均一な`PlanDocumentResponse`（`{"projectId", "revision", "name", "schema", "unresolved", "providerMatches", "document"}`）を返す。
  - `plan rm`は確定削除と`--dry-run`の両方で均一な`DeleteWorkflowResponse`（`{"dryRun", "deleted", "id", "revision", "name", "nodeCount", "undoToken", "replacedCliUndo"}`）を返す。
  - `live voice mute`と`live voice unmute`は`changed: bool`と均一なオブジェクトを使う（`UnmuteVoiceResponse`は`committed`、`requestId`、`previousMuteOrigin`、`routeId`、`observationGeneration`、`observationToken`、`route`、`recordingErrors: [...]`を常時含む）。
  - `live status`は`features`と`featureReadiness`の双方で統一キー（`translation`、`mic`、`listening`、`ocr`、`tts`、`rvc`）を使い、`FeatureReadinessEntry`を5キー固定（`ready`、`reason`、`action`、`missing`、`budget`）、`voice.route`を`notice`常時付きの`camelCase`に統一する。
- `astarot-cli-2`内の後方互換性: 段階的な併存層は置かず、最初から`astarot-cli-2`（`protocol: 2`）を既定とする（判断D6）。`astarot-cli-2`内ではフィールド追加、新サブコマンド追加、新`error.code`追加のみを許容し、既存フィールドの削除・型変更や終了コードの意味変更は次期スキーマ版で行う。

### 終了コード

| 終了コード | 意味 | `error.code` |
|---|---|---|
| `0` | 成功 | — |
| `2` | 引数・使用法の誤り | `Usage` |
| `3` | 対象なし、検証不正、サイズ超過、ポリシー拒否 | `NotFound`, `ValidationFailed`, `UnresolvedNodes`, `SizeLimitExceeded`, `PolicyDenied`, `GraphEditError`, `ConsentRequired` |
| `4` | 状態または版の競合 | `RevisionConflict`, `OutputExists`, `EditorDirty` |
| `5` | ライブ利用不可、無効、権限不足、契約不一致、稼働中 | `LiveUnavailable`, `LiveDisabled`, `CapabilityDenied`, `ProtocolMismatch`, `WorkflowBusy` |
| `6` | タイムアウト、ロック待ち時間切れ、I/Oエラー | `LockTimeout`, `Timeout`, `Io` |

### 日英対応

言語の決定順は`--lang en|ja` -> ライブ接続時のアプリ`UI_LANGUAGE` -> 環境変数`LC_ALL` / `LANG`（Windowsは`GetUserDefaultUILanguage`） -> `en`とする。

`schema`、`error.code`、`data`内の列挙値、終了コードは`--lang`によらず常に英語固定とする。人間向けの`error.message`、`--help`、標準エラーの案内を日英で切り替える。

## 実験版`astarot-graph`からの移行と保存方針

- **コマンド名の変更（D19）**: `astarot-cli`が未同梱の開発ツール`astarot-graph`を置き換える。旧開発名`astarot-graph`の移行シムは同梱せず、新名`astarot-cli`のみを提供し、文書で既存の開発用スクリプトへ`astarot-cli`とSchema 3コマンドへの移行を案内する。ファイル名（`<id>.astarot-graph.json`）、保存ディレクトリ、PipeWireワーカー名（`astarot-graph-feed`、`astarot-graph-receiver`）は変更しない。
- **監査記録の保存期間（D18）**: 出力ミュート解除の監査記録の保存期間は既存の診断ログと同じ保存期間に合わせ、通常の診断ログを無効にしても必須の解除監査記録は残す。
