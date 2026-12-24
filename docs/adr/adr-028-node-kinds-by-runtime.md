---
date: 2026-12-24
status: accepted
era: rust-core
validity: current
implementation_status: implemented
implementation_checked: 2026-12-24
implementation_note: 種類の分け方、以前のファイルの読み込み、保存、実行を中核と画面に入れた。Linuxの自動試験と画面で確かめた。Windowsでのクラウドの音声認識と、利用者が起動するエンジンでの読み上げは、実機では確かめていない。
evidence:
  - docs/adr/adr-028-node-kinds-by-runtime.md
  - docs/spec/workflows.md
  - docs/spec/data-and-persistence.md
  - native/core/src/controller/messages/plan/runtimes.rs
  - native/core/src/controller/messages/plan/node_values.rs
  - native/core/tests/voice.rs
  - native/ui/src/node_graph/catalog.rs
---
# ADR-028: Give speech recognition and text to speech one kind of node for each runtime

[日本語版](#adr-028-音声認識と読み上げのノードをランタイムごとの種類に分ける日本語版)

Decision owners: the repository maintainers
Related: [ADR-022](adr-022-route-graph-main-window.md) (the node graph in the main window), [ADR-012](adr-012-audio-ai-runtime-consolidation.md) (which runtime runs which audio AI), [ADR-019](adr-019-voicevox-core-tts-runtime-exception.md) (VOICEVOX inside the app), [Workflows](../spec/workflows.md#a-kind-for-each-runtime), [Data formats and storage](../spec/data-and-persistence.md#workflow-preferences-and-consent)
Status: Accepted on 2026-12-24. What the maintainers have not decided is in section 7.

This ADR applies to the desktop app of this repository, ASTAROT. The premises are the CPUI app and the workflow files of schema 3, with 0.10.0 in beta.

## 1. Context

A workflow is a graph of nodes that the user edits and saves. The engine of speech recognition and the engine of Japanese text to speech were not a part of it: both were common settings. Speech recognition had one kind of node for five engines. Text to speech had three kinds, one general, one called VOICEVOX and one called Irodori, and none of the three chose what ran. A node called VOICEVOX read with speech.cpp when the settings said so.

So the name of a node could say something else than what ran, and the user had to know about a setting on another page to tell. A workflow also changed its engine when that setting changed for another workflow.

The five engines of recognition differ in what matters to the user. One recognizes on the PC, and the others send the audio to a service or a server.

## 2. Decision

1. **Speech recognition and text to speech are split by runtime, one kind of node for each feature and runtime.** The name of a node says both, such as "ASR (speech.cpp)" and "TTS (VOICEVOX)". A name never says a runtime that is not the one that runs.
2. **The node decides the engine.** It is not a value that can be set apart from the kind. The model, the device, the address and the key of an engine remain common settings.
3. **A saved workflow keeps working, and reading it changes nothing in its file.** A node saved before the split runs with the engine it ran with until then, which is the one the common settings choose, and is shown under the name of that engine.
4. **A version from before the split must not run a workflow of the new kinds with another engine than its nodes name.** It opens the workflow read-only.
5. **A new runtime for one of the two features is a new kind.** It is not an option of an existing kind.

The split covers speech recognition and text to speech. Translation takes its engine from the language preset of the workflow and keeps one kind.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| One kind for each feature, with the engine as a setting of the node | Fewer kinds, and an engine can be changed without a new node | The name and the setting can again say two things, which is the problem to solve. Whether audio leaves the PC would be a value inside the node |
| Keep the engine in the common settings and correct the name of the node by it | No change to the files | A workflow changes when a setting does, and two workflows cannot use different engines |

## 4. Consequences

- The graph says what runs and where the audio goes, without a look at the settings.
- Two workflows, or the microphone and "Listening" in one workflow, can use different engines.
- "Add a node" has more entries. On Linux it leaves out the engines that run on Windows only.
- Changing the engine in the settings no longer changes a workflow that has its own. The settings pages have to say so while such a workflow is applied.
- Files hold a kind for each runtime, so the name of a kind cannot be given to another runtime later.
- A user who goes back to an earlier version cannot edit the workflows saved with the new kinds there.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Name and engine | Every engine of the settings has one kind, and the node runs with the engine of its kind | Tests of the core (`runtimes.rs`, `native/core/tests/voice.rs`) |
| Files from before | They load without a change to the file, and run with the engine of the common settings | Tests of the core (`runtimes.rs`) |
| Windows | Recognition by a service, and speech with an engine the user starts, run from a node on a real PC | Check by hand before the first stable version with the split |

## 6. Revisit triggers

- Users ask to change the engine of a node without replacing it.
- A runtime takes over from another one, and the workflows with the old kind have to move.
- Translation gets an engine of its own for each node.

## 7. Open questions

These are listed under "Decisions needed" in the pull request that brings the split.

- Whether a workflow from before the split takes its engine when it is saved, as it does now, when it is loaded, or never.
- Whether adding a node of a recognition service asks for a confirmation of its own. Now the description of the kind says where the audio goes, and nothing is sent without an API key.
- Whether the voice of an engine is chosen in the node. Now it is the voice last chosen for the engine in the settings.

---

# ADR-028: 音声認識と読み上げのノードを、ランタイムごとの種類に分ける（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-022](adr-022-route-graph-main-window.md)（メインウィンドウのノードグラフ）、[ADR-012](adr-012-audio-ai-runtime-consolidation.md)（どの音声AIをどのランタイムで動かすか）、[ADR-019](adr-019-voicevox-core-tts-runtime-exception.md)（アプリ内のVOICEVOX）、[ワークフロー](../spec/workflows.md#ランタイムごとの種類)、[データ形式と保存](../spec/data-and-persistence.md#ワークフローの設定と同意)
Status: 2026-12-24に採用。保守担当者がまだ決めていないことは7にある。

このADRは、このリポジトリのデスクトップアプリASTAROTに当てはまる。前提はCPUIのアプリとスキーマ3のワークフローのファイルで、0.10.0はベータの段階にある。

## 1. Context（背景）

ワークフローは、利用者が編集して保存するノードのグラフである。音声認識のエンジンと、日本語の読み上げのエンジンはワークフローに含まれず、どちらも共通設定だった。音声認識のノードは、エンジンが5つあるのに種類は1つだった。読み上げのノードには、汎用のもの、VOICEVOXという名前のもの、Irodoriという名前のものの3種類があったが、どれを選んでも動くエンジンは決まらなかった。設定がspeech.cppなら、VOICEVOXという名前のノードもspeech.cppで読み上げた。

そのため、ノードの名前と実際に動くものが食い違うことがあり、見分けるには別のページの設定を知っている必要があった。また、あるワークフローのために設定を変えると、ほかのワークフローのエンジンも変わった。

音声認識の5つのエンジンには、利用者にとって大事な違いがある。1つはPCの中で認識し、ほかは音声をサービスやサーバーへ送る。

## 2. Decision（決定）

1. **音声認識と読み上げのノードをランタイムで分け、機能とランタイムの組み合わせごとに1つの種類にする。** ノードの名前は「ASR（speech.cpp）」「TTS（VOICEVOX）」のように両方を表す。実際に動くものと違うランタイムを名前に出さない。
2. **エンジンはノードが決める。** 種類と別に変えられる値にはしない。エンジンのモデル、処理デバイス、接続先、キーは、これまでどおり共通設定に置く。
3. **保存済みのワークフローはそのまま動き、読み込んでもファイルは変わらない。** 分ける前に保存したノードは、それまで動いていたエンジン、つまり共通設定のエンジンで動き、そのエンジンの名前で表示する。
4. **分ける前の版が、新しい種類のワークフローを、ノードの名前と違うエンジンで動かすことがないようにする。** 古い版では読み取り専用で開く。
5. **この2つの機能に新しいランタイムを足すときは、新しい種類にする。** 既存の種類の選択肢にはしない。

分けるのは音声認識と読み上げである。翻訳のエンジンはワークフローの言語プリセットで決まるので、種類は1つのままにする。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 機能ごとに1つの種類にし、エンジンをノードの設定にする | 種類が少なく、ノードを置き直さずにエンジンを変えられる | 名前と設定がまた食い違いうる。解こうとしている問題がそのまま残る。音声がPCの外へ出るかどうかも、ノードの中の値になる |
| エンジンは共通設定のままにし、ノードの名前をそれに合わせる | ファイルを変えなくてよい | 設定を変えるとワークフローも変わり、ワークフローごとに別のエンジンを使えない |

## 4. Consequences（影響）

- 何が動き、音声がどこへ行くかが、設定を見なくてもグラフで分かる。
- ワークフローごとに、また1つのワークフローのマイクと「聞き取り」で、別々のエンジンを使える。
- 「ノードを追加」の項目が増える。Linuxでは、Windowsでだけ動くエンジンを出さない。
- 設定でエンジンを変えても、エンジンの決まったワークフローは変わらない。そのワークフローを適用している間は、設定のページで知らせる必要がある。
- ファイルにランタイムごとの種類が残るので、種類の名前をあとで別のランタイムに使い回せない。
- 前の版に戻した利用者は、新しい種類で保存したワークフローをその版では編集できない。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 名前とエンジン | 設定にあるエンジンのそれぞれに種類が1つあり、ノードは種類のとおりのエンジンで動く | 中核の試験（`runtimes.rs`、`native/core/tests/voice.rs`） |
| 以前のファイル | ファイルを変えずに読み込め、共通設定のエンジンで動く | 中核の試験（`runtimes.rs`） |
| Windows | サービスでの音声認識と、利用者が起動したエンジンでの読み上げが、実機でノードから動く | 分けたあとの最初の正式版までに手で確かめる |

## 6. Revisit triggers（見直す条件）

- ノードを置き直さずにエンジンを変えたいという要望が届く。
- あるランタイムが別のランタイムに置き換わり、前の種類のワークフローを移す必要が出る。
- 翻訳のエンジンをノードごとに選べるようにする。

## 7. Open questions（未決定）

種類を分けるプルリクエストの「判断が要ること」に挙げている。

- 分ける前のワークフローのエンジンを、いまのように保存のときに決めるか、読み込みのときに決めるか、決めずに設定に従わせ続けるか。
- 音声認識のサービスのノードを足すときに、確認を挟むか。いまは種類の説明に送り先を書いていて、APIキーがなければ何も送らない。
- 読み上げの声をノードで選べるようにするか。いまは、設定でそのエンジンに最後に選んだ声を使う。
