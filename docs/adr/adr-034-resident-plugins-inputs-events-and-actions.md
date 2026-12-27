---
date: 2026-12-27
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-12-27
implementation_note: "Core protocol v3 manifest, capability consent, resident stdio runner, receiver-side text.input isolation, Event bus, Control Panel, System Tray, and VR overlay menu (Issue #2793) are implemented and verified with automated unit and headless CPUI tests; real-machine Windows/Linux and SteamVR acceptance checks remain pending."
evidence:
  - docs/adr/adr-034-resident-plugins-inputs-events-and-actions.md
  - docs/adr/adr-022-route-graph-main-window.md
  - docs/adr/adr-023-final-text-plugins.md
  - docs/adr/adr-025-chatbox-sending-starts-off.md
  - docs/adr/adr-027-remove-vr-ui-until-rebuilt.md
  - docs/adr/adr-032-graph-text-execution-and-plugin-placement.md
  - native/core/src/plugin/mod.rs
  - native/core/src/plugin/registry.rs
  - native/core/src/plugin/resident.rs
  - native/core/src/plugin/route.rs
  - native/core/src/plugin/text_runner.rs
  - native/core/src/controller/messages/plan/plugin_tests.rs
  - native/platform/src/tray.rs
  - native/platform/src/tray_sni.rs
  - native/ui/src/plugins_page.rs
  - native/ui/src/notices.rs
  - native/ui/src/panel.rs
  - native/ui/src/vr_ui.rs
  - native/ui/src/vr_ui/pages.rs
  - native/ui/src/vr_ui/launcher.rs
---
# ADR-034: Unlock resident plugins, receiver-side input nodes, event ports and safe UI actions under capability-based registration consent

