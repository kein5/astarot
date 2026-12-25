---
date: 2026-12-26
status: accepted
era: rust-core
validity: current
implementation_status: implemented
implementation_checked: 2026-12-26
evidence:
  - docs/adr/adr-029-llm-harness-translation.md
  - native/translation/src/prompt.rs
  - native/translation/src/siwc.rs
  - native/translation/src/cli.rs
  - native/core/src/controller/translation_siwc.rs
  - native/core/src/controller/translation_cli.rs
  - native/ui/src/translation_page.rs
---
# ADR-029: Use Sign in with ChatGPT for direct subscription translation and isolate external CLI translation as an experimental opt-in provider

[日本語版](#adr-029-サブスクリプション翻訳にsign-in-with-chatgpt直接接続を採用し外部cli翻訳を実験的機能として隔離する日本語版)

Decision owners: the repository maintainers
Related: [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-013](adr-013-secret-store.md), [ADR-015](adr-015-translation-llm-runtime-exception.md), [ADR-023](adr-023-final-text-plugins.md), [External interfaces](../spec/external-interfaces.md)

## 1. Context

This decision applies to the Rust core and CPUI desktop application (`native/core`, `native/translation`, `native/ui`) on Windows and Linux.

Users asked to use their existing LLM subscription plans (such as ChatGPT plans or local coding CLIs) for VRChat translation without managing separate pay-per-token API keys. Evaluating available subscription pathways surfaced three constraints:

1. Calling an agentic CLI harness per utterance adds startup and system-prompt overhead (roughly 17,300 to 18,300 input tokens and a short-sentence median latency of 3.86 seconds in Codex CLI benchmarks), whereas OpenAI exposes Sign in with ChatGPT (SIWC) for direct `POST /v1/responses` calls using a user's ChatGPT plan quota.
2. Service terms differ materially across providers: OpenAI's SIWC path targets the signed-in user's own utterances; Antigravity CLI (`agy`) FAQ explicitly prohibits repurposing the CLI as a third-party inference backend; and third-party CLIs manage their own local login state that ASTAROT must not read, store, or proxy.
3. Passing untrusted text to an LLM or CLI harness creates prompt-injection and unintended tool-execution risks if users can override the safety boundary or if other people's speech (`Speaker`, `Ocr`) is fed automatically.

## 2. Decision

We adopt five boundaries for LLM subscription and harness translation:

1. **Primary path (ChatGPT Plan direct connection via SIWC) and experimental path (generic external CLI):**
   - Implement `ChatGPT_Plan` using Sign in with ChatGPT (OAuth 2.0 + PKCE `S256`, loopback callback on `127.0.0.1`, JWKS signature verification for ID tokens, `chatgpt.tokens.use.direct` scope verification, OS credential store only via `CHATGPT_PLAN_TOKENS`, `POST /v1/responses` with `store: false`, `stream: true`, `reasoning.effort: "low"`, and zero automatic retries).
   - Provide `External_CLI` as a separate opt-in experimental provider gated behind `EXPERIMENTAL_FEATURES.external_cli_translation` (default `false`) and explicit user consent (`consent_confirmed`). ASTAROT never reads, stores, or proxies CLI OAuth tokens.
2. **Exclude `agy` (Antigravity CLI) from official presets:**
   - Official presets are limited to `codex` (Codex CLI), `claude` (Claude Code, never passing `--bare`), and generic `custom`. Configuration validation rejects `agy`.
3. **Two-layer custom prompt inheritance with a fixed safety wrapper:**
   - Common instructions live in `LLM_TRANSLATION_INSTRUCTIONS` (single line, up to 500 characters) and individual `core.translate` workflow nodes may override them via `translationInstructions`.
   - `prompt::harness_prompt` enforces an immutable safety wrapper (no tool calls, no shell or file access, translation-only output, non-colliding `<source_text>` delimiters) that user instructions cannot remove or weaken.
4. **Own speech only (`Mic` and `Chat`):**
   - Both `ChatGPT_Plan` and `External_CLI` strictly translate only `TextSource::Mic` and `TextSource::Chat`. `Speaker` and `Ocr` are blocked before any network request or child process spawn.
5. **First version runs one isolated process per translation for `External_CLI`:**
   - Each external CLI translation starts one short-lived process in a fresh empty temporary directory with a minimal environment allowlist, prompt on stdin only, process-group/seccomp/Job-Object isolation, concurrency limit (2), configurable timeout (5 to 60 seconds, default 15 seconds), immediate Stop All termination, and tool-call rejection.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| CLI-only for ChatGPT plans | Always spawn Codex CLI instead of implementing SIWC | Adds roughly 17k–18k harness tokens and extra startup latency per utterance and depends on an external CLI install |
| Include `agy` as an official preset | Ship a built-in Antigravity CLI preset alongside Codex and Claude | Conflicts with Antigravity FAQ terms prohibiting use as a third-party inference backend |
| Persistent resident CLI daemon in v1 | Keep `codex app-server` or similar process alive across utterances | Increases lifecycle, crash-recovery, and isolation complexity before real usage validates demand |
| Allow translating `Speaker` and `Ocr` | Feed other people's speech and screen OCR into subscription/CLI providers | Expands prompt-injection attack surface from untrusted third-party input and risks rapid quota exhaustion |
| Reuse `core.plugin` (ADR-023) | Implement external CLI translation as a final-text plugin | Final-text plugins have a 2-second timeout and run after translation rather than acting as a translation engine with language pairs |

## 4. Consequences

- Users with a ChatGPT subscription can translate their own speech directly without a separate API key, with tokens isolated in the OS credential store.
- Power users who opt in to `external_cli_translation` can experiment with local CLIs under strict process and environment isolation without ASTAROT handling third-party CLI credentials.
- Excluding `Speaker` and `Ocr` limits subscription and CLI translation to outgoing speech; incoming speech continues to use local translation or standard API engines.
- One-process-per-translation keeps isolation simple and predictable in v1 at the cost of per-utterance CLI startup overhead.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Prompt safety and 2-layer inheritance | Fixed safety wrapper stays intact, breakout tags are neutralized, per-node instructions override common default | `cargo test -p astarot-translation`, `cargo test -p astarot-core --test translation` |
| SIWC auth, storage, and quota guards | PKCE, JWKS verification, scope check, OS secret store only, own-speech-only, 429 halt, 503 credential preservation, Stop All cancel | `cargo test -p astarot-core --test translation_siwc` |
| External CLI isolation and preset policy | `agy` rejected, empty cwd, minimal env, stdin-only prompt, Codex early return, tool-call abort, Speaker/OCR zero spawns, Stop All kill | `cargo test -p astarot-core --test translation_cli` |
| UI gating and text gates | ChatGPT Plan consent/controls, External CLI hidden while experimental switch is off, presets exclude `agy`, bilingual locales match | `cargo test -p astarot-ui`, `python tools/dev.py check --scope text` |

## 6. Revisit triggers

- OpenAI changes Sign in with ChatGPT endpoints, scopes, or Responses API requirements.
- Real-world usage of `External_CLI` shows strong demand for lower latency that justifies adding a persistent server protocol with equivalent isolation.
- A workflow sharing review decides whether per-node `translationInstructions` should be included in exported workflow files (`share.rs`).

## 7. Open questions

- Whether `share.rs` should remain excluding per-node `translationInstructions` by default or offer an explicit opt-in export toggle.

---

# ADR-029: サブスクリプション翻訳にSign in with ChatGPT直接接続を採用し外部CLI翻訳を実験的機能として隔離する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-013](adr-013-secret-store.md), [ADR-015](adr-015-translation-llm-runtime-exception.md), [ADR-023](adr-023-final-text-plugins.md), [外部インターフェース](../spec/external-interfaces.md)

## 1. Context（背景）

この判断は、Windows と Linux 上の Rust 中核および CPUI デスクトップアプリ（`native/core`、`native/translation`、`native/ui`）を対象とします。

従量課金の API キーを別途管理せず、既存の LLM サブスクリプション枠（ChatGPT プランやローカルのコーディング CLI など）を VRChat の翻訳に使いたいという要望がありました。利用可能な経路を検証した結果、次の 3 つの制約が明らかになりました。

1. 発話ごとにエージェント型 CLI ハーネスを起動すると、起動コストとシステムプロンプトの負荷（Codex CLI 実測で 1 回あたり約 17,300〜18,300 入力トークン、短文中央値 3.86 秒）が発生します。一方、OpenAI は ChatGPT プラン枠から `POST /v1/responses` を直接呼べる Sign in with ChatGPT（SIWC）を提供しています。
2. サービスごとの規約に明確な差があります。OpenAI の SIWC 経路はサインイン本人の発話を想定しています。Antigravity CLI（`agy`）の FAQ は第三者アプリの推論バックエンドとしての転用を明示的に禁止しています。また外部 CLI の認証状態は各 CLI 側で管理されており、ASTAROT が読み取り・保存・中継してはなりません。
3. 信頼できない入力を LLM や CLI ハーネスに渡す際、利用者が安全境界を外せたり、相手の発言（`Speaker`・`Ocr`）を自動投入したりすると、プロンプトインジェクションや意図しないツール実行のリスクが高まります。

## 2. Decision（決定）

LLM サブスクリプションおよびハーネス翻訳について、次の 5 つの境界を定めます。

1. **本命経路（SIWC による ChatGPT プラン直接接続）と実験的経路（汎用外部 CLI）の二本立て:**
   - `ChatGPT_Plan` を Sign in with ChatGPT（OAuth 2.0 + PKCE `S256`、`127.0.0.1` ループバックコールバック、JWKS による ID トークン署名検証、`chatgpt.tokens.use.direct` スコープ確認、`CHATGPT_PLAN_TOKENS` による OS 認証情報ストア専用保存、`store: false`・`stream: true`・`reasoning.effort: "low"` の `POST /v1/responses`、自動リトライなし）として実装します。
   - `External_CLI` は `EXPERIMENTAL_FEATURES.external_cli_translation`（既定オフ）と明示的同意（`consent_confirmed`）の両方を必須とする実験的機能として隔離します。ASTAROT は CLI の OAuth トークンを読み取り・保存・中継しません。
2. **公式プリセットから `agy`（Antigravity CLI）を除外:**
   - 公式プリセットは `codex`（Codex CLI）、`claude`（Claude Code、`--bare` は送らない）、汎用 `custom` の 3 種のみとし、`agy` は設定検証で拒否します。
3. **2 層継承カスタムプロンプトと固定安全ラッパー:**
   - 共通の追加指示を `LLM_TRANSLATION_INSTRUCTIONS`（1 行・最大 500 文字）に置き、個別の `core.translate` ノードの `translationInstructions` で上書きできます。
   - `prompt::harness_prompt` が固定の安全ラッパー（ツール実行禁止、シェルやファイル操作禁止、訳文のみ出力、衝突回避付き `<source_text>` 区切り）を強制し、利用者の指示で外したり弱めたりできないようにします。
4. **自分の発言のみ対象（`Mic` と `Chat` のみ）:**
   - `ChatGPT_Plan` と `External_CLI` の両方で、翻訳対象を `TextSource::Mic` と `TextSource::Chat` に限定します。`Speaker` と `Ocr` はネットワーク通信や子プロセス起動の前に遮断します。
5. **`External_CLI` の初版は 1 翻訳 = 1 プロセスで隔離実行:**
   - 翻訳ごとに空の一時ディレクトリと最小環境変数ホワイトリストで短命プロセスを 1 つ起動し、プロンプトは標準入力のみから渡します。プロセスグループ・seccomp・Job Object による隔離、同時実行数上限（2）、タイムアウト（5〜60 秒、既定 15 秒）、Stop All 即時終了、ツール呼び出し拒否を適用します。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| ChatGPT プランも CLI のみで対応 | SIWC を実装せず常に Codex CLI を起動する | 発話ごとに約 1.7 万〜1.8 万トークンと起動遅延が乗り、外部 CLI の導入も必須になるため |
| `agy` を公式プリセットに含める | Codex や Claude と並べて Antigravity CLI プリセットを用意する | 第三者アプリの推論バックエンド転用を禁じる Antigravity FAQ の規約に反するため |
| 初版から常駐 CLI デーモンを採用 | `codex app-server` 等を発話間で常駐させる | 実際の利用需要を確かめる前に寿命管理・障害復旧・隔離の複雑さが大きく増えるため |
| `Speaker` や `Ocr` も翻訳対象にする | 相手の発言や画面読み取りをサブスクリプション／CLI に流す | 第三者入力によるプロンプトインジェクション面が広がり、利用枠も急消費するため |
| 確定文プラグイン（ADR-023）を流用 | 外部 CLI 翻訳を確定文プラグインとして実装する | 確定文プラグインは 2 秒タイムアウトで翻訳後に動き、言語ペアを持つ翻訳エンジンではないため |

## 4. Consequences（影響）

- ChatGPT プランの契約者は別途 API キーを用意せずに自分の発言を直接翻訳でき、トークンも OS 認証情報ストアに隔離されます。
- `external_cli_translation` を明示的にオンにした利用者は、ASTAROT に認証情報を渡さずに厳格なプロセス・環境隔離のもとでローカル CLI 翻訳を試せます。
- `Speaker` と `Ocr` を対象外とするため、相手の発言の翻訳にはローカル翻訳や通常の API エンジンを引き続き使います。
- 初版の 1 翻訳 = 1 プロセス方式は隔離と後始末が単純で確実な一方、発話ごとの CLI 起動時間がかかります。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| プロンプト安全境界と 2 層継承 | 固定安全ラッパーの維持、区切りタグ衝突回避、ノード個別上書き | `cargo test -p astarot-translation`、`cargo test -p astarot-core --test translation` |
| SIWC 認証・保存・利用枠制御 | PKCE、JWKS 検証、スコープ確認、OS ストア専用保存、自分発言限定、429 停止、503 保持、Stop All キャンセル | `cargo test -p astarot-core --test translation_siwc` |
| 外部 CLI 隔離とプリセット方針 | `agy` 拒否、空 cwd、最小環境変数、stdin 専用、Codex 即時返却、ツール呼び出し遮断、Speaker/OCR 非起動、Stop All 終了 | `cargo test -p astarot-core --test translation_cli` |
| UI ゲートとテキスト検査 | ChatGPT プラン同意・操作、実験的機能オフ時の外部 CLI 非表示、`agy` 除外、日英ロケール一致 | `cargo test -p astarot-ui`、`python tools/dev.py check --scope text` |

## 6. Revisit triggers（見直す条件）

- OpenAI が Sign in with ChatGPT のエンドポイント、スコープ、または Responses API の要件を変更したとき。
- `External_CLI` の実利用で低遅延化の需要が高く、同等の隔離を保った常駐サーバー方式の追加が正当化されたとき。
- ワークフロー共有（`share.rs`）でノード個別の `translationInstructions` を含めるかどうかの判断を更新するとき。

## 7. 未決のこと

- ワークフロー共有（`share.rs`）でノード個別の `translationInstructions` を既定で除外したままにするか、明示的なオプトインを含めるか。
