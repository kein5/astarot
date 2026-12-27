---
date: 2026-12-25
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-12-26
implementation_note: "グラフ由来の直列プラグイン経路解決・4段上限と6秒合算タイムアウト・出力専用シンク（text.sink）・字幕前・翻訳前後・読み上げ前の4段階開放、および負荷見込みAPIとリソース画面での未計測枠・上限表示まで実装して単体・結合・CPUIヘッドレス試験で確認済み。WindowsおよびLinuxの実機・実音声環境での確認は未実施。"
evidence:
  - docs/adr/adr-032-graph-text-execution-and-plugin-placement.md
  - docs/adr/adr-022-route-graph-main-window.md
  - docs/adr/adr-023-final-text-plugins.md
  - docs/adr/adr-025-chatbox-sending-starts-off.md
  - docs/spec/external-interfaces.md
  - docs/spec/workflows.md
  - docs/internals/plugin-development.md
  - native/core/src/plugin/mod.rs
  - native/core/src/plugin/registry.rs
  - native/core/src/plugin/route.rs
  - native/core/src/plugin/text_runner.rs
  - native/core/src/controller/messages.rs
  - native/core/src/controller/messages/plan/plugin_tests.rs
  - native/core/src/controller/resource_forecast.rs
  - native/core/tests/messages.rs
  - native/ui/src/node_graph/catalog.rs
  - native/ui/src/node_graph/plugin.rs
  - native/ui/src/node_graph/resources.rs
  - native/ui/src/resources_page.rs
  - native/ui/src/realtime/others.rs
---
# ADR-032: Generalize text graph execution and expand final-text plugin placement up to before speech

