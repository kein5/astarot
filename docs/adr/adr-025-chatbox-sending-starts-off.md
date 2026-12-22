---
date: 2026-12-23
status: accepted
era: rust-core
validity: current
implementation_status: implemented
implementation_checked: 2026-12-23
evidence:
  - docs/adr/adr-025-chatbox-sending-starts-off.md
  - docs/spec/contracts.md
  - docs/spec/cross-cutting.md
  - native/core/src/config/schema.rs
  - native/core/tests/config_versions.rs
  - native/core/tests/messages.rs
---
# ADR-025: Start a new install with sending to VRChat's chatbox off

[日本語版](#adr-025-新しいインストールではvrchatのチャットボックスへの送信をオフで始める日本語版)

Decision owners: the repository maintainers
Related: PR #2525 (the change and the record of its decisions), [ADR-022](adr-022-route-graph-main-window.md) (the consent of a workflow's nodes), CT-18 in [Contracts](../spec/contracts.md), [Consent and sending data out](../spec/cross-cutting.md#consent-and-sending-data-out), `PRODUCT.md`
Status: Accepted (2026-12-22, recorded in PR #2525). It first shipped in 0.10.0-beta.2. On 2026-12-23 the maintainers decided to record it as an ADR.

## 1. Context

"Send message to VRChat" decides whether text goes to VRChat's chatbox, where the people around the user read it. Up to 0.10.0-beta.1 it was on in a new install.

Starting speech recognition from Settings asks for no consent, because the first consent for the chatbox is kept on the chatbox node of a workflow, and no workflow is applied after a start. So on a new install, the first press of "Start" sent what the microphone heard to other people, although the user had not chosen to send anything. `PRODUCT.md` says that the app does not send messages on its own.

## 2. Decision

1. **A new install starts with sending off.** Nothing goes to VRChat's chatbox until the user turns the switch on. This covers the microphone, typed text, Quick Chat and the typing indicator.
2. **Settings that say nothing valid about it are read as off**: no file, a file that cannot be read, a missing key or a value that is not a boolean.
3. **A saved value is kept.** An update turns sending off for nobody who has it on.
4. **Turning the switch on asks for no further consent.** The switch itself is the choice. The consent of a workflow's chatbox node is separate and does not change.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep sending on by default | Chat works right after installing | The first use can send speech that the user did not mean to send, and it cannot be taken back |
| Turn off saved values that came from the old default | Bring users of earlier versions to the new default | Every earlier version saved the switch as on, so a choice cannot be told from a default. The users who rely on sending would lose it in an update |
| Ask for consent when the switch is turned on | A dialog at the switch | The user has just chosen to send. A second question adds nothing |

## 4. Consequences

- Sending to VRChat, one of the main uses of the app, now takes one more step in a new install. The first setup guide and the screens have to name that step, or users will think that sending is broken.
- Users who started an earlier version once keep sending on, and may not know it. The release notes of the first version with this change have to say so.
- A new output that reaches other people starts off too, by the same reasoning.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Default | Without a saved value, nothing is sent from any input | The tests named in CT-18 |
| Saved choice | A saved value is read as it is | The tests named in CT-18 |
| Guidance | The first setup page of the guide and the release notes name the switch | Review before 0.10.0 is published |

## 6. Revisit triggers

- Many new users report that sending does not work, and the guidance does not help.
- The first setup asks where the text should go. The default could then follow the answer.

## 7. Open questions

- None at the time of writing.

---

# ADR-025: 新しいインストールでは、VRChatのチャットボックスへの送信をオフで始める（日本語版）

Decision owners: リポジトリの保守担当者
Related: PR #2525（変更と判断の記録）、[ADR-022](adr-022-route-graph-main-window.md)（ワークフローのノードの同意）、[契約](../spec/contracts.md)のCT-18、[同意と外部への送信](../spec/cross-cutting.md#同意と外部への送信)、`PRODUCT.md`
Status: 採用（2026-12-22、PR #2525に記録）。0.10.0-beta.2で初めて配布した。2026-12-23に、保守担当者がADRとして記録すると決めた。

## 1. Context（背景）

「VRChatにメッセージを送信する」は、文をVRChatのチャットボックスへ送るかを決める。チャットボックスの文は、周りの人が読む。0.10.0-beta.1までは、新しいインストールでオンだった。

設定から音声認識を始めるときには、同意を求めない。チャットボックスの最初の同意はワークフローのチャットボックスのノードに記録し、起動した直後はワークフローを適用していないからである。そのため新しいインストールでは、利用者が送信を選んでいなくても、最初に「開始」を押すと、マイクの文がほかの人へ送られていた。`PRODUCT.md`は、アプリが勝手にメッセージを送らないとしている。

## 2. Decision（決定）

1. **新しいインストールでは、送信をオフで始める。** 利用者がスイッチをオンにするまで、VRChatのチャットボックスへ何も送らない。マイク、手入力の文、Quick Chat、入力中の表示のすべてに当てはまる。
2. **送信について有効な値がない設定は、オフとして読む。** ファイルがない、読めない、キーがない、値が真偽値でない場合である。
3. **保存した値は変えない。** オンにしている利用者の送信を、更新でオフにしない。
4. **スイッチをオンにするときに、さらに同意を求めない。** スイッチを押すことが選択である。ワークフローのチャットボックスのノードの同意は別にあり、変わらない。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 既定をオンのままにする | 入れてすぐにチャットが使える | 最初に使ったときに、送るつもりのない話が送られることがある。送ったものは取り消せない |
| 前の既定で保存された値もオフにする | 前の版の利用者も新しい既定にそろえる | 前の版はどれもオンを保存しているので、選んだオンと既定のオンを区別できない。送信を使っている人が、更新で送れなくなる |
| スイッチをオンにするときに同意を求める | スイッチにダイアログを付ける | 利用者は送ることを選んだところである。もう一度聞いても得るものがない |

## 4. Consequences（影響）

- VRChatへの送信はアプリの主な使い方の1つで、新しいインストールでは手順が1つ増える。最初の設定の案内と画面でその手順を示さないと、送信が動かないと受け取られる。
- 前の版を一度でも起動した利用者は、送信がオンのままである。本人が気付いていないこともある。この変更が入る最初の版のリリースノートに書く必要がある。
- ほかの人に届く出力を新しく足すときも、同じ理由でオフから始める。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 既定 | 保存した値がなければ、どの入力からも送らない | CT-18に挙げた試験 |
| 保存した選択 | 保存した値をそのまま読む | CT-18に挙げた試験 |
| 案内 | マニュアルの最初の設定のページとリリースノートに、このスイッチが載っている | 0.10.0を公開する前の見直し |

## 6. Revisit triggers（見直す条件）

- 送信が動かないという報告が新しい利用者から多く届き、案内では減らない。
- 最初の設定で、文をどこへ送るかを聞くようになる。そのときは答えに合わせて既定を決められる。

## 7. 未決のこと

- 書いた時点ではない。
