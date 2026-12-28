---
date: 2026-12-28
status: accepted
era: rust-core
validity: current
implementation_status: implemented
implementation_checked: 2026-12-28
evidence:
  - docs/adr/adr-042-talk-ai-chatgpt-plan.md
  - native/translation/src/siwc.rs
  - native/core/src/controller/translation_siwc.rs
  - native/core/src/controller/talk_ai.rs
  - native/core/src/controller/talk_ai/chatgpt_plan.rs
  - native/core/src/controller/talk_ai/screen.rs
  - native/ui/src/talk_ai_page.rs
  - native/core/tests/talk_ai_chatgpt_plan.rs
---
# ADR-042: Add ChatGPT Plan via Sign in with ChatGPT as a turn-based Talk AI provider sharing OS credentials with separate per-feature consent

[日本語版](#adr-042-sign-in-with-chatgptによるchatgptプランをos認証情報共有と機能別同意のターン制おしゃべりai接続先として追加する日本語版)

Decision owners: the repository maintainers
Related: [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-013](adr-013-secret-store.md), [ADR-018](adr-018-talk-ai-through-external-services.md), [ADR-033](adr-033-llm-harness-translation.md), [External interfaces](../spec/external-interfaces.md), PR #2955 (adding ChatGPT Plan as the fourth Talk AI provider)
Status: Accepted (2026-12-28). Decided by the repository maintainers on PR #2955.

## 1. Context

This decision applies to the Rust core and CPUI desktop application (`native/core`, `native/translation`, `native/ui`) on Windows and Linux in the `rust-core` architecture (0.11.0 era).

ADR-018, Decision, item 1 (The app does not run conversation models itself) established that Talk AI connects to external conversation services—initially cloud realtime WebSocket APIs (OpenAI Realtime, Gemini Live) using user API keys and a user-hosted local server (vLLM-Omni)—while keeping consent, send indicators, capture bounds, and reliable stopping inside the app. Later, ADR-033, Decision, item 1 (Primary path and experimental path) adopted OpenAI Sign in with ChatGPT (SIWC) for direct subscription translation without requiring a separate pay-per-token API key.

Users also want to use an existing ChatGPT subscription plan for Talk AI without configuring a separate API key. Checking OpenAI's Sign in with ChatGPT direct-use specification (checked on 2026-12-28) and ASTAROT's existing translation SIWC implementation surfaced four design choices that had to be settled together:

1. **Credential storage vs. consent boundaries**: Translation SIWC already stores OAuth tokens in the OS credential store under a single host registration. Talk AI must decide whether to share that OAuth credential slot or maintain a separate registration, without letting sign-in in one feature silently enable the other.
2. **Protocol mismatch with realtime audio**: OpenAI's SIWC direct-use scope targets model discovery (`GET /v1/models`) and the Responses API (`POST /v1/responses` with `store: false` and `stream: true`), not `/v1/realtime` WebSockets. Talk AI needs a conversation transport that works with this API while still providing voice interaction and optional screen understanding.
3. **Quota limit recovery**: Unlike pay-per-token API keys, a subscription quota can be exhausted during normal use (HTTP 429 or quota errors). The app must never silently switch to a paid API key, yet users need a clear way to inspect their usage and resume after the limit clears.
4. **Model selection**: Users may prefer a fast low-cost model for translation and a different model for multimodal Talk AI, or may prefer zero extra configuration once signed in.

## 2. Decision

We add ChatGPT Plan via Sign in with ChatGPT as the fourth Talk AI provider under the following boundaries, keeping all existing Talk AI providers and their behavior unchanged. Like ADR-018, Decision, item 2 (This is not an exception to ADR-012), this connects to an external service and adds no in-app conversation model or inference runtime.

1. **Share SIWC credentials in the OS credential store, but keep consent separate per feature:**
   - Talk AI reuses the browser OAuth 2.0 + PKCE (`S256`) loopback sign-in, JWKS ID token verification, scope check, and OS credential store slot (following ADR-013, Decision) already used by translation SIWC.
   - Feature consent stays strictly separated: signing in or consenting in Talk AI never enables ChatGPT Plan in translation, and consenting in translation never starts or consents to Talk AI. Every Talk AI session still requires the experimental Talk AI switch to be on and explicit per-start consent.
   - Signing out revokes and clears the shared tokens and immediately ends any active ChatGPT Plan Talk AI session.
2. **Run voice conversation as a turn-based cascade over the Responses API:**
   - Each conversation turn takes the user's own speech (from local speech recognition) or typed text, sends it to the Responses API over SSE (`store: false`, `stream: true`, low reasoning effort, no automatic retries), and speaks the reply through the app's existing speech synthesis to the user-consented audio output while supporting mute and interruption.
   - Screen sharing for this provider is restricted to explicit single-shot capture per user action (at most one image attached to the next turn and discarded on stop). Continuous screen streaming is refused.
   - Scope is limited to direct conversation from the signed-in user's own input, consistent with ADR-033, Decision, item 4 (Own speech only). Proxy conversation and other people's speech or screen OCR are excluded.
3. **Stop without paid fallback on quota limits and recover via usage link plus an explicit reset control:**
   - On HTTP 429 or quota/rate-limit errors, the session stops immediately with zero automatic retries and never falls back to a configured OpenAI API key, OpenAI Realtime, or any other paid provider.
   - Stored OAuth credentials remain intact across quota limits and transient server unavailability (HTTP 503).
   - The UI displays a link to the ChatGPT usage settings page and an explicit reset control that clears the latched limit state when the user chooses to try again (signing in again also clears it).
4. **Provide a dedicated optional model setting that falls back to the translation side when empty:**
   - Talk AI keeps its own optional ChatGPT Plan model setting. When left empty, it falls back to the translation side's selected ChatGPT Plan model, or to the first model returned by model discovery.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Separate SIWC OAuth slot for Talk AI | Register a second dynamic client and separate OS credential entry exclusively for Talk AI | Forces users to sign in twice, creates duplicate ASTAROT registrations in ChatGPT account security settings, and duplicates token refresh management without improving safety when consent is already separated |
| Wait for upstream SIWC `/v1/realtime` support | Defer Talk AI support for ChatGPT Plan until OpenAI adds realtime WebSocket access to SIWC | Leaves the feature blocked on an external roadmap with no committed timeline, whereas the turn-based cascade works immediately on the documented Responses API and fits single-shot screen capture |
| Text-only replies without speech synthesis | Show Responses API replies only as text and skip TTS playback | Drops spoken interaction, which is a core requirement of Talk AI and its accessibility use cases (ADR-018, Context) |
| Require re-sign-in or app restart after HTTP 429 | Match translation SIWC by providing no explicit reset button once rate-limited | Forces unnecessary browser re-authentication or full app restarts after a temporary plan quota window clears, while an explicit reset button still prevents accidental automatic retries |
| Clear rate-limit state implicitly on Start | Lift the rate-limit latch automatically whenever the user opens a new start consent dialog | Blurs the acknowledgement that the subscription quota was reached and makes repeated failed starts easier |
| Share only the translation model setting | Remove any Talk AI-specific model setting and always use the translation model | Prevents choosing a different balance of quality and latency for multimodal conversation versus short-sentence translation |

## 4. Consequences

- Users with a ChatGPT subscription can use Talk AI with voice, text, and explicit single-shot screen images without managing a separate pay-per-token API key, and without signing in twice when they also use translation SIWC.
- Turn-based local speech recognition plus Responses API plus local speech synthesis has higher turn latency than full-duplex WebSocket realtime APIs and does not stream raw microphone audio to the cloud, which also reduces unintended audio transmission.
- Because the credential slot is shared, signing out from either translation or Talk AI signs out both features at once; users are informed accordingly, and active Talk AI sessions stop immediately on sign-out.
- Single-shot screen capture and the absence of automatic retries or paid fallback protect users from silent background screen uploads and unexpected API billing.
- No new third-party dependencies, conversation models, or inference runtimes are added to distributed packages.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Opt-in, auth, and feature separation | Default off when experimental switch is off; browser PKCE sign-in stores tokens only in the OS credential store; Talk AI sign-in does not enable translation ChatGPT Plan; sign-out stops active sessions | Automated core integration tests against a mock OIDC/JWKS/SSE server (`native/core/tests/talk_ai_chatgpt_plan.rs`) |
| Turn-based voice/text and single-shot screen capture | Own microphone transcripts and text turns round-trip with conversation history; continuous screen sharing is refused; explicit single-shot capture attaches one image to the next turn only; third-party speech and OCR are not sent; conversation bodies and tokens stay redacted from logs | Automated translation crate tests and core integration tests (`native/translation/src/siwc.rs`, `native/core/tests/talk_ai_chatgpt_plan.rs`) |
| Quota limit halt and recovery | HTTP 429 stops immediately with zero retries and zero calls to configured paid API keys; credentials stay intact on 429 and 503; explicit reset control and usage-link UI work | Automated core and UI tests (`native/core/tests/talk_ai_chatgpt_plan.rs`, `native/app/tests/talk_ai_settings.rs`) |
| Real-account sign-in and live hardware checks | Live browser OAuth flow against OpenAI, real Responses API image/text turns, live microphone-to-TTS voice round-trip, and OS credential store persistence | Not yet verified in automated headless checks; must be checked by maintainers with a real ChatGPT account before release |

## 6. Revisit triggers

- OpenAI adds official `/v1/realtime` WebSocket support to Sign in with ChatGPT (`chatgpt.tokens.use.direct`) or changes SIWC endpoints, scopes, or Responses API constraints.
- Users demonstrate a concrete need to sign into two different ChatGPT accounts simultaneously for translation and Talk AI.
- Live hardware verification shows that turn-based latency or quota behavior requires a different recovery or model policy.

## 7. Open questions

- None. All five design decisions for ChatGPT Plan Talk AI were finalized by the repository maintainers on 2026-12-28 (PR #2955).

---

# ADR-042: Sign in with ChatGPTによるChatGPTプランをOS認証情報共有と機能別同意のターン制おしゃべりAI接続先として追加する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-012](adr-012-audio-ai-runtime-consolidation.md)、[ADR-013](adr-013-secret-store.md)、[ADR-018](adr-018-talk-ai-through-external-services.md)、[ADR-033](adr-033-llm-harness-translation.md)、[外部インターフェース](../spec/external-interfaces.md)、PR #2955（おしゃべりAIの第4接続先としてChatGPTプランを追加するPR）
Status: 採用（2026-12-28）。PR #2955 に対するリポジトリ保守担当者の判断で確定した。

## 1. Context（背景）

この判断は、`rust-core` 構成（0.11.0 世代）の Windows および Linux 上の Rust 中核と CPUI デスクトップアプリ（`native/core`、`native/translation`、`native/ui`）を対象とします。

ADR-018 の Decision 項 1（アプリは、対話のモデルを自分では動かさない）は、おしゃべりAIを外部の対話サービス（当初は利用者の API キーでつなぐクラウドのリアルタイム WebSocket API である OpenAI Realtime・Gemini Live と、利用者が立てるローカルサーバーの vLLM-Omni）へ接続する方針とし、同意、送信中の表示、画面送信量の制御、確実な停止をアプリ側の責務としました。その後、ADR-033 の Decision 項 1（本命経路と実験的経路の二本立て）で、従量課金の API キーを別途用意せずにサブスクリプション枠で直接翻訳できる OpenAI の Sign in with ChatGPT（SIWC）を採用しました。

おしゃべりAIでも同様に、別の API キーを管理せず既存の ChatGPT プランを使いたいという要望があります。OpenAI の Sign in with ChatGPT 直接枠の公開仕様（2026-12-28 確認）と ASTAROT の既存翻訳 SIWC 実装を照合したところ、次の 4 つの設計判断をまとめて決める必要がありました。

1. **認証情報の保管と同意境界**: 翻訳 SIWC はすでに OS 認証情報ストアに単一のホスト登録で OAuth トークンを保管しています。おしゃべりAIでこの認証情報スロットを共有するか分離するかを、片方のサインインがもう片方の機能を暗黙に有効化しない形で決める必要があります。
2. **リアルタイム音声とのプロトコル差**: OpenAI の SIWC 直接枠スコープはモデル一覧取得（`GET /v1/models`）と Responses API（`store: false`・`stream: true` の `POST /v1/responses`）を対象としており、`/v1/realtime` WebSocket を提供していません。この API の範囲で音声対話と任意の画面理解を成り立たせる方式を決める必要があります。
3. **利用上限到達時の解除導線**: 従量課金 API キーと異なり、サブスクリプション枠は通常利用の中で上限（HTTP 429 や利用枠エラー）へ到達し得ます。課金 API キーへ暗黙に切り替えないことを大前提として、利用者が利用状況を確認したあとに再開する導線を決める必要があります。
4. **モデル選択の持ち方**: 翻訳では高速・低負荷なモデル、マルチモーダルのおしゃべりAIでは別のモデルを使いたい場合と、サインイン後に追加設定なしでそのまま使いたい場合の両立を決める必要があります。

## 2. Decision（決定）

既存のおしゃべりAI接続先とその振る舞いを一切変えず、次の 4 つの境界のもとで Sign in with ChatGPT による ChatGPT プランを第 4 のおしゃべりAI接続先として追加します。ADR-018 の Decision 項 2（これは ADR-012 の例外ではない）と同様、外部サービスへの接続であり、アプリ内に対話モデルや推論ランタイムは追加しません。

1. **OS 認証情報ストアの SIWC 資格情報は翻訳と共有し、同意は機能ごとに分ける:**
   - おしゃべりAIは、翻訳 SIWC と同じブラウザー OAuth 2.0 + PKCE（`S256`）ループバックサインイン、JWKS による ID トークン署名検証、スコープ確認、および OS 認証情報ストアのスロット（ADR-013 の Decision に従う）を共有します。
   - 機能ごとの同意は厳格に分離します。おしゃべりAIでのサインインや同意によって翻訳側の ChatGPT プランが有効になることはなく、翻訳側の同意によっておしゃべりAIの同意や開始が行われることもありません。おしゃべりAIの開始には引き続き実験的機能スイッチの有効化と開始ごとの明示的同意が必須です。
   - サインアウト時は共有トークンを失効・削除し、進行中の ChatGPT プランおしゃべりAIセッションも即座に終了します。
2. **音声会話は Responses API を使ったターン制カスケード構成とする:**
   - 各会話ターンは利用者本人の発話（ローカル音声認識の確定文）またはテキスト入力を受け取り、SSE 形式の Responses API（`store: false`、`stream: true`、低推論負荷、自動リトライなし）へ送り、応答テキストをアプリの既存読み上げ機能で利用者が同意した出力先へ再生します。ミュートと割り込み（停止）にも対応します。
   - この接続先の画面送信は明示操作ごとの 1 枚取り込みのみに制限し（次の 1 ターンに最大 1 枚だけ添付し、停止時は破棄）、連続画面共有は拒否します。
   - ADR-033 の Decision 項 4（自分の発言のみ対象）と整合させ、対象はサインイン本人の直接会話に限定します。代理会話および相手の発言や画面 OCR の送信は対象外とします。
3. **利用上限（HTTP 429）時は課金経路へ切り替えず即時停止し、利用状況リンクと明示の解除ボタンで復帰する:**
   - HTTP 429 または利用枠・レート制限エラー時は自動リトライせず即座にセッションを停止し、設定済みの OpenAI API キーや OpenAI Realtime などの課金経路へ一切フォールバックしません。
   - 利用上限到達時および一時的なサーバー障害（HTTP 503）時も、保存済みの OAuth 資格情報は保持します。
   - 画面には ChatGPT の利用状況ページへのリンクと、利用者が明示的に上限表示を解除して再試行できる解除ボタンを表示します（再サインインでも解除されます）。
4. **おしゃべりAI専用の任意モデル設定を持ち、空欄時は翻訳側に寄せる:**
   - おしゃべりAI専用の ChatGPT プランモデル設定を任意の上書き項目として持ちます。空欄のときは翻訳側で選択されている ChatGPT プランモデル、それも未設定ならモデル一覧取得の先頭モデルへフォールバックします。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| おしゃべりAI専用の SIWC 認証情報スロットを分離 | おしゃべりAI用に別の動的クライアント登録と別の OS 認証情報エントリを持つ | 同意を分けるだけで機能間の誤作動は防げる一方、利用者に 2 回のサインインと ChatGPT アカウント設定上の二重登録、さらにトークン更新管理の重複を強いるため |
| 上流の SIWC `/v1/realtime` 対応を待つ | OpenAI が SIWC でリアルタイム WebSocket を提供するまで実装を見送る | 外部ロードマップ依存で提供時期が見通せない一方、ターン制カスケード構成なら公開済みの Responses API で今すぐ動作し、画面 1 枚送信とも整合するため |
| テキスト応答のみとし読み上げを省く | Responses API の応答を画面テキスト表示のみとし TTS 再生を行わない | おしゃべりAIの中核要件である音声対話とアクセシビリティ用途（ADR-018 の Context）を満たせなくなるため |
| HTTP 429 後の解除を再サインインまたは再起動のみとする | 翻訳 SIWC と同じく明示的な解除ボタンを置かない | 一時的な枠上限が回復したあとも不要なブラウザー再認証やアプリ再起動を強いるため。明示ボタンであれば意図しない自動再試行も防げる |
| 「対話を始める」の同意完了時に暗黙解除する | 新しい開始同意ダイアログを通過した時点で上限状態を自動解除する | 枠上限へ達したことの確認が曖昧になり、上限中の連続失敗を招きやすくなるため |
| 翻訳側のモデル設定のみを共有する | おしゃべりAI専用のモデル設定を設けず常に翻訳側と同じモデルを使う | 短文翻訳とマルチモーダル対話で品質・速度の異なるモデルを使い分けられなくなるため |

## 4. Consequences（影響）

- ChatGPT プランの契約者は、従量課金の API キーを別途管理せずに音声・テキスト・明示 1 枚画面添付でのおしゃべりAIを利用でき、翻訳 SIWC と併用してもサインインは 1 回で済みます。
- ローカル音声認識＋Responses API＋ローカル読み上げのターン制構成は、全二重 WebSocket のリアルタイム API に比べてターン応答の遅延が増える一方、生のマイク音声を常時クラウドへ流さないため意図しない音声送信のリスクを抑えられます。
- 認証情報スロットを共有するため、翻訳側・おしゃべりAI側のどちらからサインアウトしても両機能から同時にサインアウトされます。進行中のおしゃべりAIセッションはサインアウト時に即座に停止し、画面でも利用者に明示します。
- 画面 1 枚制限と自動リトライ・課金フォールバック禁止により、意図しない連続画面送信や予期しない従量課金を防げます。
- 配布パッケージに新しい外部依存関係、対話モデル、または推論ランタイムは増えません。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| オプトイン・認証・機能分離 | 実験的機能オフ時の拒否、PKCE サインインによる OS 認証情報ストア専用保存、おしゃべりAIサインイン時の翻訳側非連動、サインアウト時の進行中セッション停止 | モック OIDC/JWKS/SSE サーバーに対する中核結合テスト（`native/core/tests/talk_ai_chatgpt_plan.rs`） |
| ターン制会話と 1 枚画面送信 | 本人のマイク発話・テキスト入力の履歴付き往復、連続画面共有の拒否、明示 1 枚取り込みの次ターン限定添付、他人の発話・OCR の非送信、会話本文とトークンのログ秘匿 | 翻訳クレートの単体テストおよび中核結合テスト（`native/translation/src/siwc.rs`、`native/core/tests/talk_ai_chatgpt_plan.rs`） |
| 利用上限停止と解除導線 | HTTP 429 時の即時停止・自動リトライ 0 回・設定済み課金 API キーへの非フォールバック、429・503 時の資格情報保持、明示解除ボタンと利用状況リンクの動作 | 中核結合テストおよび UI テスト（`native/core/tests/talk_ai_chatgpt_plan.rs`、`native/app/tests/talk_ai_settings.rs`） |
| 実アカウントサインインと実機確認 | OpenAI 本番に対するブラウザー OAuth、実 Responses API での画像・テキスト応答、実機マイク〜TTS 音声対話、OS 認証情報ストア永続化 | ヘッドレス自動検証では未確認。公開前に保守担当者が実 ChatGPT アカウントで確認する |

## 6. Revisit triggers（見直す条件）

- OpenAI が Sign in with ChatGPT（`chatgpt.tokens.use.direct`）で `/v1/realtime` WebSocket を公式サポートしたとき、または SIWC のエンドポイント・スコープ・Responses API 要件を変更したとき。
- 翻訳とおしゃべりAIで別々の ChatGPT アカウントを同時に使い分けたいという具体的な需要が確認されたとき。
- 実機検証により、ターン制の応答遅延や上限復帰の挙動について別の方針が必要と分かったとき。

## 7. 未決のこと

- なし。ChatGPT プランおしゃべりAIに関する 5 件の設計判断は、2026-12-28 にリポジトリ保守担当者の判断（PR #2955）で確定した。