[日本語版](#adr-034-能力別の登録時同意のもとで常駐プラグイン受信側扱いの入力ノードイベントポート安全な画面アクションを解禁する日本語版)

Decision owners: the repository maintainers
Related: [ADR-022](adr-022-route-graph-main-window.md) (the route graph), [ADR-023](adr-023-final-text-plugins.md) (final-text plugins), [ADR-025](adr-025-chatbox-sending-starts-off.md) (chatbox sending starts off), [ADR-027](adr-027-remove-vr-ui-until-rebuilt.md) (rebuilt VR UI boundaries), [ADR-032](adr-032-graph-text-execution-and-plugin-placement.md) (graph text execution and plugin placement), Issue #2793 (plugin-declared VR overlay menu entries), [Final text plugins](../spec/external-interfaces.md#final-text-plugins), [Workflows](../spec/workflows.md#plugins), CT-26 and CT-35 in [Contracts](../spec/contracts.md)
Status: Accepted. Adopted by the repository maintainers on 2026-12-25 as the architectural basis for Stage 4 of the plugin roadmap, including Issue #2793 for VR overlay menu entries.

This ADR applies to the desktop app (ASTAROT on Windows and Linux) with the Rust core, CPUI desktop screens and rebuilt VR UI after Stage 3 graph text execution (ADR-032), building on protocol v1 and v2 manifests, registration-time once permission and declarative non-secret parameters.

## 1. Context

Through Stage 3 (ADR-032), ASTAROT runs plugins only as short-lived one-shot processes spawned once per final sentence to transform or consume text. Every invocation starts cold, discards all in-memory state on exit and cannot initiate text, emit or react to workflow events, or offer quick controls on the Control Panel, System Tray or VR overlay menu.

This leaves practical workflows out of reach: integrating live stream comments or external game events as text inputs, reacting to speech start/end or VRChat avatar state through event ports, holding warm in-memory state across sentences without per-sentence spawn overhead, and triggering routine plugin actions (such as switching a preset or reloading a glossary) directly from desktop controls or inside VR (Issue #2793).

Unlocking long-lived processes, active inputs, events and UI actions crosses four safety boundaries that one-shot text transforms do not:

- **Input contamination**: externally generated text could be injected into VRChat chatbox or spoken through the virtual microphone if treated as the user's own speech, breaking receiver isolation (ADR-022, Decision, item 4) and enabling spoofing or flooding.
- **Expanded risk disclosure**: a plugin that stays resident, emits unsolicited inputs or events, exposes UI actions or talks to the network carries different operational risks than a stateless text filter, yet registration-time once permission (ADR-023, Decision note of 2026-12-24) asks only a fixed set of generic questions.
- **Process lifetime and fault containment**: a resident child process can outlive a workflow switch, ignore Stop All, leak delayed messages after stop, or crash into a restart loop unless the core enforces strict lifetime and generation guards.
- **VR UI safety surface**: the rebuilt VR UI (ADR-027) restricts high-risk management and consent flows to the desktop, so plugin extensions in VR must be bounded to notifications and safe actions.

Audio stream processing, screen images and OS-level sandboxing belong to later stages and are outside this decision.

## 2. Decision

1. **Extend the plugin protocol with an opt-in resident execution model while preserving full backward compatibility.**
   - Introduce a new protocol version alongside existing one-shot protocol v1 and v2 plugins. Existing v1 and v2 manifests, local permissions, workflow files and node kinds continue to work unchanged without migration.
   - Resident plugins run as long-lived child processes over a line-delimited framed stdio protocol for the duration of an applied workflow, using the same OS-level process-lifetime isolation (Windows job objects and Linux process groups with privilege and session-escape restrictions), stripped environment, discarded stderr and per-node side-separated working folders as one-shot plugins.
   - Resident plugins keep the same non-secret data boundary as ADR-023, Decision, item 2 (as amended by its 2026-12-26 decision note): they receive only declared non-secret node parameters, final text, declared events and explicit action invocations—never audio, screen images, interim recognition text, app settings or secret keys.
   - Audio and image data extensions remain excluded from this protocol and require separate decisions.

2. **Unlock active text input nodes and treat them strictly as receiver-side (untrusted) inputs with input contamination prevention.**
   - Resident plugins declaring the input capability may provide active text input nodes that introduce text into the workflow graph without an upstream graph input.
   - Every text input plugin node is classified as receiver-side by default, equivalent to listening and screen OCR (ADR-022, Decision, item 4). Graph validation and runtime reachability refuse any path from a plugin input node to VRChat chatbox, speech synthesis or the virtual microphone, even across translation, glossary or chained plugin nodes. Allowed destinations are local non-public outputs such as captions, file logs and non-public plugin sinks.
   - Input contamination prevention is enforced at four layers:
     - **Source identity and side separation**: plugin-generated text carries a distinct plugin-input source identity (never spoofing microphone or manual chat), uses a receiver-side per-node working folder, and participates in both-sides crossing warnings whenever the same plugin also sits on a public-reaching branch.
     - **Stop and generation gating**: every unsolicited input is checked against the active workflow generation, stop state, shutdown state, installation revocation and node fault latch before admission so delayed input after Stop All, workflow switch or crash is never delivered.
     - **Sanitization and size bounds**: incoming text is length-bounded, stripped of control characters, rejected when empty or whitespace-only, and passed through the app's word filter before caption or file publication.
     - **Per-node rate limiting**: unsolicited inputs are bounded by a per-node rate limit so external bursts cannot flood translation, captions or recordings; oversized or malformed frames latch a node fault and terminate the child.

3. **Activate `Event` ports for plugin and core lifecycle events under strict isolation.**
   - Resident plugins declaring the event capability may provide event source nodes and event sink nodes using the existing `Event` port type in Schema 3 workflows, keeping workflow compatibility with the existing plugin node kind and role metadata.
   - Event sink nodes may receive events from wired event source plugin nodes and from declared core lifecycle subscriptions (such as speech start/end, VRChat mute or avatar changes, and workflow activation).
   - Plugin-originated events carry a distinct plugin source identity and cannot spoof core events, bypass chatbox consent, enable audio capture, lift mute or inject text into sender-side branches. Unsolicited events are subject to size bounds, rate limits and the same generation/stop gating as inputs.

4. **Enforce capability-based registration consent in both the UI and the core.**
   - Preserve the registration-time once permission model (ADR-023, Decision note of 2026-12-24) and desktop-only registration: registering a program still does not run it, and workflow files still cannot carry permission.
   - Require plugins using Stage 4 features to explicitly declare their capabilities (resident execution, active input generation, event emission/subscription, UI actions and network access) in their manifest. Undeclared protocol-level capabilities (`resident`, `input`, `event` and `actions`) are rejected at validation and at runtime; `network` is treated as a manifest self-declaration and registration-time consent disclosure because Stage 4 keeps plugins unsandboxed at the OS network layer.
   - Present capability-specific confirmation items in the registration consent modal alongside the base disclosures, scaling the checklist to match the plugin's declared capabilities and listing declared nodes, actions and bundled files.
   - Enforce capability acknowledgment in the core permission boundary: the core refuses to record permission unless every declared capability has been explicitly acknowledged, and binds the declared capabilities, actions, nodes, bundled files and executable digest into the local permission record so any tamper or addition invalidates permission until re-registered.

5. **Expose bounded, safe plugin actions on desktop surfaces and in the VR overlay menu (Issue #2793).**
   - Resident plugins declaring the actions capability may declare named, parameterless safe actions (with bounded labels and descriptions) and explicitly mark which actions may appear in the VR overlay menu.
   - Actions are available only while an owning resident plugin node is active, permitted and non-faulted in the applied workflow, and run within the per-stage timeout and rate limits without blocking audio or Mute/Stop All controls.
   - Desktop Control Panel and System Tray expose active plugin actions; the VR overlay menu exposes only actions explicitly marked for VR plus plugin fault and status notifications in the VR Notices surface.
   - Plugin registration, consent, update, removal and any action that bypasses safety guards or alters microphone/chatbox consent remain strictly desktop-only (ADR-027).

6. **Guarantee immediate termination and no automatic restart on stop, switch or abnormal exit.**
   - Stop All (CT-26 / CT-35), workflow switching, rewiring save, plugin update or removal, and application shutdown immediately terminate affected resident processes and their entire process groups / job objects and prevent any subsequent output, input, event or action result from being delivered.
   - Abnormal exit, handshake failure, timeout, framing violation or capability violation latches a fault on that node, terminates its process group and stops only that branch without automatic restart loops. Recovery requires the user to reapply the workflow.
   - Active resident plugins are counted in the resource forecast's unmeasured plugin category so users can see that long-lived external processes are running.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Stay on one-shot per-sentence processes only | Keep spawning a process per sentence without resident processes, input nodes or events | Cannot support active external inputs, persistent state, low-latency event handling or responsive UI actions |
| Allow input nodes to route to VRChat chatbox or speech synthesis with a warning | Let external plugin text reach public outputs if the user confirms a warning | External text (such as stream chat) can spoof the user's voice or chatbox and break receiver isolation (ADR-022, Decision, item 4). Starting strictly receiver-side contains contamination while delivering caption, translation and logging value |
| Ask for additional confirmation every time a high-risk plugin node is placed in a workflow | Prompt again on workflow placement instead of expanding registration consent | Breaks the registration-time once permission model (ADR-023, Decision note of 2026-12-24) and causes repetitive prompts without improving security over binding declared capabilities to the local copy's permission |
| Expose plugin management (registration/update/removal) inside the VR overlay | Let users install or consent to plugins from VR | Violates the desktop-only consent and management boundary of the rebuilt VR UI (ADR-027) and makes SHA-256 and capability review unreadable in VR |
| Automatically restart crashed resident plugins with backoff | Respawn resident children after abnormal exit | Violates the branch-stop and no-auto-retry invariant (ADR-023, Decision, item 5) and risks tight crash loops or surprise side effects after failure |

## 4. Consequences

- Users can add live external text inputs, event-driven automations and quick plugin actions across the Control Panel, System Tray and VR overlay menu without modifying ASTAROT.
- Existing Stage 1–3 plugins and workflows remain compatible without migration, while older versions cleanly reject newer protocol manifests instead of misinterpreting them.
- Receiver-side classification, source tagging, sanitization, rate limiting and stop gating prevent external plugin inputs from contaminating public VRChat outputs or flooding the pipeline.
- Because plugins remain unsandboxed (ADR-023, Decision, item 3), a resident process runs continuously with the user's OS permissions while the workflow is active; capability-specific consent checkboxes, unmeasured-load visibility, strict fault latching and Stop All termination remain the primary safeguards until OS sandboxing is evaluated before Stage 5.
- Adding a resident lifecycle introduces background reader threads and process-group teardown paths that must stay race-free with Stop All, workflow switching and shutdown on both Windows and Linux.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Backward compatibility | Protocol v1 and v2 plugins, existing workflows and Stage 1–3 tests continue to work unchanged | Core plugin, graph and UI regression test suites |
| Capability consent | Declared capabilities add matching confirmation items in the registration modal; the core refuses permission without explicit capability acknowledgment, invalidates permission on manifest or capability tamper, and rejects undeclared protocol-level capabilities (`resident`, `input`, `event`, `actions`) at validation and runtime while disclosing `network` via manifest self-declaration | Core registry/permission tests, resident runner capability tests and CPUI headless consent modal tests |
| Input contamination prevention | Plugin input nodes cannot reach chatbox, speech synthesis or virtual mic across any graph path; control characters, oversized payloads, bursts and post-stop inputs are sanitized, rate-limited or dropped; word filter applies | Core graph reachability, plugin route and message pipeline tests |
| Event isolation | `Event` ports wire between event nodes without breaking existing text/audio ports; plugin events cannot spoof core events or bypass safety guards | Core graph validation and event bus tests |
| Resident stop & crash guarantees | Stop All, workflow switch, rewire save, removal, shutdown and abnormal exit leave no surviving child or grandchild processes, deliver no delayed frames and never auto-restart | Core resident runner and CT-35 termination tests on Linux and Windows |
| UI actions & VR boundary (Issue #2793) | Active safe actions appear and execute from Control Panel, System Tray and VR overlay menu (only VR-marked actions in VR); plugin faults/notices surface in VR Notices; registration/consent/update/remove stay desktop-only | CPUI headless tests for Control Panel, VR UI and tray menu builder |

## 6. Revisit triggers

- Users request a safe, explicitly consented way for specific trusted input plugins to reach public outputs, requiring a separate ADR on taint elevation and sender confirmation.
- Stage 5 introduces audio stream or screen-image data for plugins, or Stage 6b/6c introduces remote plugin catalogs, triggering a re-evaluation of OS-level sandboxing (ADR-023, Decision, item 3).
- Real-world usage shows that the default per-node input/event rate limits, frame size limits or action timeout need tuning.

## 7. Open questions

- Live real-machine verification of resident plugins, input nodes, system tray actions and SteamVR overlay menu entries on Windows and Linux remains to be performed in beta testing and release verification.

---

# ADR-034: 能力別の登録時同意のもとで常駐プラグイン・受信側扱いの入力ノード・イベントポート・安全な画面アクションを解禁する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-022](adr-022-route-graph-main-window.md)（経路グラフ）、[ADR-023](adr-023-final-text-plugins.md)（確定文プラグイン）、[ADR-025](adr-025-chatbox-sending-starts-off.md)（チャット送信はオフから始める）、[ADR-027](adr-027-remove-vr-ui-until-rebuilt.md)（作り直した VR UI の境界）、[ADR-032](adr-032-graph-text-execution-and-plugin-placement.md)（テキストのグラフ実行と配置先拡大）、Issue #2793（VR オーバーレイメニューへのプラグイン宣言項目の追加）、[確定文のプラグイン](../spec/external-interfaces.md#確定文のプラグイン)、[ワークフロー](../spec/workflows.md#プラグイン)、[契約](../spec/contracts.md) の CT-26 と CT-35
Status: 採用。Issue #2793（VR オーバーレイメニュー項目）を含むプラグインロードマップ段階 4 の設計基盤として、2026-12-25 に保守担当者が採用した。

この ADR は、段階 3 のグラフ実行一般化（ADR-032）以降の Windows と Linux のデスクトップ版 ASTAROT（Rust 中核、CPUI デスクトップ画面、作り直した VR UI）に適用する。プロトコル v1・v2 マニフェスト、登録時 1 回許可、宣言的な非秘密パラメーター導入後の構成を前提とする。

## 1. Context（背景）

段階 3（ADR-032）までの ASTAROT は、確定文 1 件ごとに短命プロセスを 1 回起動して文を変換または消費する方式だけをサポートしている。呼び出しのたびに毎回コールドスタートし、終了時にメモリ上の状態をすべて失うため、プラグインが能動的に文を生成したり、ワークフローのイベントを発火・購読したり、コントロールパネル・システムトレイ・VR オーバーレイメニューから定型操作を提供したりできない。

この制約により、配信コメントや外部ゲームの出来事を入力ノードとして取り込む用途、発話開始・終了や VRChat アバター状態へイベントポートで連動する用途、文をまたいで状態を保持して起動遅延をなくす用途、プリセット切り替えや辞書再読み込みのような定型操作をデスクトップや VR 内から直接呼ぶ用途（Issue #2793）が組めない。

一方で、常駐プロセス・能動的入力・イベント・画面アクションの解禁は、単発の確定文変換には無かった 4 つの安全境界に触れる。

- **入力の汚染**: 外部由来の文を利用者自身の発話と同じ扱いにすると、受信側の隔離（ADR-022 の Decision 項 4）が破れ、VRChat チャット欄や仮想マイクへのなりすまし送信や大量投稿を招く。
- **リスク開示の不足**: 常駐実行、能動的入力生成、イベント送受信、画面アクション提供、外部通信をするプラグインは、状態を持たない文変換フィルターとリスクの性質が異なる。しかし現行の登録時 1 回許可（ADR-023 の 2026-12-24 決定の注記）は固定の確認項目しか持たない。
- **プロセス寿命と障害の封じ込め**: 常駐子プロセスは、中核が厳格な寿命と世代の制御を持たなければ、ワークフロー切り替え後に残存したり、「すべて停止」を無視したり、停止後の遅延入力を流したり、異常終了時に再起動ループへ陥ったりするおそれがある。
- **VR UI の安全面**: 作り直した VR UI（ADR-027）は高リスクな管理と同意の操作をデスクトップ専用に限定しているため、VR 側へのプラグイン拡張は通知と安全なアクションだけに収める必要がある。

音声ストリーム処理、画面画像、OS レベルのサンドボックス導入は後続段階の領域であり、この決定の対象外とする。

## 2. Decision（決定）

1. **既存の後方互換性を完全に保ったまま、オプトインの常駐実行モデルへプラグインプロトコルを拡張する。**
   - 既存の単発プロトコル v1・v2 と並存する新しいプロトコル版を導入する。既存の v1・v2 マニフェスト、ローカルの許可、ワークフローファイル、ノード種別は移行なしでそのまま動作し続ける。
   - 常駐プラグインは、ワークフローが適用されている間、行区切りの標準入出力フレームプロトコルで動き続ける子プロセスとして実行する。OS レベルの終了保証（Windows の Job Object、Linux のプロセスグループと特権・セッション離脱制限）、環境変数の遮断、標準エラー出力の破棄、ノード別の送受分離作業フォルダーは単発プラグインと同一の基準を適用する。
   - 常駐プラグインでも ADR-023 の Decision 項 2（2026-12-26 の決定の注記による改訂を含む）の非秘密データ境界を維持する。渡すのは宣言された非秘密パラメーター、確定文、宣言イベント、明示的なアクション呼び出しだけであり、音声、画面画像、認識途中の文、アプリ設定、秘密キーは一切渡さない。
   - 音声と画像データの拡張は引き続き対象外とし、別の決定を要する。

2. **能動的なテキスト入力ノードを解禁し、既定で受信側（非信頼）扱いと多層防御によって入力の汚染を防ぐ。**
   - 入力能力を宣言した常駐プラグインは、上流入力を持たずにテキストをワークフローグラフへ流す入力ノードを提供できる。
   - すべてのテキスト入力プラグインノードは既定で受信側と分類し、聞き取りや画面 OCR と同じ扱いとする（ADR-022 の Decision 項 4）。グラフ検証と実行時の到達性検査により、入力プラグインノードから VRChat チャット欄、読み上げ、仮想マイクへ至る経路は、翻訳・用語集・直列プラグインを経由してもすべて拒否する。許可する出力先は字幕、ファイル記録、非公開プラグインシンクなどのローカル出力に限る。
   - 入力の汚染防止は次の 4 層で強制する。
     - **送信元識別と送受分離**: プラグイン生成の文には専用のプラグイン入力識別子を付与し（マイクや手動チャットになりすまさない）、ノード作業フォルダーも受信側専用へ分離する。同一プラグインが他者向け出力へ届く枝にも置かれている場合は両側配置の警告対象に含める。
     - **停止と世代の関門**: プラグインからの自発的な入力は、受け入れ前に有効なワークフロー世代、停止状態、終了処理状態、登録の取り消し、ノード障害ラッチを必ず検査し、「すべて停止」・ワークフロー切り替え・異常終了後の遅延入力を一切流さない。
     - **無害化とサイズ上限**: 入力文は長さ上限を課し、制御文字を除き、空白のみの文を拒否したうえで、字幕やファイルへ出す前にアプリのワードフィルターを通す。
     - **ノード別の流量制限**: 自発的な入力にはノード単位のレート制限を設け、外部からの大量流入で翻訳・字幕・記録が詰まらないようにする。上限超過フレームや不正フレームはノード障害をラッチして子プロセスを終了する。

3. **厳格な隔離のもとで、プラグインと中核のライフサイクルイベント向けに `Event` ポートを稼働させる。**
   - イベント能力を宣言した常駐プラグインは、Schema 3 ワークフローの既存 `Event` ポート型を使うイベント発信ノードとイベント受信ノードを提供できる。ワークフローのノード種別と役割メタデータの互換性を維持する。
   - イベント受信ノードは、配線されたイベント発信プラグインノードからのイベントと、宣言された中核ライフサイクル購読（発話開始・終了、VRChat ミュートやアバター変更、ワークフロー適用など）を受け取れる。
   - プラグイン由来のイベントにはプラグイン由来の識別子を付け、中核イベントへのなりすまし、チャット欄同意の迂回、音声取り込みの開始、ミュート解除、送信側枝へのテキスト注入を構造的に不可能にする。自発イベントにもサイズ上限、レート制限、停止・世代関門を適用する。

4. **能力別の登録時同意を UI と中核の両方で強制する。**
   - 登録時 1 回許可の枠組み（ADR-023 の 2026-12-24 決定の注記）とデスクトップ専用の登録原則を維持する。登録しただけでは実行せず、ワークフローファイルで許可を持ち運ぶことも引き続き禁じる。
   - 段階 4 の機能を使うプラグインには、使用する能力（常駐実行、能動的入力生成、イベント送受信、画面アクション、ネットワーク通信）をマニフェストへ明示宣言させる。未宣言のプロトコル上の能力（`resident`・`input`・`event`・`actions`）は検証時と実行時の両方で拒否する。一方 `network` は段階 4 で OS レベルの通信隔離を導入しないため、マニフェストによる自己申告と登録時同意での明示対象として扱う。
   - 登録同意モーダルでは、基本の確認項目に加えて、宣言された能力に応じた確認チェック項目を増やして提示し、宣言ノード、アクション、付属ファイルの一覧を表示する。
   - 能力の確認を中核の許可境界でも強制する。宣言されたすべての能力が明示確認されていない限り中核は許可を記録せず、宣言能力・アクション・ノード・付属ファイル・実行ファイルのハッシュをローカルの許可記録へ結び付ける。改ざんや追加があれば再登録するまで許可を無効化する。

5. **有界で安全なプラグインアクションをデスクトップ画面と VR オーバーレイメニューへ公開する（Issue #2793）。**
   - アクション能力を宣言した常駐プラグインは、引数なしの名前つき安全アクション（文字数制限のある表示名と説明）を宣言でき、VR オーバーレイメニューへ出す項目を明示指定できる。
   - アクションは、対応する常駐プラグインノードが適用中のワークフローで有効・許可済み・障害なしのときにだけ呼び出せる。呼び出しには 1 段あたりのタイムアウトと流量制限を課し、音声処理やミュート・「すべて停止」を待たせない。
   - デスクトップのコントロールパネルとシステムトレイは有効なプラグインアクションを表示する。VR オーバーレイメニューは、VR 向けと明示されたアクションと、VR 通知ページへのプラグイン障害・状態通知だけを表示する。
   - プラグインの登録、同意、更新、削除、および安全ガードを迂回したりマイクやチャット欄の同意状態を変えたりする操作は、引き続きデスクトップ専用とする（ADR-027）。

6. **停止・切り替え・異常終了時の即時終了と自動再起動なしを保証する。**
   - 「すべて停止」（CT-26 / CT-35）、ワークフロー切り替え、配線変更の保存、プラグインの更新や削除、アプリ終了では、対象の常駐プロセスとそのプロセスグループ／Job Object 全体を即座に終了し、以降の出力・入力・イベント・アクション結果が一切届かないようにする。
   - 異常終了、初期化ハンドシェイク失敗、タイムアウト、フレーム違反、能力違反が発生した場合は、そのノードへ障害をラッチしてプロセスグループを終了し、その枝だけを止める。自動再起動ループは行わず、利用者がワークフローを再適用することで復帰させる。
   - 動作中の常駐プラグインは負荷見込み表示の未計測プラグイン枠へ計上し、常駐外部プロセスが動いていることを利用者が把握できるようにする。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 1 文 1 プロセス起動のまま留める | 常駐プロセス、入力ノード、イベントを導入せず、単発変換のみを維持する | 外部入力の取り込み、状態保持、低遅延イベント連携、画面アクションを実現できない |
| 警告付きで入力ノードから VRChat チャット欄や読み上げへ流せるようにする | 利用者が警告を確認すれば外部入力を他者向け出力へつなげるようにする | 配信コメントなどの外部文でなりすまし送信が起き得て受信側隔離（ADR-022 の Decision 項 4）が崩れる。まず受信側扱いに限ることで汚染を防ぎつつ字幕・翻訳・記録の価値を出せる |
| 高リスク能力のプラグインはワークフロー配置時にも追加確認を挟む | 登録時同意だけでなく配置のたびに再確認を出す | 登録時 1 回許可の方針（ADR-023 の 2026-12-24 決定の注記）と衝突し、ローカルコピーの許可へ能力を結び付ける方式より安全性を高めずに操作の煩雑さだけが増える |
| VR オーバーレイ内でプラグインの登録・更新・削除を行えるようにする | VR 画面からプラグインを導入・同意できるようにする | 作り直した VR UI のデスクトップ専用管理境界（ADR-027）に反し、VR 内で SHA-256 や能力一覧を確認しにくい |
| 異常終了した常駐プラグインをバックオフ付きで自動再起動する | クラッシュ後に中核が自動で子プロセスを再起動する | 障害時は枝を止めて自動再試行しない原則（ADR-023 の Decision 項 5）に反し、異常終了ループや意図しない副作用を招く |

## 4. Consequences（影響）

- 利用者は ASTAROT 本体を変更せずに、外部テキスト入力、イベント駆動の連携、コントロールパネル・システムトレイ・VR オーバーレイメニューの定型アクションを追加できる。
- 段階 1〜3 の既存プラグインとワークフローは移行なしで動作し続け、旧版は新しいプロトコルのマニフェストを誤解釈せず明示的に拒否できる。
- 受信側分類、送信元識別、無害化、流量制限、停止関門により、外部プラグイン入力が他者向け VRChat 出力を汚染したりパイプラインを圧迫したりする事態を防げる。
- プラグインは引き続きサンドボックスなし（ADR-023 の Decision 項 3）のため、ワークフロー適用中は利用者の OS 権限で常駐プロセスが動き続ける。段階 5 の前に OS 隔離を再検討するまで、能力別同意チェック、未計測負荷の表示、障害ラッチ、「すべて停止」による即時終了が主な防御となる。
- 常駐ライフサイクルの導入により、読み取りスレッドやプロセスグループ終了経路が「すべて停止」・ワークフロー切り替え・終了処理と競合しないよう Windows と Linux の両方で保つ保守責務が増える。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 後方互換性 | プロトコル v1・v2 のプラグイン、既存ワークフロー、段階 1〜3 の試験がそのまま通る | 中核のプラグイン・グラフ・UI 回帰試験 |
| 能力別の同意 | 宣言能力に応じて登録モーダルの確認項目が増え、中核が能力確認なしの許可を拒否し、マニフェストや能力の改ざんで許可を無効化する。また未宣言のプロトコル能力（`resident`・`input`・`event`・`actions`）を検証時と実行時に拒否し、`network` は自己申告と同意表示で扱う | 中核の登録・許可試験、常駐ランナー能力試験および CPUI ヘッドレス同意モーダル試験 |
| 入力汚染の防止 | 入力プラグインノードがどの経路でもチャット欄・読み上げ・仮想マイクへ届かず、制御文字・超過データ・バースト・停止後入力が無害化・制限・破棄され、ワードフィルターが効く | 中核のグラフ到達性・プラグイン経路・メッセージ経路試験 |
| イベントの隔離 | `Event` ポートが既存のテキスト・音声ポートを壊さず接続でき、プラグインイベントが中核イベントになりすましたり安全ガードを迂回したりしない | 中核のグラフ検証・イベントバス試験 |
| 常駐プロセスの停止と異常終了保証 | 「すべて停止」、ワークフロー切り替え、配線保存、削除、終了、異常終了のすべてで子プロセスや孫プロセスが残らず、遅延フレームが流れず、自動再起動しない | Linux・Windows の中核常駐ランナー試験および CT-35 停止試験 |
| 画面アクションと VR 境界（Issue #2793） | 有効な安全アクションがコントロールパネル・システムトレイ・VR オーバーレイメニュー（VR は指定項目のみ）に出て実行でき、障害・状態通知が VR 通知へ届き、登録・同意・更新・削除はデスクトップ専用に留まる | コントロールパネル・VR UI・トレイメニュー生成の CPUI ヘッドレス試験 |

## 6. Revisit triggers（見直す条件）

- 特定の信頼済み入力プラグインに限り明示同意付きで他者向け出力へ流したい要望が出たとき（汚染昇格と送信者確認の個別 ADR が必要）。
- 段階 5 で音声ストリームや画面画像をプラグインへ渡す提案、または段階 6b・6c で外部カタログを導入する提案が出たとき（ADR-023 の Decision 項 3 の OS 隔離再検討トリガー）。
- 実運用でノード別の入力・イベント流量制限、フレームサイズ上限、アクションタイムアウトの調整が必要と分かったとき。

## 7. 未決のこと

- Windows および Linux の実機環境（システムトレイおよび SteamVR 実機オーバーレイを含む）での常駐プラグイン・入力ノード・画面アクションの動作確認は、ベータ試験およびリリース前確認で実施する。
