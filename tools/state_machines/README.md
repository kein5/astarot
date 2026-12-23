# State machine definitions

[日本語版](#状態機械の定義日本語版)

Each file here defines one state machine of ASTAROT: its states and the transitions between them, with what causes each transition. `tools/spec_diagrams.py` draws `docs/spec/reference/state-machines.md` from these files (decision 3 of [docs/design/reference-diagrams/README.md](../../docs/design/reference-diagrams/README.md)). A test next to the code checks each file against the real state machine, so a definition cannot drift from the code without a test failing.

| File | State machine | Code | Test that checks the file |
|---|---|---|---|
| `bundled-server.toml` | A bundled speech.cpp server, and its slot in the hub | `native/speech-server/src/server.rs`, `servers.rs` | `native/speech-server/tests/state_machine.rs` |
| `voice-route.toml` | The mute control of the managed voice route | `native/audio-routing/src/voice_route.rs` | `native/audio-routing/src/voice_route/tests/conformance.rs` |
| `talk-ai-conversation.toml` | A Talk AI conversation | `native/talk-ai/src/conversation.rs` | `native/talk-ai/tests/state_machine.rs` |

## Fields

The top of a file describes the machine.

| Field | Meaning |
|---|---|
| `title`, `title_ja` | Its name, in English and in Japanese |
| `summary`, `summary_ja` | What it controls, in one paragraph |
| `code` | The files that hold it, from the repository's root |
| `test` | The test that checks this file against the code |
| `generation`, `generation_ja` | Optional: how a generation number keeps a late call from acting on a newer state |

Each `[[state]]` is one state.

| Field | Meaning |
|---|---|
| `id` | The state's name, as the code names it: the variant of the enum that holds the state. Letters, digits and `_` |
| `description`, `description_ja` | What holds in this state |

Each `[[transition]]` is one transition, or the same transition from several states.

| Field | Meaning |
|---|---|
| `id` | The transition's name. The test has a driver of the same name, which takes the real machine through it |
| `from` | The state it leaves: a state's `id`, a list of them, or `"[*]"` for a machine being made |
| `to` | The state it enters: a state's `id`, or `"[*]"` for a machine that is done (nothing changes it any more) |
| `event`, `event_ja` | What causes it: a call, a message or something the system observes. The English text is the label in the diagram, so keep it short |
| `guard`, `guard_ja` | Optional: the condition under which the event causes it |
| `effect`, `effect_ja` | Optional: what the machine does as it changes |

A text is one line, without spaces at either end, and an optional text is given in both languages or not at all. Write the Japanese texts in the plain form (である・する), as the Japanese version of `docs/spec/` is written (`docs/writing/japanese-guideline.md`).

## Changing a state machine

When you change a state or a transition in the code, change its definition here in the same pull request, and its driver in the test. The test fails when the definition names a state the code does not have, misses one the code has, has a transition without a driver or a driver without a transition, or when a driver does not take the machine from `from` to `to`. Then regenerate the page with `python tools/spec_diagrams.py --write`.

---

# 状態機械の定義（日本語版）

ここにある各ファイルは、ASTAROTの状態機械を1つずつ定義します。状態と、状態の間の遷移と、それぞれの遷移を起こすものを書きます。`tools/spec_diagrams.py`が、これらのファイルから`docs/spec/reference/state-machines.md`を描きます（[docs/design/reference-diagrams/README.md](../../docs/design/reference-diagrams/README.md)の決定3）。コードの隣にある試験が各ファイルを本物の状態機械と突き合わせるので、定義がコードからずれれば試験が落ちます。

| ファイル | 状態機械 | コード | ファイルを確かめる試験 |
|---|---|---|---|
| `bundled-server.toml` | 同梱のspeech.cppのサーバーと、管理の中のその枠 | `native/speech-server/src/server.rs`、`servers.rs` | `native/speech-server/tests/state_machine.rs` |
| `voice-route.toml` | 管理された声の経路のミュートの制御 | `native/audio-routing/src/voice_route.rs` | `native/audio-routing/src/voice_route/tests/conformance.rs` |
| `talk-ai-conversation.toml` | おしゃべりAIの会話 | `native/talk-ai/src/conversation.rs` | `native/talk-ai/tests/state_machine.rs` |

## 欄

ファイルの先頭には、その状態機械の説明を書きます。

| 欄 | 意味 |
|---|---|
| `title`、`title_ja` | 英語と日本語の名前 |
| `summary`、`summary_ja` | 何を制御するかを1段落で |
| `code` | それを持つファイル。リポジトリのルートからのパス |
| `test` | このファイルをコードと突き合わせる試験 |
| `generation`、`generation_ja` | 任意。遅れて来た呼び出しが新しい状態に働くのを、世代の番号でどう防ぐか |

`[[state]]`は、それぞれ1つの状態です。

| 欄 | 意味 |
|---|---|
| `id` | コードでの状態の名前。状態を持つenumの値の名前で、英字、数字、`_`を使う |
| `description`、`description_ja` | この状態のときに成り立つこと |

`[[transition]]`は、それぞれ1つの遷移か、いくつかの状態からの同じ遷移です。

| 欄 | 意味 |
|---|---|
| `id` | 遷移の名前。試験には同じ名前のドライバーがあり、本物の状態機械にその遷移を通らせる |
| `from` | 出る状態。状態の`id`か、その並びか、状態機械が作られるときの`"[*]"` |
| `to` | 入る状態。状態の`id`か、終わった状態機械（もう何も変わらない）の`"[*]"` |
| `event`、`event_ja` | 遷移を起こすもの。呼び出し、メッセージ、システムが見つけたこと。英語の文は図のラベルになるので、短くする |
| `guard`、`guard_ja` | 任意。その出来事が遷移を起こす条件 |
| `effect`、`effect_ja` | 任意。変わるときに状態機械がすること |

文はどれも1行で、両端に空白を入れません。任意の文は、2つの言語の両方に書くか、どちらにも書きません。日本語の文は、`docs/spec/`の日本語版と同じく、である・する体で書きます（`docs/writing/japanese-guideline.md`）。

## 状態機械を変えるとき

コードの状態か遷移を変えたら、同じプルリクエストで、ここの定義と、試験のドライバーも変えます。定義にコードにない状態がある、コードにある状態が定義にない、ドライバーのない遷移か遷移のないドライバーがある、ドライバーが状態機械を`from`から`to`へ移さない、のどれかなら試験が落ちます。そのあと、`python tools/spec_diagrams.py --write`でページを作り直します。