[日本語版](#adr-032-テキストのグラフ実行を一般化し確定文プラグインの配置先を読み上げ前まで拡大する日本語版)

Decision owners: the repository maintainers
Related: [ADR-022](adr-022-route-graph-main-window.md) (the route graph), [ADR-023](adr-023-final-text-plugins.md) (final-text plugins), [ADR-025](adr-025-chatbox-sending-starts-off.md) (chatbox sending starts off), Issue #1925 (resource load forecast), [Final text plugins](../spec/external-interfaces.md#final-text-plugins), [Workflows](../spec/workflows.md#plugins), CT-26 and CT-35 in [Contracts](../spec/contracts.md)
Status: Accepted. Adopted by the repository maintainers on 2026-12-25 as the architectural basis for expanding final-text plugin placement and graph text execution.

This ADR applies to the desktop app (ASTAROT on Windows and Linux) with the Rust core and CPUI route graph after 0.10.0, following registration-time once permission, protocol v2 multi-node manifests and declarative non-secret parameters.

## 1. Context

In 0.10.0, the core projects a workflow graph onto fixed route switches and file bitmasks, and resolves each plugin node as a single hop from one source directly to one SRT, TXT, translated SRT or confirmed VRChat chatbox output. Serial chaining of plugins, output-only plugin sinks, placement before captions, placement before translation and placement before speech synthesis are all refused.

This structure limits practical text workflows that combine small steps, such as normalizing proper nouns before translation, formatting translated text before sending or speaking, or forwarding finished lines to an external logging sink. At the same time, widening placement crosses several safety boundaries: unconfirmed chatbox nodes in multi-hop graphs, isolation of received speech and screen text from public VRChat outputs, spoken text reaching other people through a virtual microphone, and additive latency from chained external processes.

In addition, the resource forecast and Resources screen track built-in AI models but have no entry for external plugins or for chain execution limits, leaving users without visibility into unmeasured plugin load or latency caps.

## 2. Decision

1. **Execute text plugin routes from the graph topology rather than single-hop fixed projections.** Resolve per-source text execution paths directly from enabled nodes and edges in the workflow graph, supporting fan-out and serial chains while keeping each branch isolated. Slow plugin branches run asynchronously alongside sibling outputs so that independent outputs do not wait on a plugin.
2. **Expand allowed plugin placement in four risk-ordered tiers up to before speech synthesis.**
   - Tier 1: output-only sink plugins that consume final text without producing downstream graph text.
   - Tier 2: plugins placed before captions (final text only; interim recognition text never enters a plugin).
   - Tier 3: plugins placed before and after translation, including serial chains of plugins across translation.
   - Tier 4: plugins placed before speech synthesis for the user's own text.
   Audio stream processing, screen images, resident processes and active input nodes are outside this decision.
3. **Preserve all existing safety boundaries across multi-hop graphs.**
   - Chatbox first-time consent (ADR-022, Decision, item 4; ADR-025, Decision, item 1) is enforced by reachability: any branch that reaches an unconfirmed or unguarded chatbox node is refused.
   - Receiver isolation (ADR-022, Decision, item 4) is enforced by reachability: text from others (listening or chat reading) cannot reach any public VRChat output (chatbox or virtual microphone through speech synthesis), regardless of intermediate plugins or translation nodes. Both-sides crossing warnings cover any program placed on both a receiving branch and a public-reaching branch, including pre-speech branches that reach the virtual microphone.
   - Pre-speech output checks: text returned before speech synthesis passes the word filter and live delivery guard before speech is queued. Blank, filtered or failed results stop only that branch and never fall back to speaking the original text.
   - Registration-time once permission, non-secret parameter boundaries, no sandbox with explicit disclosure, per-node side-separated working folders, no automatic retry and immediate termination on Stop All (ADR-023, Decision, items 2, 3 and 5, as amended by its decision notes) remain unchanged.
4. **Cap serial plugin depth and cumulative chain timeout, and surface them on the Resources screen.**
   - Limit serial plugin stages along any source-to-sink path to a fixed maximum (`MAX_SERIAL_STAGES`, 4 stages) and enforce a shared cumulative timeout across the chain (`MAX_CHAIN_TIMEOUT`, 6 seconds) in addition to the per-stage timeout (2 seconds). Chains exceeding the depth cap are refused before execution.
   - Expose active plugins as an unmeasured load category in the resource forecast alongside the workflow's serial depth, the serial stage limit and the cumulative timeout limit, and display those limits on the Resources screen (Issue #1925).

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep text outputs only and exclude placement before speech synthesis | Allow sinks, captions and translation chains, while forbidding plugins before TTS | Blocks common voice workflows such as adjusting pronunciation readings before speech synthesis. Pre-speech risks can be bounded by enforcing receiver isolation, crossing warnings, word filtering and branch-stop without original fallback |
| Allow unbounded serial chains with only the per-stage 2-second timeout | Rely solely on the 2-second limit of each individual plugin call | Additive latency across many chained plugins degrades live conversation and hides worst-case delay from users. Explicit depth and cumulative timeout caps make worst-case delay predictable and visible |
| Keep single-hop routing and add ad-hoc hooks per destination | Special-case each new destination without a shared topological graph execution plan | Duplicates safety checks (consent, receiver isolation, crossing detection and chain bounds) across destinations and raises the risk of a bypass |

## 4. Consequences

- Users can compose multi-step text pipelines across sinks, captions, translation and speech synthesis while seeing one consistent graph model.
- Safety invariants are checked on graph reachability rather than single edges, closing multi-hop bypasses.
- Adding a plugin before translation or speech introduces external-process latency on that branch; asynchronous branch isolation and the 4-stage / 6-second limits bound the impact on live conversation.
- Existing 0.10.0 workflows keep working without migration, and workflows stay readable by older versions because plugin nodes continue to use the existing node kind.
- Because external plugins remain unsandboxed, opening placement before speech means a faulty or malicious plugin can alter spoken words reaching other people; word filtering, crossing warnings, disclosure at registration and Stop All remain the primary mitigations.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Multi-hop safety | Received text cannot reach chatbox or virtual-microphone speech across any chain; unconfirmed chatbox nodes block upstream chains | Core unit and graph tests |
| Serial bounds | Chains up to the stage limit run within the cumulative timeout; deeper chains are refused and over-budget chains stop the branch without fallback | Core plugin and message tests |
| Pre-speech boundary | Filtered, blank or failed pre-speech plugin results are never spoken and never fall back to original text; Stop All terminates running pre-speech children | Core message and CT-35 stop tests |
| Non-blocking isolation | A slow plugin branch does not delay sibling outputs; partial recognition text never enters a caption plugin | Core message pipeline tests |
| Resource visibility | Resource forecast reports unmeasured plugin load and chain limits; Resources screens display serial stage and cumulative timeout limits | Core resource forecast tests and CPUI headless tests |

## 6. Revisit triggers

- Resident plugin processes, active input nodes or event ports are introduced, requiring a new execution lifecycle and capability consent model.
- Audio or screen-image data is proposed for plugins, which requires revisiting ADR-023 and OS isolation boundaries.
- Practical usage shows that the 4-stage or 6-second limits are too tight or too loose for real-time conversation.

## 7. Open questions

- Live real-machine verification on Windows and Linux with real VRChat audio and plugins remains to be performed in beta testing and release verification.

---

# ADR-032: テキストのグラフ実行を一般化し確定文プラグインの配置先を読み上げ前まで拡大する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-022](adr-022-route-graph-main-window.md)（経路グラフ）、[ADR-023](adr-023-final-text-plugins.md)（確定文プラグイン）、[ADR-025](adr-025-chatbox-sending-starts-off.md)（チャット送信はオフから始める）、Issue #1925（リソース負荷見込み表示）、[確定文のプラグイン](../spec/external-interfaces.md#確定文のプラグイン)、[ワークフロー](../spec/workflows.md#プラグイン)、[契約](../spec/contracts.md) の CT-26 と CT-35
Status: 採用。確定文プラグインの配置先拡大とグラフ実行の一般化の設計基盤として、2026-12-25 に保守担当者が採用した。

この ADR は 0.10.0 以降の Windows と Linux のデスクトップ版 ASTAROT（Rust 中核と CPUI 経路グラフ）に適用する。登録時 1 回許可、プロトコル v2 の複数ノード宣言、宣言的な非秘密パラメーター導入後の構成を前提とする。

## 1. Context（背景）

0.10.0 時点の中核は、ワークフローグラフを固定の経路スイッチとファイル用ビットマスクへ射影して動かしている。プラグインノードの解決も、1 つの入力から SRT・TXT・翻訳 SRT・確認済み VRChat チャット欄へ直接つながる単一段に限られていた。プラグイン同士の直列接続、出力専用シンク、字幕の前、翻訳の前後、読み上げの前への配置はすべて拒否されていた。

この制約により、翻訳前の固有名詞正規化、翻訳後の整形、外部ログへの通知シンク、読み上げ前の読み仮名調整といった小さな処理を組み合わせる実用的なワークフローが組めなかった。一方で配置先を広げると、多段配線における未確認チャット欄の扱い、相手の声や画面の文を他者向け出力へ流さない隔離、仮想マイク経由で他者へ届く読み上げ前出力の安全性、直列化による遅延の足し算といった複数の安全境界へ触れる。

さらに、負荷見込み表示とリソース画面は組み込み AI モデルのみを対象としており、外部プラグインの未計測負荷や直列実行の上限を示す枠が存在しなかった。

## 2. Decision（決定）

1. **固定の単一段射影をやめ、ワークフローグラフのトポロジーに沿ってテキストプラグインを実行する。** 有効なノードと線から入力ごとのテキスト実行経路を直接解決し、分岐と直列接続を枝単位で独立して扱う。遅いプラグインの枝は他の出力と並列に非同期実行し、独立した出力を待たせない。
2. **許可するプラグインの配置先を、安全への影響が小さい順に読み上げ前までの 4 段階で開放する。**
   - 第 1 段階: 下流へテキストを出さずに確定文を受け取る出力専用シンクプラグイン。
   - 第 2 段階: 字幕の前への配置（確定文のみを対象とし、認識途中の文は一切渡さない）。
   - 第 3 段階: 翻訳の前後への配置と、翻訳をまたぐ構成を含むプラグイン同士の直列接続。
   - 第 4 段階: 利用者自身の文に対する読み上げの前への配置。
   音声ストリーム、画面画像、常駐プロセス、能動的な入力ノードはこの決定の対象外とする。
3. **多段グラフの全体で既存の安全境界を維持する。**
   - チャット欄の初回同意（ADR-022 の Decision 項 4、ADR-025 の Decision 項 1）を到達性で強制する。未確認またはガード未設定のチャット欄へ到達する枝はすべて拒否する。
   - 受信側の隔離（ADR-022 の Decision 項 4）を到達性で強制する。相手の声やチャット読み取りの文は、途中に直列プラグインや翻訳ノードがあっても、他者向け出力（チャット欄および読み上げ経由の仮想マイク）へ流せない。1 つのプログラムを両側に置いたときの警告は、受信側の枝と仮想マイクへ届く読み上げ前の枝の組にも適用する。
   - 読み上げ前の出力検査を行う。読み上げ直前の変換結果は、読み上げをキューへ入れる前にワードフィルターと配信ガードを通す。空の結果、フィルターに当たる結果、失敗時はその枝だけを止め、元の文を代わりに読み上げない。
   - 登録時 1 回許可、非秘密パラメーターの境界、サンドボックスなしの明示、ノード別の送受分離作業フォルダー、自動再試行なし、「すべて停止」での即時終了（ADR-023 の Decision 項 2・3・5 および決定の注記）は変更しない。
4. **直列段数と合算タイムアウトに上限を設け、リソース画面へ表示する。**
   - 1 つの入力から出力までの直列プラグイン段数を固定上限（`MAX_SERIAL_STAGES`、4 段）に制限し、1 段あたり 2 秒の上限に加えて直列全体で共有する合算タイムアウト上限（`MAX_CHAIN_TIMEOUT`、6 秒）を課す。段数上限を超える配線は実行前に拒否する。
   - 負荷見込み表示（Issue #1925）へ外部プラグインの未計測枠を追加し、現在の直列段数、直列段数の上限、合算タイムアウトの上限をリソース画面へ表示する。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| テキスト出力のみに留め、読み上げの前は開かない | シンク・字幕前・翻訳前後までを許可し、TTS 前への配置を禁止する | 読み上げ前の読み仮名調整などの実用的な音声ワークフローが組めない。受信側隔離、両側警告、ワードフィルター、原文代読なしの枝停止で安全境界を保てる |
| 直列段数の上限を設けず、各段 2 秒の上限だけにする | プラグイン 1 回の呼び出し上限 2 秒のみを適用する | 多段接続で遅延が青天井に積み上がり、リアルタイム会話の応答性を損なう。段数と合算時間の上限を明示する方が最悪遅延を予測しやすい |
| 単一段の解決を残し、出力先ごとに個別フックを足す | 共通のトポロジー実行計画を作らず、出力先ごとに個別分岐を増やす | 同意確認、受信側隔離、両側警告、上限検査が分散し、多段配線での抜け道を生みやすい |

## 4. Consequences（影響）

- 利用者は出力シンク、字幕、翻訳、読み上げをまたぐ複数段のテキスト処理を統一されたグラフモデルで組める。
- 安全境界を単一の線ではなくグラフ到達性で検査するため、多段経路による迂回を防げる。
- 翻訳前や読み上げ前にプラグインを挟むとその枝へ外部プロセスの遅延が加わるが、非同期の枝分離と 4 段・6 秒の上限で会話への影響を抑える。
- 既存の 0.10.0 ワークフローは移行なしで動作し続け、ノード種別を変えないため旧版での読み取り互換性も保てる。
- 外部プラグインは引き続きサンドボックスなしのため、読み上げ前の開放により悪意や不具合のあるプラグインが他者へ届く音声の文面を変え得る。ワードフィルター、両側警告、登録時の明示同意、「すべて停止」が引き続き主な防御となる。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 多段の安全境界 | 受信側の文が多段経路でチャット欄や仮想マイク読み上げへ届かず、未確認チャット欄の上流が拒否される | 中核の単体・グラフ試験 |
| 直列の上限 | 段数上限以内は合算タイムアウト内で動き、上限超過は拒否され、時間超過は代送なしで枝を止める | 中核のプラグイン・メッセージ試験 |
| 読み上げ前の境界 | フィルター該当・空結果・失敗時に読み上げず原文代読もしない。「すべて停止」で実行中の子プロセスを即時終了する | 中核のメッセージ試験および CT-35 の停止試験 |
| 非同期の枝分離 | 遅いプラグインの枝が他の出力を待たせず、認識途中の文が字幕前プラグインへ渡らない | 中核のメッセージ経路試験 |
| リソースの可視化 | 負荷見込みが未計測プラグイン枠と上限を返し、リソース画面に直列段数上限と合算タイムアウト上限が表示される | 中核の負荷見込み試験と CPUI ヘッドレス試験 |

## 6. Revisit triggers（見直す条件）

- 常駐プラグインプロセス、能動的な入力ノード、イベントポートを導入し、新たなライフサイクルと能力別同意が必要になったとき。
- 音声や画面画像をプラグインへ渡す提案が出て、ADR-023 と OS 隔離の境界を見直す必要が生じたとき。
- 実運用で 4 段または 6 秒の上限がリアルタイム会話に対して狭すぎる、または緩すぎると分かったとき。

## 7. 未決のこと

- 実音声と実 VRChat 環境を用いた Windows および Linux 実機での確認は、ベータ試験およびリリース前確認で実施する。
