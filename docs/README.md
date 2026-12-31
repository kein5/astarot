# Index of the documents

[日本語版](#文書の索引日本語版)

This page lists where each kind of document in this repository is, and which documents are current. It says what a document is for, not what it decides; the document itself is authoritative.

To find what to read for a change, start from the table in [`AGENTS.md`](../AGENTS.md). For how to use the app, read the [user guide](https://kein5.github.io/astarot/en/).

## Folders and single files

| Place | What it holds | State |
|---|---|---|
| [`PRODUCT.md`](../PRODUCT.md), [`DESIGN.md`](../DESIGN.md) (repository root) | What the product is for, and how it looks and behaves | Current |
| [`spec/`](spec/README.md) | What works how: features, API, data formats, contracts | Current. Generated lists are in `spec/reference/` |
| [`adr/`](adr/README.md) | Design decisions and the reasons for them | Each ADR states its own validity |
| [`internals/`](#documents-in-internals) | How the core, the packages, the models and the platforms work, and the steps for building and checking them | Current. Sections with a date describe that date |
| [`design/`](#documents-in-design) | Designs and proposals for screens and components | Mostly records; see the table |
| [`records/`](#documents-in-records) | Dated measurements, investigations and inventories | Records. They are not updated |
| [`release-notes/`](release-notes/README.md) | The notes of each stable release and their format | One file per version |
| [`testing/overview.md`](testing/overview.md) | What the tests cover and what the shields in the README mean | Current |
| [`writing/`](writing/english-guideline.md) | How to write [English](writing/english-guideline.md) and [Japanese](writing/japanese-guideline.md) in this repository | Current |
| [`brand/`](brand/README.md) | The logo, the icons and the mascot | Current |
| [`readmes/`](readmes/README.ja.md) | The Japanese README and the images of both READMEs | Current |
| [`ci/workflow-audit-2026-11-29.md`](ci/workflow-audit-2026-11-29.md) | An audit of the GitHub Actions workflows | Record |
| [`development.md`](development.md) | The development environment, the checks and the commit format | Current |
| [`readme_build.md`](readme_build.md) | Building on Windows, and the CI workflows | Current |
| [`agent-tools.md`](agent-tools.md) | The tools that coding agents use here | Current |
| [`release-draft-template.md`](release-draft-template.md) | The checklist put into each release draft | Current |
| [`typescript-migration.md`](typescript-migration.md) | The move of the former React UI to TypeScript | Record |
| [`ocr_model_license.md`](ocr_model_license.md) | The upstream chat bubble detection model that was removed in 0.2.0 | Record |
| `README.md` of a crate in `native/` or a tool in `tools/`, for example [`native/core`](../native/core/README.md) | What that crate or tool does, how to run it and its tests | Current. Sections with a date describe that date. Not every crate or tool has one |

## Documents in `internals/`

| Document | What it is about |
|---|---|
| [`core.md`](internals/core.md) | The Rust backend core: how it is divided and where the details are |
| [`vr-keyboard-protocol.md`](internals/vr-keyboard-protocol.md) | How a VR keyboard sends confirmed text (protocol 2 draft) |
| [`project-rename.md`](internals/project-rename.md) | Names, identifiers and storage locations |
| [`publication-and-upstream.md`](internals/publication-and-upstream.md) | Publishing, and the relationship to upstream VRCT |
| [`release-candidates.md`](internals/release-candidates.md) | Release candidates, drafts and the checks before publishing |
| [`licensing.md`](internals/licensing.md) | The license register of bundled parts and models |
| [`model-downloads.md`](internals/model-downloads.md) | The download screens, consent and the catalog |
| [`linux-build-pipeline.md`](internals/linux-build-pipeline.md), [`appimage.md`](internals/appimage.md) | Linux packages and GUI tests on a real machine |
| [`platform-constraints.md`](internals/platform-constraints.md), [`platform-verification.md`](internals/platform-verification.md) | What each platform requires, and what was checked on it |
| [`pipeline-latency-tracking.md`](internals/pipeline-latency-tracking.md) | Continuous measurement of the voice pipeline's latency |
| [`plugin-development.md`](internals/plugin-development.md) | Authoring, packing into `.astarot-plugin` archives, and validating `protocol: 2` plugins, with `astarot-plugin-sdk` and official Rust/Go samples |

## Documents in `design/`

| Document | What it is about | State |
|---|---|---|
| [`components/segal-theme.md`](design/components/segal-theme.md) | The colors of the CPUI kit and the rules they follow | Current |
| [`hotkey-actions.md`](design/hotkey-actions.md) | Four more actions for global hotkeys | Decided, not implemented |
| [`talk-ai-and-hexagram-polish-2026-11-29.md`](design/talk-ai-and-hexagram-polish-2026-11-29.md) | Talk AI and the hexagram overlay | Record of an implemented design |
| [`talk-ai-proxy-conversation-2026-11-30.md`](design/talk-ai-proxy-conversation-2026-11-30.md) | Talk AI's proxy conversation mode | Record of an implemented design |
| [`information-architecture/`](design/information-architecture/README.md) and its [usage presets](design/information-architecture/usage-presets-review-2026-11-30.md) | What goes on which screen, and the presets by use | Record (React UI) |
| [`quick-chat-design.md`](design/quick-chat-design.md) | The Quick Chat window | Record (React UI) |
| [`main-layout-audit/`](design/main-layout-audit/README.md), [`main-layout-revision/`](design/main-layout-revision/README.md) | The main page's layout before and after 0.5.0 | Record (React UI) |
| [`components/`](design/components/README.md), [`hand-built-inventory.md`](design/components/hand-built-inventory.md), [`shadcn-alignment.md`](design/components/shadcn-alignment.md) | The components of the React UI | Record (React UI) |
| [`components/segal-inventory.md`](design/components/segal-inventory.md) | The components of the CPUI kit up to 2026-12-15 | Record |
| [`site-redesign/`](design/site-redesign/README.md) and its [inventory](design/site-redesign/inventory.md) | The redesign of the user guide | Record |
| [`reference-diagrams/`](design/reference-diagrams/README.md) | The generated diagrams in the specification | Record of an implemented design |

## Documents in `records/`

| Topic | Documents |
|---|---|
| The core and its paths | [Core integration](records/core-integration.md), [read-decide-write inventory](records/atomicity-inventory-2026-12-10.md), [realtime path risks](records/realtime-path-risks-2026-12-11.md), [architecture evaluation](records/architecture-evaluation-2026-10-27.md) |
| Latency and load | [Voice pipeline](records/pipeline-latency-2026-11-18.md), [speech recognition to captions](records/asr-caption-2026-12-14.md), [captions and speech under load](records/concurrent-load-2026-12-15.md) (its data is in the folder of the same name), [measurement procedures](records/benchmarks.md) |
| Voice conversion | [Execution providers](records/rvc-execution-providers-2026-11-20.md), [lower latency](records/rvc-low-latency-2026-11-20.md), [pinned base models](records/rvc-base-artifacts.proposal.json) |
| Speech recognition and speakers | [Speaker diarization](records/speaker-diarization-2026-11-13.md), [pinned speech.cpp bundle](records/speechcpp-bundle-report.md), [stopping the speech server on Windows](records/speech-server-stop-windows-2026-12-03.md) |
| Translation | [Local translation on the GPU](records/local-translation-gpu-2026-11-18.md), [TranslateGemma](records/translategemma.md), [LLM runtime](records/translation-llm-runtime-plan.md), [web translators](records/web-translators-research.md) |
| Runtimes and the UI's base | [Inference runtimes](records/inference-runtime-comparison.md), [three UI bases](records/ui-base-prototypes-2026-12-05.md), [the README's measurements](records/readme-performance-2026-12-13.md) |
| The CPUI app's screens | [Controls left after the switch](records/cpui-feature-gaps-2026-12-15.md), [where searchable settings belong](records/sidebar-settings-2026-12-20.md) |
| Windows | [Field tests](records/windows-field-tests.md), [voice features](records/windows-voice-report.md), [changes not yet checked](records/windows-pending-checks.md), [a single package](records/single-package.md) |
| Names | [Display name](records/astarot-rename-inventory.md), [repository](records/repository-rename.md) |

## When you add a document

Add it to the table of its folder here. A document without a row or a link from another document is hard to find. Where a new document belongs is in the `docs` skill ([`skills/docs/SKILL.md`](../skills/docs/SKILL.md)).

---

# 文書の索引（日本語版）

このリポジトリの文書がどこにあり、どれが今の状態を書いたものかを並べます。ここに書くのは何についての文書かだけです。内容は、それぞれの文書が正本です。

変更に合わせて読む文書を探すときは、[`AGENTS.md`](../AGENTS.md)の表から始めてください。アプリの使い方は[ユーザーガイド](https://kein5.github.io/astarot/ja/)にあります。

## フォルダーと単独のファイル

| 場所 | 中身 | 状態 |
|---|---|---|
| [`PRODUCT.md`](../PRODUCT.md)、[`DESIGN.md`](../DESIGN.md)（リポジトリの直下） | 製品の目的と、見た目と操作 | 現行 |
| [`spec/`](spec/README.md) | 何がどう動くか。機能、API、データ形式、契約 | 現行。生成した一覧は`spec/reference/`にある |
| [`adr/`](adr/README.md) | 設計の判断と理由 | 有効かどうかは各ADRに書いてある |
| [`internals/`](#internals-の文書) | 中核、配布物、モデル、対応環境のしくみと、ビルドと確認の手順 | 現行。日付のある節はその日の状態 |
| [`design/`](#design-の文書) | 画面と部品の設計と提案 | 多くは記録。下の表を参照 |
| [`records/`](#records-の文書) | 日付付きの計測、調査、棚卸し | 記録。更新しない |
| [`release-notes/`](release-notes/README.md) | 正式版ごとのリリースノートと書式 | 版ごとに1ファイル |
| [`testing/overview.md`](testing/overview.md) | 試験の範囲と、READMEのシールドの意味 | 現行 |
| [`writing/`](writing/japanese-guideline.md) | このリポジトリでの[英語](writing/english-guideline.md)と[日本語](writing/japanese-guideline.md)の書き方 | 現行 |
| [`brand/`](brand/README.md) | ロゴ、アイコン、マスコット | 現行 |
| [`readmes/`](readmes/README.ja.md) | 日本語のREADMEと、両方のREADMEの画像 | 現行 |
| [`ci/workflow-audit-2026-11-29.md`](ci/workflow-audit-2026-11-29.md) | GitHub Actionsのワークフローの監査 | 記録 |
| [`development.md`](development.md) | 開発環境、検査、コミットの形式 | 現行 |
| [`readme_build.md`](readme_build.md) | Windowsでのビルドと、CIのワークフロー | 現行 |
| [`agent-tools.md`](agent-tools.md) | エージェントが使う道具 | 現行 |
| [`release-draft-template.md`](release-draft-template.md) | リリースの下書きに入れる確認事項 | 現行 |
| [`typescript-migration.md`](typescript-migration.md) | 以前のReactの画面をTypeScriptへ移した計画 | 記録 |
| [`ocr_model_license.md`](ocr_model_license.md) | 0.2.0で外した、上流のチャット吹き出し検出モデル | 記録 |
| `native/`のクレートと`tools/`の道具の`README.md`。例: [`native/core`](../native/core/README.md) | そのクレートや道具がすること、動かし方、試験 | 現行。日付のある節はその日の状態。README のないクレートや道具もある |

## `internals/` の文書

| 文書 | 内容 |
|---|---|
| [`core.md`](internals/core.md) | Rustの中核。分け方と、詳しいことの場所 |
| [`vr-keyboard-protocol.md`](internals/vr-keyboard-protocol.md) | VRキーボードから確定テキストを送る手順（プロトコル2の草案） |
| [`project-rename.md`](internals/project-rename.md) | 名前、識別子、保存先 |
| [`publication-and-upstream.md`](internals/publication-and-upstream.md) | 公開と、上流のVRCTとの関係 |
| [`release-candidates.md`](internals/release-candidates.md) | 配布候補、下書き、公開前の確認 |
| [`licensing.md`](internals/licensing.md) | 同梱物とモデルのライセンスの台帳 |
| [`model-downloads.md`](internals/model-downloads.md) | 取得の画面、同意、カタログ |
| [`linux-build-pipeline.md`](internals/linux-build-pipeline.md)、[`appimage.md`](internals/appimage.md) | Linuxの配布物と、実機でのGUIの試験 |
| [`platform-constraints.md`](internals/platform-constraints.md)、[`platform-verification.md`](internals/platform-verification.md) | 対応環境ごとの制約と、確認の記録 |
| [`pipeline-latency-tracking.md`](internals/pipeline-latency-tracking.md) | 音声パイプラインの遅延の継続計測 |
| [`plugin-development.md`](internals/plugin-development.md) | `protocol: 2` プラグインの作成・`.astarot-plugin` 梱包・検証手順、`astarot-plugin-sdk` とRust・Go公式サンプル集 |

## `design/` の文書

| 文書 | 内容 | 状態 |
|---|---|---|
| [`components/segal-theme.md`](design/components/segal-theme.md) | CPUI版のキットの色と、その決まり | 現行 |
| [`hotkey-actions.md`](design/hotkey-actions.md) | グローバルホットキーに足す4つの操作 | 決定済み、未実装 |
| [`talk-ai-and-hexagram-polish-2026-11-29.md`](design/talk-ai-and-hexagram-polish-2026-11-29.md) | おしゃべりAIと六芒星のオーバーレイ | 実装した設計の記録 |
| [`talk-ai-proxy-conversation-2026-11-30.md`](design/talk-ai-proxy-conversation-2026-11-30.md) | おしゃべりAIの代理会話モード | 実装した設計の記録 |
| [`information-architecture/`](design/information-architecture/README.md)と[用途別プリセット](design/information-architecture/usage-presets-review-2026-11-30.md) | 何をどの画面に置くかと、用途別のプリセット | 記録（Reactの画面） |
| [`quick-chat-design.md`](design/quick-chat-design.md) | チャット入力の小窓 | 記録（Reactの画面） |
| [`main-layout-audit/`](design/main-layout-audit/README.md)、[`main-layout-revision/`](design/main-layout-revision/README.md) | 0.5.0の前後のメイン画面の配置 | 記録（Reactの画面） |
| [`components/`](design/components/README.md)、[`hand-built-inventory.md`](design/components/hand-built-inventory.md)、[`shadcn-alignment.md`](design/components/shadcn-alignment.md) | Reactの画面の部品 | 記録（Reactの画面） |
| [`components/segal-inventory.md`](design/components/segal-inventory.md) | 2026-12-15までのCPUI版のキットの部品 | 記録 |
| [`site-redesign/`](design/site-redesign/README.md)と[棚卸し](design/site-redesign/inventory.md) | ユーザーガイドの再設計 | 記録 |
| [`reference-diagrams/`](design/reference-diagrams/README.md) | 仕様書に載せる図の自動生成 | 実装した設計の記録 |

## `records/` の文書

| 話題 | 文書 |
|---|---|
| 中核と経路 | [中核の統合](records/core-integration.md)、[読み→判断→書き込みの棚卸し](records/atomicity-inventory-2026-12-10.md)、[リアルタイム経路の危うい順序](records/realtime-path-risks-2026-12-11.md)、[アーキテクチャ評価](records/architecture-evaluation-2026-10-27.md) |
| 遅延と負荷 | [音声パイプライン](records/pipeline-latency-2026-11-18.md)、[音声認識から字幕まで](records/asr-caption-2026-12-14.md)、[併用時の字幕と音声](records/concurrent-load-2026-12-15.md)（データは同じ名前のフォルダー）、[計測手順](records/benchmarks.md) |
| 声質変換 | [推論の実行方式](records/rvc-execution-providers-2026-11-20.md)、[低遅延化](records/rvc-low-latency-2026-11-20.md)、[固定した基礎モデル](records/rvc-base-artifacts.proposal.json) |
| 音声認識と話者 | [話者分離](records/speaker-diarization-2026-11-13.md)、[固定したspeech.cpp](records/speechcpp-bundle-report.md)、[Windowsでの音声サーバーの停止](records/speech-server-stop-windows-2026-12-03.md) |
| 翻訳 | [ローカル翻訳のGPU](records/local-translation-gpu-2026-11-18.md)、[TranslateGemma](records/translategemma.md)、[LLMの実行基盤](records/translation-llm-runtime-plan.md)、[ウェブ翻訳](records/web-translators-research.md) |
| ランタイムと画面の基盤 | [推論ランタイム](records/inference-runtime-comparison.md)、[画面の基盤3つの試作](records/ui-base-prototypes-2026-12-05.md)、[READMEの測定値](records/readme-performance-2026-12-13.md) |
| CPUI版の画面 | [移行後に残った操作](records/cpui-feature-gaps-2026-12-15.md)、[検索できる設定の配置](records/sidebar-settings-2026-12-20.md) |
| Windows | [実機試験](records/windows-field-tests.md)、[音声機能](records/windows-voice-report.md)、[未確認の変更](records/windows-pending-checks.md)、[配布物の一本化](records/single-package.md) |
| 名前 | [表示名](records/astarot-rename-inventory.md)、[リポジトリ名](records/repository-rename.md) |

## 文書を足すとき

足した文書は、ここの該当するフォルダーの表に載せます。表にも、ほかの文書からのリンクにも載っていない文書は見つけにくくなります。新しい文書の置き場所は、`docs`スキル（[`skills/docs/SKILL.md`](../skills/docs/SKILL.md)）にあります。
