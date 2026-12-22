# astarot-vr-overlay

[日本語版](#astarot-vr-overlay日本語版)

This Rust crate handles the SteamVR overlays. It shows the captions as a single-line log (small) and a multi-line log (large), and the VR panel (the log windows, the launcher and temporary windows). It came from the Python backend's `src-python/models/overlay/`, moved in issue #282. The core (`native/core`) uses this crate, and it runs inside the app's process.

## What replaces what in the Python version

| Python (`src-python/models/overlay/`) | Rust |
|---|---|
| `Overlay` in [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) (starting and stopping, waiting for SteamVR, positions, fading, the VR panel) | `engine::Overlay` |
| `updateGrab` in [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) and what is around it (the laser, input to the VR screen, grabbing, scaling, resizing at a corner, the action bar) | `engine/input.rs` |
| The calculation of arrangement and pose in [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py), such as `computeVrLayout` | `layout`, `math`, `placement`, `pose`, `timing` |
| [`overlay_tooltip.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_tooltip.py) | `tooltip` |
| [`overlay_image.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_image.py) | `subtitle` |
| [`overlay_fonts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_fonts.py) | `fonts` |
| pyopenvr | `openvr` (loads `openvr_api` at run time) |
| [`window_capture.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/window_capture.py), [`window_capture_linux.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/window_capture_linux.py) | `surface` |
| [`models/process_check.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/process_check.py) (the check for `vrmonitor`; it now looks for `vrserver` too, because SteamVR on Steam Frame does not open `vrmonitor`, #944) | `process` |
| [`models/openvr_session.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/openvr_session.py) (shares the OpenVR connection with a reference count) | `shared::SharedVr` |

`layout` to `tooltip` used to be in the Tauri shell ([`vr_overlay` in v0.4.0](https://github.com/kein5/astarot/tree/v0.4.0/src-tauri/src/vr_overlay)). The tests that compare them with Python's values (`src/reference_tests.rs` and `tests/vr_overlay_reference/`) were moved here too.

## How it connects to SteamVR

- OpenVR's C API (`openvr_api`) is loaded only while SteamVR is running. The build does not need the OpenVR SDK. The function tables are those of OpenVR 2.12 (`IVRSystem_023`, `IVROverlay_028`, `IVRApplications_007`, `IVRRenderModels_006`), the same version as pyopenvr 2.12.1401, which Python used. Functions are called by their position in the table. The position is declared together with the function's name (`astarot_openvr_client::fn_table!`), and a test compares it with pyopenvr's function tables (`native/openvr-client/tests/data/pyopenvr_fn_tables.json`). With a wrong position, a different function is called without an error (#610). `IVRApplications` is used to read where voice typing pastes (SteamVR's scene app), and for the registration in SteamVR's list of apps and the mark for automatic start (`registration`, #1384). The overlays work even when it cannot be obtained.
- A process has one OpenVR connection. `shared::SharedVr` connects for the first user, hands the same connection to later users, and closes it when the last user lets go. The core shares it between the overlays and the clipboard of voice typing.
- `astarot-openvr-client` looks for the library for the whole process (#1347). The order is the environment variable `ASTAROT_OPENVR_API` (formerly `VRCT_OPENVR_API`), next to the executable, the library bundled with the app (`_internal/openvr`, which the core registers at startup), and the system's search path. When it is not found, that is reported with `OVERLAY_RUNTIME_FAILED` as a failure to connect although SteamVR is running. Both the Windows and the Linux version bundle the OpenVR client library (`tools/runtime_libraries.py`).
- On Windows, the small and the large captions each have a shared Direct3D 11 texture, which is passed with `SetOverlayTexture`. The same GPU as SteamVR's is used. When the size of the image changes, the old texture is released only after the new one has been submitted.
- For the VR panel on Windows, each area, with its action bar and tooltip, shares one texture. The frame shown while resizing at a corner uses another one. The pointer's mark is passed with `SetOverlayRaw`. On Linux, the captions, the panel, the frame and the pointer's mark are all passed with `SetOverlayRaw`.

## Caption fonts

Python bundled four Noto Sans fonts, for Japanese, Korean, Simplified Chinese and Traditional Chinese (29.6 MB). This crate bundles no fonts and uses the fonts on the user's PC. It looks in `Fonts` and the user's font folder on Windows, and in the folders that fontconfig reads by default on Linux (`/usr/share/fonts`, `~/.local/share/fonts` and others), and builds the list of font names from the `name` table of each font file. (It does not call fontconfig itself.)

1. The font chosen in the settings (`FontLibrary::set_family`, the core's `OVERLAY_FONT_FAMILY`).
2. The standard fonts of each language. For Japanese: Yu Gothic UI, Meiryo, Noto Sans CJK JP and others. For Korean: Malgun Gothic, Noto Sans CJK KR and others. For Simplified Chinese: Microsoft YaHei, Noto Sans CJK SC and others. For Traditional Chinese: Microsoft JhengHei, Noto Sans CJK TC and others. For other languages (the Latin script): Segoe UI, Noto Sans, DejaVu Sans and others.
3. For a character that 1 and 2 do not have, a font on the system that has it. A character that no font has is not drawn.

`FontLibrary::missing_languages` returns which of Japanese, Korean and Chinese (Simplified and Traditional) no font on this PC can draw (for example on Linux without CJK fonts).

## Controllers

`engine/input.rs` corresponds to Python's `updateGrab` and what is around it. The laser leaves the tip of each controller at 12 degrees upward, and SteamVR's `ComputeOverlayIntersection` tells what it hits.

- On the VR screen, the trigger is the left click and moving the stick up or down scrolls. The input is sent to the VR screen with `PanelSurface::pointer`. The input handling of the CPUI version is in `native/app/src/vr_panel.rs`.
- You grab with the grip to move, and on release `Event::Position` asks for the position to be saved. While grabbing, the trigger scales, the stick moves the panel away or closer, and a corner of a log changes its size (a frame is shown until the log is drawn at the new size). A locked log cannot be grabbed.
- After you point at a log for a moment, an action bar appears below it. The hover tooltip appears only while the point is on a button.

## Tests

```sh
cargo test --locked --manifest-path native/vr-overlay/Cargo.toml
```

`runtime::fake::FakeVr` stands in for SteamVR. The fake holds the poses and buttons of the controllers and answers what the laser hits from the positions of the overlays placed in it. `tests/interaction.rs` checks pointing, pressing and scrolling, grabbing, moving and saving, the lock, the limits of scaling, resizing at a corner and its frame, the action bar and the hover tooltip, and what happens when a controller is lost. No real SteamVR, headset or GPU is used. The fonts are the system's, and the pixel values of the drawn characters are not compared (the fonts differ between OSes). `native/core/tests/vr_overlay.rs` checks the behavior seen from the core. What still has to be checked on a real machine is in item 8 under "Decisions needed" in `docs/records/core-integration.md`.

---

# astarot-vr-overlay（日本語版）

SteamVR のオーバーレイを受け持つ Rust クレートです。字幕の一行ログ（小）と複数行ログ（大）、VR パネル（ログウィンドウ、ランチャー、一時ウィンドウ）を表示します。由来は Python のバックエンドの `src-python/models/overlay/` で、Issue #282 で移しました。中核（`native/core`）がこのクレートを使い、アプリのプロセスの中で動きます。

## Python 版との対応

| Python（`src-python/models/overlay/`） | Rust |
|---|---|
| [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) の `Overlay`（起動と停止、SteamVR を待つこと、位置、フェード、VR パネル） | `engine::Overlay` |
| [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) の `updateGrab` とその周り（レーザー、VR 画面への入力、掴む、拡大縮小、角での大きさの変更、操作バー） | `engine/input.rs` |
| [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) の `computeVrLayout` などの並びと姿勢の計算 | `layout`、`math`、`placement`、`pose`、`timing` |
| [`overlay_tooltip.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_tooltip.py) | `tooltip` |
| [`overlay_image.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_image.py) | `subtitle` |
| [`overlay_fonts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_fonts.py) | `fonts` |
| pyopenvr | `openvr`（`openvr_api` を実行時に読み込む） |
| [`window_capture.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/window_capture.py)、[`window_capture_linux.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/window_capture_linux.py) | `surface` |
| [`models/process_check.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/process_check.py)（`vrmonitor` の確認。今は `vrserver` も見る。Steam Frame の SteamVR は `vrmonitor` を開かないため、#944） | `process` |
| [`models/openvr_session.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/openvr_session.py)（OpenVR の接続を参照数で共有する） | `shared::SharedVr` |

`layout` から `tooltip` までは、以前は Tauri のシェルにありました（[v0.4.0 の `vr_overlay`](https://github.com/kein5/astarot/tree/v0.4.0/src-tauri/src/vr_overlay)）。Python の値と照らし合わせる試験（`src/reference_tests.rs` と `tests/vr_overlay_reference/`）もここへ移しました。

## SteamVR とのつなぎ方

- OpenVR の C API（`openvr_api`）を、SteamVR が動いているときだけ読み込みます。ビルドに OpenVR SDK は要りません。関数表は OpenVR 2.12 のもの（`IVRSystem_023`、`IVROverlay_028`、`IVRApplications_007`、`IVRRenderModels_006`）で、Python が使っていた pyopenvr 2.12.1401 と同じ版です。関数は表の中の位置で呼びます。位置は関数の名前と一緒に宣言し（`astarot_openvr_client::fn_table!`）、試験で pyopenvr の関数表（`native/openvr-client/tests/data/pyopenvr_fn_tables.json`）と照らし合わせます。位置を間違えると、別の関数がエラーなしで呼ばれます（#610）。`IVRApplications` は、音声タイピングの貼り付け先（SteamVR のシーンのアプリ）を読むことと、SteamVR のアプリの一覧への登録と自動起動の印（`registration`、#1384）に使います。取れなくてもオーバーレイは動きます。
- OpenVR の接続はプロセスに 1 つです。`shared::SharedVr` は最初の利用者のときに接続し、後の利用者には同じ接続を渡し、最後の利用者が手放したときに閉じます。中核はオーバーレイと音声タイピングのクリップボードでこれを共有します。
- ライブラリは `astarot-openvr-client` がプロセス全体のために探します（#1347）。順は、環境変数 `ASTAROT_OPENVR_API`（旧名は `VRCT_OPENVR_API`）、実行ファイルの隣、アプリに同梱したライブラリ（`_internal/openvr`。中核が起動のときに登録します）、システムの検索パスです。見つからないときは、SteamVR が動いているのにつなげなかったものとして `OVERLAY_RUNTIME_FAILED` を知らせます。Windows版とLinux版のどちらにもOpenVRクライアントライブラリを同梱します（`tools/runtime_libraries.py`）。
- Windows では、大小の字幕にそれぞれ Direct3D 11 の共有テクスチャを用意し、`SetOverlayTexture` で渡します。SteamVR と同じ GPU を使い、画像の寸法が変わるときは新しいテクスチャの送出に成功してから古い方を解放します。
- Windows の VR パネルは、操作バーと吹き出しを含む各領域で 1 枚のテクスチャを共有します。角で大きさを変えるときの枠には別の 1 枚を使います。ポインタの印は `SetOverlayRaw` で渡します。Linux では字幕、パネル、枠、ポインタの印をすべて `SetOverlayRaw` で渡します。

## 字幕の書体

Python は Noto Sans の日本語・韓国語・簡体字・繁体字の 4 書体（29.6 MB）を同梱していました。このクレートは書体を同梱せず、利用者の PC の書体を使います。Windows は `Fonts` とユーザーの書体のフォルダ、Linux は fontconfig が既定で読むフォルダ（`/usr/share/fonts`、`~/.local/share/fonts` など）を探し、書体のファイルの `name` 表から書体名の一覧を作ります（fontconfig そのものは呼びません）。

1. 設定で選んだ書体（`FontLibrary::set_family`、中核の `OVERLAY_FONT_FAMILY`）。
2. 言語ごとの標準の書体。日本語は Yu Gothic UI、Meiryo、Noto Sans CJK JP など、韓国語は Malgun Gothic、Noto Sans CJK KR など、簡体字は Microsoft YaHei、Noto Sans CJK SC など、繁体字は Microsoft JhengHei、Noto Sans CJK TC など、ほかの言語（ラテン文字）は Segoe UI、Noto Sans、DejaVu Sans など。
3. 1 と 2 にない文字は、その文字を持つ書体をシステムの中から探します。どれにも無い文字は描きません。

`FontLibrary::missing_languages` は、日本語・韓国語・中国語（簡体字・繁体字）のうち、この PC のどの書体でも描けない言語を返します（CJK の書体がない Linux など）。

## コントローラ

`engine/input.rs` が Python の `updateGrab` とその周りにあたります。レーザーは各コントローラの先端から 12 度上に出し、SteamVR の `ComputeOverlayIntersection` で当たりを調べます。

- VR 画面ではトリガーが左クリック、スティックの上下がスクロールです。入力は `PanelSurface::pointer` で VR 画面に送ります。CPUI版の入力処理は`native/app/src/vr_panel.rs`にあります。
- グリップで掴んで動かし、離すと `Event::Position` で保存を頼みます。掴んだままトリガーで拡大縮小、スティックで遠ざける・近づける、ログの角で大きさを変える（新しい大きさで描くまで枠を出す）ことができます。ロックしたログは掴めません。
- ログを少し指していると、下に操作バーを出します。ホバーの吹き出しは、指している位置がボタンの上にあるときだけ出します。

## 試験

```sh
cargo test --locked --manifest-path native/vr-overlay/Cargo.toml
```

SteamVR の代わりに `runtime::fake::FakeVr` を使います。偽物はコントローラの姿勢とボタンを持ち、置いたオーバーレイの位置からレーザーの当たりを答えます。`tests/interaction.rs` は、指す・押す・スクロールする、掴んで動かして保存する、ロック、拡大縮小の限度、角での大きさの変更と枠、操作バーとホバーの吹き出し、コントローラを見失ったとき、を確かめます。実機の SteamVR、ヘッドセット、GPU は使いません。書体はシステムのものを使い、描いた字の画素の値までは比べません（OS で書体が違うため）。中核から見た振る舞いは `native/core/tests/vr_overlay.rs` が確かめます。実機での確認が残っていることは `docs/records/core-integration.md` の「判断が要ること」の 8 にあります。
