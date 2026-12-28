---
date: 2026-12-28
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-12-28
implementation_note: "Protocol contract tests, duplex transport, task state machine, and priority speech queue (native/talk-ai/src/codex.rs), plus the core Codex runtime, safety boundaries, child cleanup, IPC endpoints, and integration tests (native/core/src/controller/talk_ai/codex.rs, native/core/tests/talk_ai_codex.rs) are in place; CPUI screens, approval UI card, and live real-machine verification remain pending (Issue #3038)."
evidence:
  - docs/adr/adr-043-talk-ai-codex-provider.md
  - native/talk-ai/src/codex.rs
  - native/talk-ai/src/codex/connection.rs
  - native/talk-ai/src/codex/speech.rs
  - native/talk-ai/src/codex/task.rs
  - native/talk-ai/tests/codex_contract.rs
  - native/core/src/config/schema.rs
  - native/core/src/config/objects.rs
  - native/core/src/config/typed.rs
  - native/core/src/controller/talk_ai/codex.rs
  - native/core/tests/talk_ai_codex.rs
---
# ADR-043: Add Codex via local app-server over stdio as an asynchronous, opt-in Talk AI provider with human-gated approvals

[日本語版](#adr-043-ローカルのcodex-app-serverをstdio経由でつなぐ非同期のおしゃべりai接続先を追加する日本語版)

Decision owners: the repository maintainers
Related: [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-018](adr-018-talk-ai-through-external-services.md), [ADR-033](adr-033-llm-harness-translation.md), [ADR-042](adr-042-talk-ai-chatgpt-plan.md), [External interfaces](../spec/external-interfaces.md), Issue #3038 (designing a Codex-backed Talk AI provider for voice tasks)
Status: Accepted (2026-12-28). Decided by the repository maintainers on Issue #3038.

## 1. Context

This decision applies to the Rust backend crates and CPUI desktop application (`native/talk-ai`, `native/core`, `native/ui`) on Windows and Linux in the `rust-core` architecture (0.11.0 era).

ADR-018, Decision, item 1 (The app does not run conversation models itself) connects Talk AI to external conversation services while keeping consent, send indicators, capture bounds, and reliable stopping inside ASTAROT. ADR-042, Decision, item 2 (Run voice conversation as a turn-based cascade over the Responses API) added ChatGPT Plan as the fourth Talk AI provider using local speech recognition, the Responses API, and existing speech synthesis. However, ChatGPT Plan through the Responses API converses only; it cannot inspect a workspace, run commands, edit files, or hand back persistent work artifacts.

Users want to give voice instructions through ASTAROT's existing voice loop so that a local Codex session carries out multi-minute tasks (such as research, file editing, and command execution) under their own Codex subscription, narrates progress and completion by voice, and leaves the thread history accessible from Codex itself.

Checking `codex-cli 0.177.3` on Linux (2026-12-28) via `codex app-server --listen stdio://` and its generated protocol schema established four technical facts that shape this decision:

1. `codex app-server` speaks newline-delimited JSON-RPC 2.0 over `stdio://`, `unix://`, or `ws://`, exposing `initialize`, `account/read`, `account/rateLimits/read`, `thread/start`, `turn/start`, `turn/steer`, `turn/interrupt`, progress notifications, and bidirectional server-initiated approval and user-input requests.
2. Eligible OpenAI sessions can default `approvalsReviewer` to `auto_review` (subagent review) unless the client explicitly pins `approvalsReviewer` to `user`. Leaving automatic review enabled would allow voice-triggered tasks to bypass ASTAROT's human confirmation boundary.
3. Non-interactive `codex exec --json` has no bidirectional approval or mid-turn steering channel, whereas a shared daemon (`codex app-server proxy`) introduces cross-OS socket differences, startup assumptions, approval contention with other front ends, and ambiguous Stop All ownership.
4. `account/read` distinguishes `chatgpt` subscription accounts from `apiKey` billing and signed-out states, and `account/rateLimits/read` reports backend usage availability (`ordinaryUsageAllowed`), limit state, and reset timestamps.

## 2. Decision

We adopt a fifth Talk AI provider backed by a local Codex `app-server` under the following boundaries, leaving all existing Talk AI providers unchanged. Consistent with ADR-018, Decision, item 2 (This is not an exception to ADR-012), ASTAROT bundles no conversation model, agent runtime, or Codex binary; the user installs and signs into Codex through its official tools.

1. **Spawn `codex app-server` as an ASTAROT-owned stdio child process behind an abstract transport:**
   - The initial implementation launches `codex app-server --listen stdio://` as a child process per Talk AI session and owns its lifetime, terminating the child process tree immediately on Stop All or session stop.
   - The transport boundary is abstracted from the JSON-RPC protocol and task state machine so that connecting to a shared Codex daemon (`codex app-server proxy`) can be added later without rewriting task or speech logic.
   - Threads default to persistent storage (`ephemeral: false`) in the user's `$CODEX_HOME`, using one long-lived Codex thread per Talk AI session with an explicit operation to start a new thread.
2. **Enforce a read-only default permission profile and `untrusted` approval policy when editing is enabled:**
   - The default permission profile is Level 0: read-only sandbox with network access disabled.
   - Level 1 allows writing inside one user-chosen working folder with network access disabled, and requires both an explicit settings switch and per-start consent showing the target folder, permission profile, and audio output.
   - Full-access or auto-approve modes (`danger-full-access`, `approvalPolicy: "never"`, or bypass flags) are never offered through Talk AI.
   - Under Level 1, the approval policy is `untrusted`, so trusted read-only inspection runs without prompting while shell commands with side effects (including deletion and external commands) raise approval requests.
   - Every thread and turn pins `approvalsReviewer` to `user` so subagent auto-review cannot approve operations on the user's behalf.
3. **Keep external sending, purchasing, and deletion behind UI-only, single-use human confirmation:**
   - Four layers protect side effects: OS sandbox with network access disabled by default, `approvalsReviewer: "user"` with `untrusted` approval policy, non-overridable safety instructions instructing Codex to stop and ask before sending, purchasing, billing, deleting, or publishing, and strict approval UI handling.
   - Approvals (`accept`) require an explicit on-screen action (button or keyboard). Voice input during an approval wait is limited to declining, cancelling, or requesting that the summary be read aloud again.
   - ASTAROT only sends single-use `accept`, `decline`, or `cancel` responses to approval requests; it never sends session-wide or policy-amendment grants.
   - Secret user-input prompts (`isSecret: true`) reject voice input and accept on-screen entry only.
4. **Model tasks asynchronously with prioritized speech and local handling for status and cancellation:**
   - Beneath the existing session readiness state, each Codex task moves through an explicit asynchronous state model: `idle`, `accepted`, `running`, `needs_input` (sub-states for approval and user input), `done`, and `failed`.
   - Speech output uses the existing synthesis pipeline under a three-level priority queue (`Urgent` > `Result` > `Progress`), coalescing queued progress updates and never reading raw stack traces, full stderr, secrets, or long code blocks aloud.
   - While a task is running, status queries and cancel commands are handled locally immediately (`turn/interrupt` on cancel). Other follow-up utterances are sent to the active turn via `turn/steer` with a brief spoken confirmation (or held in a single-slot next-turn queue if the active turn cannot be steered).
   - Mute silences speech output without stopping the task; speech interruption stops only current playback; task cancellation stops the active turn while keeping the session ready; session stop and Stop All terminate the child process immediately.
5. **Default to push-to-talk or explicit send and enforce own-speech-only input:**
   - Push-to-talk (PTT) or explicit send (typed text or button) is the default input trigger for Codex tasks. Automatic dispatch from open-mic speech recognition is an explicit opt-in option to reduce accidental task launches from background speech or thinking aloud.
   - Consistent with ADR-033, Decision, item 4 (Own speech only) and ADR-042, Decision, item 2 (Run voice conversation as a turn-based cascade over the Responses API), only the user's own microphone speech and typed text are accepted; other speakers' audio and screen OCR text are never forwarded, and proxy conversation is mutually exclusive.
   - Screen attachment is limited to explicit single-shot capture per user action (refused while speech output is shared to a virtual microphone), and conversation text, command arguments, images, and credentials are never written to logs.
6. **Delegate authentication to Codex, strip `OPENAI_API_KEY` from the child environment, and block pay-per-token billing by default:**
   - ASTAROT never implements Codex OAuth or reads, parses, stores, or proxies Codex credential files (matching ADR-033, Decision, item 1 (Primary path and experimental path)).
   - The child `codex app-server` process starts with a cleared, allowlisted host environment that explicitly removes `OPENAI_API_KEY` and other pay-per-token API keys so Codex cannot silently bill an API key from the host environment.
   - On session start, ASTAROT inspects `account/read` and `account/rateLimits/read`. If Codex is not signed in, or if `account/read` reports `apiKey` billing rather than a subscription account, ASTAROT refuses to start the session and informs the user by voice and UI.
   - On quota exhaustion or rate limits, ASTAROT stops immediately with zero automatic retries and zero fallback to paid providers, surfaces any known reset time by voice, and never infers quota recovery when `ordinaryUsageAllowed` is absent. Every failure mode (missing binary, startup/version failure, sign-in required, API key mode, quota limit, invalid folder, task failure, disconnect, muted/unavailable TTS) produces an understandable spoken or on-screen outcome.
7. **Gate the provider behind an independent experimental feature flag and two-stage consent:**
   - Codex Talk AI requires both the existing `talk_ai_conversation` experimental feature and its own independent `talk_ai_codex` flag (default `false`), isolating workspace-capable tasks from conversation-only Talk AI users.
   - Enabling and using Codex Talk AI additionally requires explicit persistent consent (`TALK_AI_CODEX_CONSENT`, default `false`) plus the per-start confirmation dialog naming the working folder, permission profile, and audio output.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Shared daemon (`codex app-server proxy`) as initial transport | Connect Talk AI to a pre-running local Codex control socket from the start | Introduces OS differences between Unix sockets and Windows pipes, fails when no daemon is running, risks approval contention with other Codex front ends, and prevents Stop All from terminating the server safely without disrupting unrelated Codex work |
| `codex exec --json` and `codex exec resume` | Launch one non-interactive Codex CLI process per user utterance | Provides no bidirectional approval callback or `turn/steer` support, so it cannot enforce human confirmation boundaries or handle mid-task follow-up utterances |
| OS UI automation bridge to the Codex desktop app | Drive the Codex desktop window through accessibility or screen scraping | Fragile across OS and UI updates, unusable during VR sessions or focus changes, and cannot provide structured approval or quota checks |
| Level 1 (`workspace-write`) as default permission profile | Allow file edits in the selected folder out of the box | Creates unnecessary risk of accidental file modification on a user's first voice test before they opt into editing |
| `approvalPolicy: "on-request"` under Level 1 | Rely on instructions rather than `untrusted` command gating to stop in-workspace deletion | Leaves room for model instruction drift to run destructive shell commands inside the workspace without raising an approval prompt |
| Voice-only approval confirmation | Allow spoken phrases to send `accept` for approval requests | ASR misrecognition or ambient speech could approve command execution or side effects without deliberate visual verification |
| Queue-only follow-up utterances (no `turn/steer`) | Hold all mid-task utterances until the active turn completes | Prevents steering long-running tasks mid-flight and forces users to cancel and restart work for minor course corrections |
| Open-mic auto-dispatch as default | Dispatch every finalized microphone transcript as a Codex task | Thinking aloud or ambient speech would launch unintended tasks, side effects, and quota consumption |
| Allow `apiKey` billing when signed in | Permit sessions even when `account/read` reports API key mode | Risks unexpected pay-per-token charges for users who expect subscription usage, contradicting ADR-042's no-silent-billing principle |
| Reuse `talk_ai_conversation` without a separate flag | Control Codex Talk AI only via consent under the general Talk AI switch | Exposes PC-operating task capabilities to users who only opted into voice conversation |

## 4. Consequences

- Users gain voice-driven, multi-minute task execution backed by their local Codex installation and subscription while keeping ASTAROT's audio routing, mute, Stop All, and human confirmation guarantees intact.
- Because `codex app-server` is marked experimental upstream, protocol drift across Codex CLI versions is a recurring maintenance risk; automated protocol contract tests against the wire schema and explicit handshake/version error handling mitigate silent breakage.
- Requiring UI interaction for approval confirmation trades away pure hands-free approval in exchange for strong protection against ASR-triggered execution.
- Because the child process runs per session rather than sharing a live daemon, artifacts and threads persist in `$CODEX_HOME` for the Codex app and CLI, though real-time UI refresh inside a separate Codex desktop window depends on the Codex app's own reload behavior until an optional shared-daemon transport is added.
- No new third-party dependencies, conversation models, or bundled runtimes are added to ASTAROT packages.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Protocol wire contract | Session handshake (`initialize` / `initialized`), `account/read` billing detection (`chatgpt` vs `apiKey` vs signed-out), `account/rateLimits/read`, `thread/start` with pinned `approvalsReviewer: "user"`, `turn/start`, `turn/steer`, `turn/interrupt`, bidirectional `requestApproval` and `requestUserInput` round-trips, progress/completion/failure notifications, and `OPENAI_API_KEY` stripping | Automated contract tests against a mock stdio child process (`native/talk-ai/tests/codex_contract.rs`), plus an opt-in live handshake test against a local `codex` binary when installed |
| Settings and opt-in defaults | `EXPERIMENTAL_FEATURES.talk_ai_codex` and `TALK_AI_CODEX_CONSENT` default to `false`, require `talk_ai_conversation` to be enabled, and appear in the generated config reference | Automated config unit/integration tests and spec catalog verification (`native/core/tests/spec_catalog.rs`, `docs/spec/reference/config-keys.md`) |
| Core runtime, safety layers, and audio queue | Read-only default, `untrusted` approval policy in Level 1, single-use approvals only, Speaker/OCR exclusion, single-shot screen capture refusal on shared output, zero-retry/zero-paid-fallback quota halt, and immediate child termination on Stop All | Automated core integration tests against a mock `codex app-server` in the core implementation stage |
| End-to-end live verification | Real Codex CLI, real subscription account, live microphone-to-TTS progress and completion narration, approval card flow, and Stop All process cleanup on Linux and Windows | Manual real-machine checks by maintainers before releasing the provider |

## 6. Revisit triggers

- Codex stabilizes `app-server` protocol versions or changes `approvalsReviewer`, `SandboxPolicy`, `AskForApproval`, `account/read`, or `account/rateLimits/read` semantics.
- Users demonstrate a strong need for live real-time synchronization with an open Codex desktop window, motivating the Phase 2 shared-daemon transport behind the transport abstraction.
- Users request an explicit opt-in switch to allow `apiKey` billing mode in Codex Talk AI after seeing a dedicated pay-per-token warning.
- Real-machine VR usage shows that approval confirmation needs an in-VR explicit confirmation surface (such as VR overlay buttons) in addition to the desktop CPUI card.

## 7. Open questions

- None for the architectural decisions. All eight design choices were finalized by the repository maintainers on 2026-12-28 (Issue #3038). Exact CPUI layout details, notification wording, and Phase 2 shared-daemon evaluation will be settled during the corresponding implementation issues linked from Issue #3038.

---

# ADR-043: ローカルのcodex app-serverをstdio経由でつなぐ非同期のおしゃべりAI接続先を追加する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-012](adr-012-audio-ai-runtime-consolidation.md)、[ADR-018](adr-018-talk-ai-through-external-services.md)、[ADR-033](adr-033-llm-harness-translation.md)、[ADR-042](adr-042-talk-ai-chatgpt-plan.md)、[外部インターフェース](../spec/external-interfaces.md)、Issue #3038（音声指示をローカルのCodexセッションへ渡すおしゃべりAI接続先の設計）
Status: 採用（2026-12-28）。Issue #3038に対するリポジトリ保守担当者の判断で確定した。

## 1. Context（背景）

この判断は`rust-core`構成（0.11.0世代）のWindowsおよびLinuxで動くRustのバックエンドクレートとCPUIデスクトップアプリ（`native/talk-ai`、`native/core`、`native/ui`）を対象とします。

ADR-018のDecision項1（アプリは、対話のモデルを自分では動かさない）は、おしゃべりAIを外部の対話サービスへ接続し、同意、送信中の表示、画面送信量の制御、確実な停止をASTAROT側で受け持つ方針を定めました。ADR-042のDecision項2（音声会話はResponses APIを使ったターン制カスケード構成とする）では、ローカル音声認識、Responses API、既存の読み上げを組み合わせた第4の接続先としてChatGPTプランを追加しました。しかしResponses APIによるChatGPTプランは会話専用であり、作業フォルダーの調査、コマンド実行、ファイル編集、成果物の保存は行えません。

利用者からはASTAROT既存の音声ループから声で指示を出し、ローカルのCodexセッションへ数分規模の作業（調査、ファイル編集、コマンド実行など）をサブスクリプション枠で任せて進捗と完了報告を声で受け取り、履歴と成果物をCodex側にも残したいという要望があります。

2026-12-28にLinux上の`codex-cli 0.177.3`で`codex app-server --listen stdio://`の実疎通と生成スキーマを確認したところ、設計を左右する4つの技術的事実が分かりました。

1. `codex app-server`は`stdio://`、`unix://`、`ws://`上で改行区切りのJSON-RPC 2.0を話し、`initialize`、`account/read`、`account/rateLimits/read`、`thread/start`、`turn/start`、`turn/steer`、`turn/interrupt`、進捗通知、およびサーバー起点の承認・入力要求を提供します。
2. 対象のOpenAIセッションではクライアントが明示指定しないかぎり`approvalsReviewer`が既定で`auto_review`（サブエージェントによる自動承認）になり得ます。このままでは音声起点の作業がASTAROTの人間確認境界をすり抜けるおそれがあります。
3. 非対話の`codex exec --json`には双方向の承認コールバックも実行中ターンへの追記（`turn/steer`）もありません。一方、共有デーモン接続（`codex app-server proxy`）はOSごとのソケット差、事前起動の前提、ほかのフロントエンドとの承認競合、Stop All時の停止責任の曖昧さを招きます。
4. `account/read`は`chatgpt`サブスクリプションと`apiKey`課金と未サインインを区別でき、`account/rateLimits/read`は通常利用可否（`ordinaryUsageAllowed`）、上限到達状態、リセット時刻を返します。

## 2. Decision（決定）

既存のおしゃべりAI接続先とその振る舞いは変えず、次の7つの境界のもとでローカルの`codex app-server`につながる第5のおしゃべりAI接続先を採用します。ADR-018のDecision項2（これはADR-012の例外ではない）と同じく、ASTAROTは対話モデル、エージェントランタイム、Codexバイナリを同梱しません。Codexの導入とサインインは利用者が公式経路で行います。

1. **ASTAROTが所有する子プロセスとして`codex app-server`をstdio起動し、トランスポート層を抽象化する:**
   - 初版はセッションごとに`codex app-server --listen stdio://`を子プロセスとして起動して寿命を所有し、セッション停止時とStop All時に子プロセスツリーを即座に終了します。
   - JSON-RPCプロトコルとタスク状態機械からトランスポート層を分離し、共有デーモン接続（`codex app-server proxy`）を後続段階で追加するときもタスクや音声の制御を書き換えずに済む構成にします。
   - スレッドは利用者の`$CODEX_HOME`に永続化し（`ephemeral: false`）、1つのおしゃべりAIセッションにつき1本の長寿命スレッドを続けます。話題を切り替えるための明示操作も用意します。
2. **既定の権限を読み取り専用にし、編集許可時の承認ポリシーを`untrusted`へ固定する:**
   - 既定の権限プロファイルはLevel 0（読み取り専用サンドボックス、ネットワーク無効）とします。
   - Level 1は利用者が選んだ1つの作業フォルダー内だけ書き込みを許しネットワークは無効のままにします。Level 1への切り替えには設定での明示選択と、作業フォルダー、権限プロファイル、音声出力先を示す開始ごとの同意を必須にします。
   - フル権限や無確認モード（`danger-full-access`、`approvalPolicy: "never"`、バイパスフラグ）はおしゃべりAIから一切提供しません。
   - Level 1の承認ポリシーは`untrusted`とします。信頼済みの読み取り調査は確認なしで進めつつ、削除や外部コマンドを含む副作用のあるシェル実行では必ず承認要求が上がるようにするためです。
   - すべてのスレッドとターンで`approvalsReviewer`を`user`に固定し、サブエージェントによる自動承認を無効にします。
3. **送信、購入、削除を画面操作かつ単発の人間の確認の後ろに置く:**
   - 副作用は4層で防ぎます。既定でネットワークを遮断するOSサンドボックス、`approvalsReviewer: "user"`と`untrusted`承認ポリシー、送信・購入・課金・削除・公開の前に必ず止まって確認を求める上書き不可の安全指示、および承認UIの厳格な制限です。
   - 承認の確定（`accept`）は画面上の明示操作（ボタンまたはキーボード）だけで受け付けます。承認待ちの間の音声入力は却下、キャンセル、内容の再読み上げに限ります。
   - ASTAROTが承認要求へ返す応答は単発の`accept`、`decline`、`cancel`のみとします。セッション継続許可やポリシー緩和の応答は送りません。
   - 秘密情報の入力要求（`isSecret: true`）では音声入力を拒否し、画面入力だけを許可します。
4. **非同期のタスク状態モデルと優先度付き音声出力を持ち、進捗確認と中断はローカルで即時処理する:**
   - 既存のセッション準備状態の下に、独立した非同期タスク状態（`idle`、`accepted`、`running`、承認待ちと質問待ちの2種を持つ`needs_input`、`done`、`failed`）を置きます。
   - 音声出力は既存の読み上げ経路を使い、3段階の優先度キュー（`Urgent` > `Result` > `Progress`）で進捗の溜まりを防ぎます。スタックトレース、生の標準エラー、秘密情報、長いコードブロックは読み上げません。
   - タスク実行中の進捗確認と中断指示はローカルで即時処理し、中断時は`turn/interrupt`を送ります。それ以外の追加発話は`turn/steer`で実行中ターンへ即追記して短く復唱します。ステアできない段階では次ターン予約キュー（上限1件）へ退避します。
   - ミュートはタスクを止めずに音声出力だけを無音にします。読み上げ停止は再生中の音声だけを止め、タスク中断は実行中ターンだけを止めてセッションを維持し、セッション停止とStop Allは子プロセスを即座に終了します。
5. **音声入力トリガーの既定をプッシュトゥトークまたは明示送信とし、本人の発話だけを受け付ける:**
   - Codex接続先ではプッシュトゥトーク（PTT）または明示送信（テキスト入力やボタン操作）を既定とします。常時開放の音声認識からの自動投入は明示オプションとし、独り言や周囲音による誤起動とクォータ消費を防ぎます。
   - ADR-033のDecision項4（自分の発言のみ対象）およびADR-042のDecision項2（音声会話はResponses APIを使ったターン制カスケード構成とする）とそろえ、受け付けるのは利用者本人のマイク発話とテキスト入力に限ります。他人の音声と画面OCRは一切渡さず、代理会話モードとも排他にします。
   - 画面添付は明示操作ごとの単発1枚取り込みに限ります。回答音声を仮想マイクへ共有している間は画面取り込みを拒否します。発話内容、コマンド引数、画像、資格情報はログに書き出しません。
6. **認証をCodexの公式経路へ委譲し、子プロセスの環境変数から`OPENAI_API_KEY`を除去してAPIキー課金を既定で拒否する:**
   - ASTAROTはCodexのOAuthを実装せず、Codexの認証ファイルを読み取り、解析、保存、中継しません（ADR-033のDecision項1（本命経路と実験的経路の二本立て）と整合）。
   - 子プロセス`codex app-server`は環境変数をいったん空にして許可リストの変数だけを渡し、`OPENAI_API_KEY`などの従量課金APIキーを明示的に除去します。ホスト環境に残ったAPIキーで意図せず従量課金される経路を断つためです。
   - セッション開始時に`account/read`と`account/rateLimits/read`を確認します。未サインインのとき、または`account/read`がサブスクリプションではなく`apiKey`課金を返したときは開始を拒否し、声と画面で利用者へ知らせます。
   - クォータ枯渇やレート制限では自動再試行0回かつ課金接続先へのフォールバック0回で即座に停止し、リセット時刻が分かる場合は声で案内します。`ordinaryUsageAllowed`が欠けているときに残量から回復を推測しません。未導入、起動・版非互換、未サインイン、APIキー課金、クォータ上限、作業フォルダー不正、タスク失敗、切断、読み上げ無効の各失敗モードに、声または画面で分かる結果を返します。
7. **独立した実験的機能フラグと二段の同意で隔離する:**
   - CodexおしゃべりAIの利用には既存の`talk_ai_conversation`に加えて独立フラグ`talk_ai_codex`（既定オフ）の有効化を必須とし、会話だけを使う利用者へPC操作経路が露出しないようにします。
   - さらにCodex固有の永続同意キー（`TALK_AI_CODEX_CONSENT`、既定オフ）と、作業フォルダー、権限プロファイル、音声出力先を明示する開始ごとの確認ダイアログの二段同意を必須にします。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 初版から共有デーモン（`codex app-server proxy`）を主経路にする | 起動済みのローカルCodex制御ソケットへ最初から接続する | UnixソケットとWindows名前付きパイプの差、デーモン未起動時の扱い、ほかのCodexフロントエンドとの承認競合、Stop All時に無関係なCodex作業を巻き込まない終了制御の難しさがあるため |
| `codex exec --json`と`codex exec resume`を使う | 発話ごとに非対話のCodex CLIプロセスを起動する | 双方向の承認コールバックも`turn/steer`も持たないため、人間確認境界と実行中の追加指示を満たせないため |
| CodexデスクトップアプリのOS UI自動操作ブリッジ | アクセシビリティや画面読み取りでCodexアプリを操作する | OSや画面更新で壊れやすく、VR利用時やフォーカス喪失で破綻し、承認やクォータの構造化取得もできないため |
| 既定の権限をLevel 1（`workspace-write`）にする | 選んだフォルダーへのファイル編集を最初から許可する | 初めて声で試す段階で意図せずファイルが書き換わるリスクを避けるため |
| Level 1の承認ポリシーを`on-request`にする | 作業フォルダー内の削除抑止を主に安全指示へ任せる | モデルが指示から外れたときに作業フォルダー内の削除コマンドが確認なしで走る余地が残るため |
| 承認要求を音声だけで許可できるようにする | 特定フレーズの発話で`accept`を送る | 音声認識の誤認識や周囲の声で意図せずコマンド実行が承認される事故を防ぐため |
| 実行中の追加発話を完了後キューのみにする（`turn/steer`を使わない） | タスク終了まで追加指示をすべて待機させる | 長時間タスクの軌道修正に毎回中断とやり直しが必要になり、音声操作の負担が増えるため |
| 常時開放マイクからの自動投入を既定にする | マイクの確定文をそのままCodexタスクへ渡す | 独り言や相槌でPC操作タスクが起動し、副作用とクォータ消費が大きくなるため |
| `apiKey`課金モードでもサインイン済みなら通す | `account/read`が`apiKey`を返しても開始を許可する | サブスクリプション枠のつもりで使って従量課金が発生する事故を防げず、ADR-042の原則とも食い違うため |
| 独立フラグを設けず`talk_ai_conversation`だけで制御する | 既存の会話用実験的機能フラグと同意キーだけで切り分ける | 会話専用のおしゃべりAI利用者へPC操作を伴う接続先が露出するため |

## 4. Consequences（影響）

- 利用者はASTAROTの音声経路、ミュート、Stop All、人間確認の境界を保ったまま、ローカルのCodexとサブスクリプション枠で数分規模の作業を声で進められます。
- `codex app-server`は上流で実験的扱いであり、Codex CLIの版上げに伴うプロトコル変化のリスクが残ります。ワイヤー契約の自動テストと開始時のハンドシェイク・版非互換エラーで、気づかない破損を抑えます。
- 承認確定を画面操作に限定するため完全なハンズフリー承認はできませんが、音声誤認識による意図しない実行を構造的に防げます。
- 子プロセス起動方式では履歴と成果物が`$CODEX_HOME`に残りCodexアプリやCLIから開けます。別ウィンドウのCodexアプリ側のリアルタイム描画はアプリ側の再読込挙動に依存し、即時同期が必要な場合は後続段階で共有デーモントランスポートを評価します。
- ASTAROTの配布パッケージに新しい外部依存、対話モデル、ランタイムは増えません。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| プロトコル契約 | 開始ハンドシェイク（`initialize`と`initialized`）、`account/read`による課金種別検知（`chatgpt`、`apiKey`、未サインイン）、`account/rateLimits/read`、`approvalsReviewer: "user"`を固定した`thread/start`、`turn/start`、`turn/steer`、`turn/interrupt`、双方向の`requestApproval`と`requestUserInput`往復、進捗・完了・失敗通知、および`OPENAI_API_KEY`除去 | モックstdio子プロセスに対する自動契約テスト（`native/talk-ai/tests/codex_contract.rs`）と、ローカルに`codex`がある環境向けの任意の実物ハンドシェイク確認 |
| 設定と既定オフ | `EXPERIMENTAL_FEATURES.talk_ai_codex`と`TALK_AI_CODEX_CONSENT`が既定オフであること、`talk_ai_conversation`オフ時は無効扱いになること、生成された設定キー一覧へ載ること | 設定の単体・結合テストと仕様カタログ検査（`native/core/tests/spec_catalog.rs`、`docs/spec/reference/config-keys.md`） |
| 中核ランタイム、安全層、音声キュー | Level 0既定、Level 1の`untrusted`承認ポリシー、単発承認のみ、Speaker・OCR遮断、仮想マイク共有時の画面添付拒否、クォータ上限時の再試行0回・課金フォールバック0回、Stop All時の子プロセス即時終了 | 中核実装段階でモック`codex app-server`に対する結合テストを追加して検証 |
| 実機での通しの確認 | 実物のCodex CLIとサブスクリプションアカウント、実マイク〜TTSの進捗・完了読み上げ、承認カード操作、LinuxおよびWindowsでのStop All子プロセス終了 | 接続先の公開前に保守担当者が実機で確認する |

## 6. Revisit triggers（見直す条件）

- Codexが`app-server`のプロトコル版を安定化させたとき、または`approvalsReviewer`、`SandboxPolicy`、`AskForApproval`、`account/read`、`account/rateLimits/read`の仕様を変えたとき。
- 開いているCodexデスクトップアプリとのリアルタイム同期に対する強い需要が確認され、抽象化したトランスポート層へ共有デーモン接続を追加するとき。
- 専用の従量課金警告を経たうえで、`apiKey`課金モードを明示オプションとして許可したい需要が出たとき。
- VR利用時の実機確認で、デスクトップのCPUI承認カードに加えてVRオーバーレイ上の明示承認ボタンが必要と分かったとき。

## 7. 未決のこと

- 設計判断として未決の項目はありません。8件の設計判断は2026-12-28にリポジトリ保守担当者の判断（Issue #3038）で確定しました。CPUI画面の細部レイアウト、通知文言、およびPhase 2の共有デーモン接続の評価は、Issue #3038から切り出す後続の実装Issueで決めます。
