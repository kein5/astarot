---
date: 2026-12-23
status: accepted
era: rust-core
validity: current
implementation_status: implemented
implementation_checked: 2026-12-23
evidence:
  - docs/adr/adr-026-bevy-avatar-renderer.md
  - docs/internals/licensing.md
  - NOTICE.md
  - native/app/Cargo.toml
  - native/app/src/avatar/mod.rs
  - native/app/src/avatar/model.rs
  - native/ui/src/settings/avatar.rs
---
# ADR-026: Draw the AI's avatar with Bevy in a separate process

[日本語版](#adr-026-aiの姿は別のプロセスのbevyで描く日本語版)

Decision owners: the repository maintainers
Related: Issue #977 (the AI's avatar), Issue #2197 (Talk AI in the CPUI app), PR #1832 (the avatar in 0.8.x), PR #2271 (the avatar in the CPUI app), [ADR-018](adr-018-talk-ai-through-external-services.md) (Talk AI), [ADR-021](adr-021-native-ui-on-cpui.md) (the UI on CPUI), [License register](../internals/licensing.md), `NOTICE.md`
Status: Accepted. On 2026-12-13 the maintainers decided in Issue #2197 that 0.10.0 needs the avatar and that Bevy draws it. The decision entered `main` on 2026-12-15 (PR #2271). On 2026-12-23 they decided to record it as an ADR.

This ADR applies to the desktop app from 0.10.0, on Windows and Linux.

## 1. Context

During a conversation with Talk AI, the app can show a VRM file of the user's own in a corner of the screen, and its face follows the answers. In 0.8.x a page in the WebView drew it with three.js and three-vrm (PR #1832). ADR-021 removed the WebView, and 0.9.0 shipped without the avatar.

Drawing a VRM model takes a 3D renderer that reads glTF, moves bones and morph targets, simulates springs and has the MToon material. CPUI draws the app's screens on the CPU and has none of this.

The file comes from the user. A damaged one must not end a conversation, and the renderer uses the GPU, which VRChat and local inference need too.

## 2. Decision

1. **Bevy with bevy_vrm draws the avatar.** It is used for nothing else. The app's screens stay on CPUI, and Bevy opens no window: it draws into an image, and the app's own overlay shows that image.
2. **It runs in a process of its own**, started from the same executable only while a direct conversation is open and the avatar is turned on. When it fails or is stopped, the conversation goes on without the avatar.
3. **The process gets the choice of the file, where to show it, and cues for the face.** It does not get the words or the sound of the conversation.
4. **The app ships no model and sends none.** It reads a file the user chose, checks its size and its images, and refuses a file that points to other files.
5. **The versions of Bevy and of the VRM crates are pinned exactly and move together.**

The avatar shows on the PC's screen only, and not during a proxy conversation (decided on 2026-12-04 in Issue #977). Live2D is not supported (the same decision).

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep three.js and three-vrm in a WebView (0.8.x) | Reuse the drawing code of PR #1832 | It would bring back the browser engine that ADR-021 removed, for one small window |
| Ship 0.10.0 without the avatar | Talk AI returns with voice only | The maintainers decided that 0.10.0 needs it (2026-12-13, Issue #2197). Each user chooses whether to show it |

Whether other Rust renderers were compared is not recorded.

## 4. Consequences

- Talk AI has the avatar again without a browser engine.
- Bevy brings in many crates. The build takes longer, the executable grows, and the licenses of the crates have to be recorded. The growth in size was not measured for this ADR.
- The avatar uses GPU memory and processor time while a conversation is open. Nothing of it runs at other times.
- Bevy changes its API between versions, and bevy_vrm follows a certain version of it. An update waits until both are ready.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Models | VRM 0.x and 1.0 load, and the face, the eyes and the mouth move | Tests of `native/app/src/avatar/`, and checks by hand |
| Failure | A file that is too large or points outside itself is refused before it loads, and the conversation goes on without the avatar | Tests of `native/app/src/avatar/model.rs`, and checks by hand |
| Lifetime | Only a direct conversation that is ready opens the window, and the window and the process go away when it ends | Tests of `native/ui/src/settings/avatar.rs` |
| Windows, KWin and GNOME (Mutter) | The avatar stands in its corner, and presses pass through it | Checks by hand on real PCs (Issue #2197) |
| Licenses | Every crate Bevy brings in is in the license register | `tools/rust_licenses.py` and cargo-deny |

## 6. Revisit triggers

- bevy_vrm stops being developed, or does not follow a Bevy version that the app has to move to.
- The measured load of the avatar gets in the way of VRChat.
- The avatar is to be shown in VR, or another feature needs 3D drawing.

## 7. Open questions

- Whether the avatar passes the checks on KWin and on Mutter that 0.10.0 needs. Decided in Issue #2197.

---

# ADR-026: AIの姿は、別のプロセスのBevyで描く（日本語版）

Decision owners: リポジトリの保守担当者
Related: Issue #977（AIの姿）、Issue #2197（CPUI版のおしゃべりAI）、PR #1832（0.8.xの姿）、PR #2271（CPUI版の姿）、[ADR-018](adr-018-talk-ai-through-external-services.md)（おしゃべりAI）、[ADR-021](adr-021-native-ui-on-cpui.md)（CPUIのUI）、[ライセンス台帳](../internals/licensing.md)、`NOTICE.md`
Status: 採用。保守担当者は2026-12-13にIssue #2197で、0.10.0には姿が必要で、Bevyで描くと決めた。この決定は2026-12-15に`main`に入った（PR #2271）。2026-12-23に、ADRとして記録すると決めた。

このADRは、0.10.0からのWindowsとLinuxのデスクトップアプリに当てはまる。

## 1. Context（背景）

おしゃべりAIとの対話の間、アプリは、利用者が用意したVRMのファイルを画面の隅に表示できる。表情は返事に合わせて動く。0.8.xでは、WebViewの中のページがthree.jsとthree-vrmで描いていた（PR #1832）。ADR-021でWebViewをなくし、0.9.0は姿を持たずに出た。

VRMのモデルを描くには、glTFを読み、ボーンとモーフを動かし、揺れを計算し、MToonの材質を扱える3Dの描画が要る。CPUIはアプリの画面をCPUで描くもので、これらを持っていない。

ファイルは利用者が用意する。壊れたファイルのために対話が終わってはならない。また、3Dの描画はGPUを使い、GPUはVRChatとローカルの推論にも要る。

## 2. Decision（決定）

1. **姿はBevyとbevy_vrmで描く。** ほかの用途には使わない。アプリの画面はCPUIのままにする。Bevyはウィンドウを開かずに画像へ描き、その画像をアプリのオーバーレイが表示する。
2. **専用のプロセスで動かす。** 同じ実行ファイルから、通常の対話が開いていて姿がオンの間だけ起動する。失敗しても、止めても、対話は姿なしで続く。
3. **そのプロセスに渡すのは、ファイルの選択、表示する場所、表情の手がかりである。** 対話の文と音声は渡さない。
4. **モデルを同梱せず、外へ送らない。** 利用者が選んだファイルを読み、大きさと画像を確かめ、ほかのファイルを参照するファイルは断る。
5. **BevyとVRMのクレートの版は正確に固定し、一緒に上げる。**

姿はPCの画面にだけ出し、代理会話では出さない（2026-12-04の決定、Issue #977）。Live2Dには対応しない（同じ決定）。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| WebViewのthree.jsとthree-vrmを続ける（0.8.x） | PR #1832の描画のコードを使う | 小さなウィンドウ1つのために、ADR-021でなくしたブラウザーのエンジンが戻る |
| 0.10.0を姿なしで出す | おしゃべりAIを声だけで戻す | 0.10.0には必要だと保守担当者が決めた（2026-12-13、Issue #2197）。表示するかは利用者が選ぶ |

ほかのRustの描画のライブラリと比べたかは、記録に残っていない。

## 4. Consequences（影響）

- ブラウザーのエンジンなしで、おしゃべりAIに姿が戻る。
- Bevyは多くのクレートを連れてくる。ビルドの時間が延び、実行ファイルが大きくなり、クレートのライセンスを記録する必要がある。どれだけ大きくなったかは、このADRのためには測っていない。
- 対話が開いている間、姿はGPUのメモリとプロセッサーを使う。それ以外のときは何も動かない。
- Bevyは版ごとにAPIが変わり、bevy_vrmは決まった版に合わせて作られる。両方がそろうまで版を上げられない。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| モデル | VRM 0.xと1.0を読み込み、表情、目、口が動く | `native/app/src/avatar/`の試験と手での確認 |
| 失敗 | 大きすぎるファイルと、ほかのファイルを参照するファイルを、読み込む前に断る。対話は姿なしで続く | `native/app/src/avatar/model.rs`の試験と手での確認 |
| 寿命 | 準備のできた通常の対話だけがウィンドウを開き、対話が終わるとウィンドウとプロセスがなくなる | `native/ui/src/settings/avatar.rs`の試験 |
| Windows、KWin、GNOME（Mutter） | 姿が隅に立ち、押した操作が下のウィンドウに届く | 実機での手での確認（Issue #2197） |
| ライセンス | Bevyが連れてくるすべてのクレートが台帳にある | `tools/rust_licenses.py`とcargo-deny |

## 6. Revisit triggers（見直す条件）

- bevy_vrmの開発が止まる、またはアプリが上げる必要のあるBevyの版に追いつかない。
- 測った負荷が、VRChatの邪魔になる。
- VRの中にも姿を出す、またはほかの機能に3Dの描画が要る。

## 7. 未決のこと

- 0.10.0に必要なKWinとMutterでの確認を姿が満たすか。Issue #2197で決める。
