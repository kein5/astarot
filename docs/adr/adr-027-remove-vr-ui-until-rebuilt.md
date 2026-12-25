---
date: 2026-12-23
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-12-23
implementation_note: VR UIは取り除いた。作り直しは、手首のランチャーと、それが開くパネル（ワークフロー、ログ、リソース、設定、通知）まで入れた（VR_LAUNCHER、既定はオン）。経路のスイッチと、読み上げのほかの出力の音量はVRの中にはない。字幕のログも作り直したVR UIも、SteamVRの実機では確かめていない。
evidence:
  - docs/adr/adr-027-remove-vr-ui-until-rebuilt.md
  - docs/adr/adr-021-native-ui-on-cpui.md
  - docs/spec/contracts.md
  - docs/spec/data-and-persistence.md
  - native/core/src/config/persistence.rs
  - native/core/tests/config_versions.rs
  - native/core/tests/vr_overlay.rs
  - native/vr-overlay
  - native/ui/src/vr_ui.rs
  - native/app/tests/vr_ui.rs
---
# ADR-027: Remove the VR UI until it is rebuilt to fit the node graph

[日本語版](#adr-027-vr-uiをノードグラフに合わせて作り直すまで取り除く日本語版)

Decision owners: the repository maintainers
Related: [ADR-021](adr-021-native-ui-on-cpui.md) (the UI on CPUI; this ADR changes one part of it), PR #2591 (the removal, with the record of the decisions), PR #2584 (the removal of the hexagram overlay), [ADR-022](adr-022-route-graph-main-window.md) (the node graph in the main window), Issue #1892 (how the overlays are drawn), [Contracts](../spec/contracts.md), [Data formats and storage](../spec/data-and-persistence.md), `AGENTS.md`, `PRODUCT.md`
Status: Accepted on 2026-12-23. The decision and the answers on its details are in the comments on PR #2591.

> **Implementation note** (added on 2026-12-23): the rebuild has started. The first part is a launcher on the left wrist and a panel that turns workflows on and off ([UC-13](../spec/use-cases.md#uc-13-view-and-operate-in-vr)). It uses the workflows of the node graph, not the windows of 0.8.x, and has a setting of its own (`VR_LAUNCHER`, on by default), so decision 5 stays as it is: nothing takes over the values of the earlier settings. CT-24 has tests for it again. Where this ADR says that the app has no VR UI, it describes the time before that part. The launcher then got the inputs and the outputs, and the panel got the log, the resources, a few settings with the volume of text to speech, and the notifications. The switches of each route and the volumes of the other outputs have no screen inside VR, and section 7 stays open for them. The body below has not been rewritten.

This ADR applies to the desktop app of this repository, ASTAROT. The premises are the CPUI app of ADR-021 after 0.9.0, with 0.10.0 in beta.

## 1. Context

The VR UI is the launcher on the user's wrist and the windows that SteamVR shows inside VR. It is separate from the captions in SteamVR, which work without it.

In 0.8.x the VR UI had switches for the features and windows for the log, the languages, the routes, inputs and outputs, and its own settings. In 0.9.0, the first stable version on CPUI, it had only the log: buttons that open it, close it and bring it back. The 0.10.0 betas added "Stop all" and a button that stops saving to files.

ADR-021, section 2 (Decision), item 3 (a CPUI screen keeps the policy, the colors, the roles, the names and the way settings save), says that the VR UI keeps its behavior. To follow it, the windows of 0.8.x would have to come back.

Those windows were made for a fixed set of switches and routes. The main window has since become a node graph, in which the user edits the routes ([ADR-022](adr-022-route-graph-main-window.md)), and the maintainers expect the old VR UI to get in the way of the graph in many places.

The same decision removes the hexagram overlay of 0.8.x (PR #2584). CPUI never drew that overlay, so this ADR does not cover it.

## 2. Decision

1. **The VR UI is removed from the app, and is to be rebuilt to fit the node graph.** Until then the app has no launcher and no windows inside VR.
2. **This changes ADR-021, section 2 (Decision), item 3 (a CPUI screen keeps the policy, the colors, the roles, the names and the way settings save), for the VR UI only.** The VR UI of 0.8.x and 0.9.0 is no longer behavior that has to be kept or brought back as it was. The rest of that item stays, and it applies to the rebuilt VR UI too.
3. **The VR UI stays on the list of what the project protects.** `AGENTS.md`, `PRODUCT.md` and contract CT-24 go on naming it, because it is to be rebuilt.
4. **The captions in SteamVR stay as they are**, and the user can still move and resize them with the controllers.
5. **Settings files of earlier versions stay readable.** The settings of the VR UI are ignored and leave the file at the next save. Nothing takes over their values.
6. **What the VR UI shared with the audio routes stays.** The switches of each route and the output volumes keep their saved values and their effect, although only the VR UI of 0.8.x had a screen for them.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep the VR UI until the rebuilt one is ready | Users in VR lose nothing in between | Work on the graph would have to carry along a UI that is going to be replaced |
| Remove moving the captions with the controllers as well | One input path less in the overlay. The position is set with numbers in Settings | It belongs to the captions and works with the VR UI turned off |
| Reset the route switches and the output volumes, and remove their settings | No saved value stays in effect without a screen that can change it | They are part of the audio routes. A screen for them can come with the rebuilt VR UI or on the desktop |

## 4. Consequences

- Work on the node graph no longer needs a matching change in a second UI inside VR.
- In VR, the user can no longer open the log or bring it back from the wrist. "Stop all" and the button that stops saving, which only the betas had there, remain on the desktop. Hotkeys for "Stop all", for stopping speech and for mute can still be assigned.
- Users of 0.9.0 lose the VR UI in an update. The user guide says that it is part of 0.9.0 and earlier, and the release notes of the first stable version without it have to say so too.
- A route switch or an output volume that was changed in 0.8.x keeps its effect, and no screen changes it back until one is added.
- CT-24 has no test for the VR UI until it is rebuilt.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Captions in SteamVR | They are drawn, and a controller moves and resizes them | Tests with a fake SteamVR (`native/core/tests/vr_overlay.rs`, `native/vr-overlay`), and checks by hand with a headset |
| Settings of earlier versions | A file with the settings of the VR UI loads, the other settings keep their values, and the next save drops them | Tests of the core's settings (`native/core/tests/config_versions.rs`) |
| Users | The release notes of the first stable version without the VR UI name the removal | Review before that version is published |

## 6. Revisit triggers

- The design of the rebuilt VR UI starts.
- The rebuild is given up. `AGENTS.md`, `PRODUCT.md` and CT-24 would then name something that does not come back.
- Users report that they cannot stop or mute in time in VR without it.

## 7. Open questions

- When the VR UI is rebuilt, and what it can do. The maintainers decide it when they plan the rebuild. On 2026-12-23 no issue exists for it.
- Which screen changes the route switches and the output volumes. Decided in the plan of the rebuild, or in the pull request that adds them to a desktop screen.

---

# ADR-027: VR UIを、ノードグラフに合わせて作り直すまで取り除く（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-021](adr-021-native-ui-on-cpui.md)（CPUIのUI。このADRはその一部を変える）、PR #2591（取り除く変更と、決定の記録）、PR #2584（六芒星オーバーレイを取り除く変更）、[ADR-022](adr-022-route-graph-main-window.md)（メインウィンドウのノードグラフ）、Issue #1892（オーバーレイの描き方）、[契約](../spec/contracts.md)、[データ形式と保存](../spec/data-and-persistence.md)、`AGENTS.md`、`PRODUCT.md`
Status: 2026-12-23に採用。決定と、細部についての回答は、PR #2591のコメントにある。

> **実装の注記**（2026-12-23追記）: 作り直しを始めた。最初に入れたのは、左手首のランチャーと、ワークフローをオンやオフにするパネルである（[UC-13](../spec/use-cases.md#uc-13-vrの中で見る操作する)）。0.8.xのウィンドウではなくノードグラフのワークフローを使い、設定も別に持つ（`VR_LAUNCHER`、既定はオン）。したがって決定5は変わらず、前の版の設定の値はどこにも引き継がない。CT-24には、このVR UIの試験が入った。このADRがVR UIはないと書いている所は、これを入れる前のことである。続けて、ランチャーに入力と出力を、パネルにログ、リソース、読み上げの音量を含むいくつかの設定、通知を足した。経路ごとのスイッチと、読み上げのほかの出力の音量をVRの中で変える画面はなく、これらについて7は未決のままである。以下の本文は書き換えていない。

このADRは、このリポジトリのデスクトップアプリASTAROTに当てはまる。前提はADR-021によるCPUIのアプリの、0.9.0よりあとの形である。0.10.0はベータの段階にある。

## 1. Context（背景）

VR UIは手首に出るランチャーと、SteamVRがVRの中に出すウィンドウのことである。SteamVRに出る字幕とは別の機能で、字幕はVR UIがなくても動く。

0.8.xのVR UIには、機能のスイッチと、ログ、言語、経路、入力と出力、VR UI自身の設定のウィンドウがあった。CPUIの最初の正式版である0.9.0では、ログを開くボタン、閉じるボタン、呼び戻すボタンだけになった。0.10.0のベータでは、「すべて停止」と、ファイルへの保存を止めるボタンを足した。

ADR-021の2（決定）の3（CPUIの画面は、方針、色、役割、名前、保存の振る舞いを守る）は、VR UIの振る舞いを保つとしている。これに従うと、0.8.xのウィンドウを元に戻すことになる。

それらのウィンドウは、決まったスイッチと経路のために作ったものである。そのあとメインウィンドウは、利用者が経路を編集するノードグラフになった（[ADR-022](adr-022-route-graph-main-window.md)）。保守担当者は、前のVR UIがノードグラフと合わない所が多いと見込んでいる。

同じ決定で、0.8.xの六芒星オーバーレイも取り除く（PR #2584）。CPUIはこのオーバーレイを描いたことがないので、このADRでは扱わない。

## 2. Decision（決定）

1. **VR UIをアプリから取り除き、ノードグラフに合わせて作り直す。** それまで、VRの中にランチャーもウィンドウも出さない。
2. **ADR-021の2（決定）の3（CPUIの画面は、方針、色、役割、名前、保存の振る舞いを守る）を、VR UIに限って変える。** 0.8.xと0.9.0のVR UIは、そのまま保ったり元に戻したりする対象ではなくなる。この項目のほかの内容は変わらず、作り直したVR UIにも当てはまる。
3. **VR UIは、プロジェクトが守るものの一覧に残す。** 作り直す予定があるので、`AGENTS.md`、`PRODUCT.md`、契約CT-24はVR UIを挙げたままにする。
4. **SteamVRに出る字幕は変えない。** コントローラーで動かす操作と、大きさを変える操作も残す。
5. **前の版の設定ファイルは読める。** VR UIの設定は使わず、次に保存したときにファイルから消える。値はどこにも引き継がない。
6. **音声の経路と共有していたものは残す。** 経路ごとのスイッチと出力の音量は、保存した値も働きも変わらない。これらを変える画面は0.8.xのVR UIにだけあった。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 作り直したものができるまでVR UIを残す | VRで使う人は、その間も何も失わない | グラフを変えるたびに、置き換える予定のUIにも手を入れることになる |
| 字幕をコントローラーで動かす操作も外す | オーバーレイの入力の処理が1つ減る。位置は設定画面の数値で決める | 字幕の操作であり、VR UIをオフにしていても使える |
| 経路ごとのスイッチと出力の音量を既定に戻し、設定ごと外す | 変える画面のない値が効き続けることがなくなる | 音声の経路の一部である。変える画面は、作り直したVR UIかデスクトップに付けられる |

## 4. Consequences（影響）

- ノードグラフを変えるときに、VRの中のもう1つのUIを合わせて変えなくてよくなる。
- VRの中では、手首からログを開いたり呼び戻したりできなくなる。ベータだけがVRに出していた「すべて停止」と保存を止めるボタンは、デスクトップに残る。「すべて停止」、読み上げの停止、ミュートには、これまでどおりホットキーを割り当てられる。
- 0.9.0の利用者は更新するとVR UIを使えなくなる。マニュアルには0.9.0までの機能だと書いた。VR UIのない最初の正式版のリリースノートにも書く必要がある。
- 0.8.xで変えた経路のスイッチと出力の音量は効き続ける。変える画面を足すまで、画面からは元に戻せない。
- 作り直すまで、CT-24にはVR UIの試験がない。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| SteamVRの字幕 | 字幕が出て、コントローラーで動かしたり大きさを変えたりできる | 偽のSteamVRを使う試験（`native/core/tests/vr_overlay.rs`、`native/vr-overlay`）と、ヘッドセットでの手での確認 |
| 前の版の設定 | VR UIの設定があるファイルを読める。ほかの設定の値は変わらず、次の保存でVR UIの設定が消える | 中核の設定の試験（`native/core/tests/config_versions.rs`） |
| 利用者への知らせ | VR UIのない最初の正式版のリリースノートに、取り除いたことが書いてある | その版を公開する前の確認 |

## 6. Revisit triggers（見直す条件）

- 作り直すVR UIの設計を始める。
- 作り直しをやめる。そのときは、`AGENTS.md`、`PRODUCT.md`、CT-24が、戻ってこないものを挙げていることになる。
- VR UIがないために、VRの中で停止やミュートが間に合わないという報告が届く。

## 7. 未決のこと

- VR UIをいつ作り直し、何ができるようにするか。保守担当者が作り直しの計画を立てるときに決める。2026-12-23の時点で、このためのIssueはない。
- 経路ごとのスイッチと出力の音量を、どの画面で変えるか。作り直しの計画か、デスクトップの画面に足すプルリクエストで決める。
