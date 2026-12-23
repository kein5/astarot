# astarot-vr-overlay

[日本語版](#astarot-vr-overlay日本語版)

This Rust crate handles the SteamVR overlays. It shows the captions as a single-line log (small) and a multi-line log (large), and hangs the pages the app draws inside VR. It came from the Python backend's `src-python/models/overlay/`, moved in issue #282. The core (`native/core`) uses this crate, and it runs inside the app's process.

## What replaces what in the Python version

| Python (`src-python/models/overlay/`) | Rust |
|---|---|
| `Overlay` in [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) (starting and stopping, waiting for SteamVR, positions, fading) | `engine::Overlay` |
| `updateGrab` in [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) and what is around it (the laser, grabbing, scaling) | `engine/input.rs` |
| The calculation of pose and time in [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) | `layout`, `math`, `pose`, `timing` |
| [`overlay_image.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_image.py) | `subtitle` |
| [`overlay_fonts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_fonts.py) | `fonts` |
| pyopenvr | `openvr` (loads `openvr_api` at run time) |
| [`models/process_check.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/process_check.py) (the check for `vrmonitor`; it now looks for `vrserver` too, because SteamVR on Steam Frame does not open `vrmonitor`, #944) | `process` |
| [`models/openvr_session.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/openvr_session.py) (shares the OpenVR connection with a reference count) | `shared::SharedVr` |

`layout`, `math`, `pose` and `timing` used to be in the Tauri shell ([`vr_overlay` in v0.4.0](https://github.com/kein5/astarot/tree/v0.4.0/src-tauri/src/vr_overlay)). The tests that compare them with Python's values (`src/reference_tests.rs` and `tests/vr_overlay_reference/`) were moved here too.

## How it connects to SteamVR

- OpenVR's C API (`openvr_api`) is loaded only while SteamVR is running. The build does not need the OpenVR SDK. The function tables are those of OpenVR 2.12 (`IVRSystem_023`, `IVROverlay_028`, `IVRApplications_007`, `IVRRenderModels_006`), the same version as pyopenvr 2.12.1401, which Python used. Functions are called by their position in the table. The position is declared together with the function's name (`astarot_openvr_client::fn_table!`), and a test compares it with pyopenvr's function tables (`native/openvr-client/tests/data/pyopenvr_fn_tables.json`). With a wrong position, a different function is called without an error (#610). `IVRApplications` is used to read where voice typing pastes (SteamVR's scene app), and for the registration in SteamVR's list of apps and the mark for automatic start (`registration`, #1384). The overlays work even when it cannot be obtained.
- A process has one OpenVR connection. `shared::SharedVr` connects for the first user, hands the same connection to later users, and closes it when the last user lets go. The core shares it between the overlays and the clipboard of voice typing.
- `astarot-openvr-client` looks for the library for the whole process (#1347). The order is the environment variable `ASTAROT_OPENVR_API` (formerly `VRCT_OPENVR_API`), next to the executable, the library bundled with the app (`_internal/openvr`, which the core registers at startup), and the system's search path. When it is not found, that is reported with `OVERLAY_RUNTIME_FAILED` as a failure to connect although SteamVR is running. Both the Windows and the Linux version bundle the OpenVR client library (`tools/runtime_libraries.py`).
- On Windows, the small and the large captions and the app's pages each have a shared Direct3D 11 texture, which is passed with `SetOverlayTexture`. The same GPU as SteamVR's is used. When the size of the image changes, the old texture is released only after the new one has been submitted.
- The pointer's mark is passed with `SetOverlayRaw`. On Linux, the captions and the pages are passed with `SetOverlayRaw` too.

## Caption fonts

Python bundled four Noto Sans fonts, for Japanese, Korean, Simplified Chinese and Traditional Chinese (29.6 MB). This crate bundles no fonts and uses the fonts on the user's PC. It looks in `Fonts` and the user's font folder on Windows, and in the folders that fontconfig reads by default on Linux (`/usr/share/fonts`, `~/.local/share/fonts` and others), and builds the list of font names from the `name` table of each font file. (It does not call fontconfig itself.)

1. The font chosen in the settings (`FontLibrary::set_family`, the core's `OVERLAY_FONT_FAMILY`).
2. The standard fonts of each language. For Japanese: Yu Gothic UI, Meiryo, Noto Sans CJK JP and others. For Korean: Malgun Gothic, Noto Sans CJK KR and others. For Simplified Chinese: Microsoft YaHei, Noto Sans CJK SC and others. For Traditional Chinese: Microsoft JhengHei, Noto Sans CJK TC and others. For other languages (the Latin script): Segoe UI, Noto Sans, DejaVu Sans and others.
3. For a character that 1 and 2 do not have, a font on the system that has it. A character that no font has is not drawn.

`FontLibrary::missing_languages` returns which of Japanese, Korean and Chinese (Simplified and Traditional) no font on this PC can draw (for example on Linux without CJK fonts).

## Controllers

`engine/input.rs` corresponds to Python's `updateGrab` and what is around it. The laser leaves the tip of each controller at 12 degrees upward, and SteamVR's `ComputeOverlayIntersection` tells what it hits.

- You grab a caption log with the grip to move it, and on release `Event::Position` asks for the position to be saved. While grabbing, the trigger scales and the stick moves the log away or closer. A log attached to a hand cannot be grabbed with that hand.
- The transparent parts of a caption picture cannot be pointed at.

## The app's pages

`panes.rs` and `engine/panes.rs` give the app two pages inside VR. The app draws each one and hands it over as a picture (`Overlay::show_pane`), and the engine places it and tells what the controllers do on it (`Overlay::pane_events`). The engine does not know what a page shows, and the core turns the pages on and off with the setting `VR_LAUNCHER`.

- `Pane::Launcher` hangs on the left wrist. It fades in while the user looks at it, and takes a press only a moment later, so that turning the wrist does not press it.
- `Pane::Panel` opens before the user's eyes and stays there in the play space until it is closed.
- The laser moves the pointer on a page, the trigger presses and the stick scrolls. A press that leaves the page is given up, and so is one whose controller can no longer be read. The hand that carries the launcher cannot point at it.
- The thread runs at its quicker rate while a page is pointed at or the launcher fades.
- When SteamVR refuses a page its overlay, both pages go, the captions stay, and the thread asks for the two again after `Options::steamvr_poll`.

The app's side is `native/ui/src/vr_ui.rs`.

## Tests

```sh
cargo test --locked --manifest-path native/vr-overlay/Cargo.toml
```

`runtime::fake::FakeVr` stands in for SteamVR. The fake holds the poses and buttons of the controllers and answers what the laser hits from the positions of the overlays placed in it. `tests/interaction.rs` checks that only the places with captions can be pointed at, grabbing, moving and saving, the limits of scaling, and what happens when a controller is lost. `tests/panes.rs` checks when the launcher shows, where the panel opens, and what presses, scrolling and letting go tell the app. No real SteamVR, headset or GPU is used. The fonts are the system's, and the pixel values of the drawn characters are not compared (the fonts differ between OSes). `native/core/tests/vr_overlay.rs` checks the behavior seen from the core.

Neither the logs nor the pages have been operated with a real SteamVR yet: whether the laser hits, and whether the trigger, the grip, the stick and the direction of the tip can be read (the first point of item 8 under "Decisions needed" in `docs/records/core-integration.md`).

---

# astarot-vr-overlay（日本語版）

SteamVR のオーバーレイを受け持つ Rust クレートです。字幕の一行ログ（小）と複数行ログ（大）を表示し、アプリが描いたページをVRの中に置きます。由来は Python のバックエンドの `src-python/models/overlay/` で、Issue #282 で移しました。中核（`native/core`）がこのクレートを使い、アプリのプロセスの中で動きます。

## Python 版との対応

| Python（`src-python/models/overlay/`） | Rust |
|---|---|
| [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) の `Overlay`（起動と停止、SteamVR を待つこと、位置、フェード） | `engine::Overlay` |
| [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) の `updateGrab` とその周り（レーザー、掴む、拡大縮小） | `engine/input.rs` |
| [`overlay.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay.py) の姿勢と時間の計算 | `layout`、`math`、`pose`、`timing` |
| [`overlay_image.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_image.py) | `subtitle` |
| [`overlay_fonts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/overlay/overlay_fonts.py) | `fonts` |
| pyopenvr | `openvr`（`openvr_api` を実行時に読み込む） |
| [`models/process_check.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/process_check.py)（`vrmonitor` の確認。今は `vrserver` も見る。Steam Frame の SteamVR は `vrmonitor` を開かないため、#944） | `process` |
| [`models/openvr_session.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/openvr_session.py)（OpenVR の接続を参照数で共有する） | `shared::SharedVr` |

`layout`、`math`、`pose`、`timing` は、以前は Tauri のシェルにありました（[v0.4.0 の `vr_overlay`](https://github.com/kein5/astarot/tree/v0.4.0/src-tauri/src/vr_overlay)）。Python の値と照らし合わせる試験（`src/reference_tests.rs` と `tests/vr_overlay_reference/`）もここへ移しました。

## SteamVR とのつなぎ方

- OpenVR の C API（`openvr_api`）を、SteamVR が動いているときだけ読み込みます。ビルドに OpenVR SDK は要りません。関数表は OpenVR 2.12 のもの（`IVRSystem_023`、`IVROverlay_028`、`IVRApplications_007`、`IVRRenderModels_006`）で、Python が使っていた pyopenvr 2.12.1401 と同じ版です。関数は表の中の位置で呼びます。位置は関数の名前と一緒に宣言し（`astarot_openvr_client::fn_table!`）、試験で pyopenvr の関数表（`native/openvr-client/tests/data/pyopenvr_fn_tables.json`）と照らし合わせます。位置を間違えると、別の関数がエラーなしで呼ばれます（#610）。`IVRApplications` は、音声タイピングの貼り付け先（SteamVR のシーンのアプリ）を読むことと、SteamVR のアプリの一覧への登録と自動起動の印（`registration`、#1384）に使います。取れなくてもオーバーレイは動きます。
- OpenVR の接続はプロセスに 1 つです。`shared::SharedVr` は最初の利用者のときに接続し、後の利用者には同じ接続を渡し、最後の利用者が手放したときに閉じます。中核はオーバーレイと音声タイピングのクリップボードでこれを共有します。
- ライブラリは `astarot-openvr-client` がプロセス全体のために探します（#1347）。順は、環境変数 `ASTAROT_OPENVR_API`（旧名は `VRCT_OPENVR_API`）、実行ファイルの隣、アプリに同梱したライブラリ（`_internal/openvr`。中核が起動のときに登録します）、システムの検索パスです。見つからないときは、SteamVR が動いているのにつなげなかったものとして `OVERLAY_RUNTIME_FAILED` を知らせます。Windows版とLinux版のどちらにもOpenVRクライアントライブラリを同梱します（`tools/runtime_libraries.py`）。
- Windows では、大小の字幕とアプリのページにそれぞれ Direct3D 11 の共有テクスチャを用意し、`SetOverlayTexture` で渡します。SteamVR と同じ GPU を使い、画像の寸法が変わるときは新しいテクスチャの送出に成功してから古い方を解放します。
- ポインタの印は `SetOverlayRaw` で渡します。Linux では字幕とページも `SetOverlayRaw` で渡します。

## 字幕の書体

Python は Noto Sans の日本語・韓国語・簡体字・繁体字の 4 書体（29.6 MB）を同梱していました。このクレートは書体を同梱せず、利用者の PC の書体を使います。Windows は `Fonts` とユーザーの書体のフォルダ、Linux は fontconfig が既定で読むフォルダ（`/usr/share/fonts`、`~/.local/share/fonts` など）を探し、書体のファイルの `name` 表から書体名の一覧を作ります（fontconfig そのものは呼びません）。

1. 設定で選んだ書体（`FontLibrary::set_family`、中核の `OVERLAY_FONT_FAMILY`）。
2. 言語ごとの標準の書体。日本語は Yu Gothic UI、Meiryo、Noto Sans CJK JP など、韓国語は Malgun Gothic、Noto Sans CJK KR など、簡体字は Microsoft YaHei、Noto Sans CJK SC など、繁体字は Microsoft JhengHei、Noto Sans CJK TC など、ほかの言語（ラテン文字）は Segoe UI、Noto Sans、DejaVu Sans など。
3. 1 と 2 にない文字は、その文字を持つ書体をシステムの中から探します。どれにも無い文字は描きません。

`FontLibrary::missing_languages` は、日本語・韓国語・中国語（簡体字・繁体字）のうち、この PC のどの書体でも描けない言語を返します（CJK の書体がない Linux など）。

## コントローラ

`engine/input.rs` が Python の `updateGrab` とその周りにあたります。レーザーは各コントローラの先端から 12 度上に出し、SteamVR の `ComputeOverlayIntersection` で当たりを調べます。

- グリップで字幕のログを掴んで動かし、離すと `Event::Position` で保存を頼みます。掴んだままトリガーで拡大縮小、スティックで遠ざける・近づけることができます。手に付けたログは、その手では掴めません。
- 字幕の絵の透明なところは指せません。

## アプリのページ

`panes.rs` と `engine/panes.rs` は、アプリに VR の中のページを 2 つ用意します。アプリがページを描いて絵として渡し（`Overlay::show_pane`）、エンジンがそれを置いて、コントローラが何をしたかを知らせます（`Overlay::pane_events`）。エンジンはページの中身を知りません。オンとオフは、中核が設定 `VR_LAUNCHER` で切り替えます。

- `Pane::Launcher` は左手首に付きます。利用者が見ている間だけ現れ、現れた直後は押せません。手首を返しただけで押してしまうのを防ぐためです。
- `Pane::Panel` は利用者の目の前に開き、閉じるまでプレイ空間のその位置にとどまります。
- レーザーでページの上のポインタが動き、トリガーで押し、スティックでスクロールします。押したままページの外へ出ると、押したことは取り消しになります。ランチャーが付いている手では、ランチャーを指せません。
- ページを指している間と、ランチャーが現れたり消えたりする間は、スレッドが短い間隔で動きます。

アプリの側は `native/ui/src/vr_ui.rs` です。

## 試験

```sh
cargo test --locked --manifest-path native/vr-overlay/Cargo.toml
```

SteamVR の代わりに `runtime::fake::FakeVr` を使います。偽物はコントローラの姿勢とボタンを持ち、置いたオーバーレイの位置からレーザーの当たりを答えます。`tests/interaction.rs` は、字幕のあるところだけを指すこと、掴んで動かして保存すること、拡大縮小の限度、コントローラを見失ったときを確かめます。`tests/panes.rs` は、ランチャーが出る条件、パネルが開く位置、押す・スクロールする・離すをアプリへどう知らせるかを確かめます。実機の SteamVR、ヘッドセット、GPU は使いません。書体はシステムのものを使い、描いた字の画素の値までは比べません（OS で書体が違うため）。中核から見た振る舞いは `native/core/tests/vr_overlay.rs` が確かめます。

ログを掴んで動かす操作も、ページの操作も、まだ実機の SteamVR で確かめていません。残っている確認は、レーザーが当たることと、トリガー、グリップ、スティック、先端の向きを読めることです（`docs/records/core-integration.md` の「判断が要ること」の 8 の 1 つ目）。
