# Prototypes of three UI bases (2026-12-05)

[日本語版](#ui-の基盤-3-つの試作2026-12-05日本語版)

This is the record of a prototype that drew one settings screen on three UI bases and measured them: CPUI, GPUI with gpui-kit, and a minimal Tauri app. It was made to choose the base of ASTAROT's next UI, and [ADR-021](../adr/adr-021-native-ui-on-cpui.md) takes its figures from here. The prototype did not change ASTAROT's code.

The text was written on 2026-12-05 as a working report. On 2026-12-09 it was edited into this record. The name of the PC and the paths on it were taken out, and what the report said about other projects without a source in their code was left out. Nothing was measured again. The prototypes, the measurement script and the raw results were kept outside the repository.

All values were measured on the one PC below, under the load noted there. They do not guarantee the results on other PCs.

## Summary

- CPUI was the lightest by a wide margin. It reached its first frame in a median of 18.1 ms, held 23.0 MiB (PSS) while idle and used no GPU memory.
- GPUI with gpui-kit had the most parts. It took 184.5 ms and 200.3 MiB, used 54 MiB of GPU memory, and its executable was 42.39 MiB after `strip`.
- The minimal Tauri app, with static HTML and no React, took 285.3 ms and 349.7 MiB in three processes, and used 59 MiB of GPU memory. It also used 120 ms of CPU time in 5 seconds of idling, where the other two used none.
- CPUI 0.1.3 was one week old. The published version had no transparent or click-through windows, and its roadmap listed tray icons and global shortcuts as later work.
- Japanese input was not tried by hand, nothing was measured on Windows, and larger windows were not measured.
- The report advised against deciding a full migration before Japanese input was tried by hand on Windows and on Linux, and before the VR UI and the caption overlay were shown to work on the new base.

## The PC and what ran

| Item | Value |
|---|---|
| OS | Linux, kernel 6.18 (x86_64) |
| Session and screen | KDE Plasma on Wayland, with XWayland; 2560 by 1440 at 240 Hz |
| CPU and memory | 32 logical cores, 60 GiB of RAM |
| GPU and driver | NVIDIA GeForce RTX 4080 SUPER (16 GB), driver 620.85.02, Vulkan 1.4.363 |
| Toolchain | Rust 1.100.0 |
| WebView runtime | WebKitGTK 2.54.4 (`webkit2gtk-4.1`), GTK 3.24.52 |
| Load | Mutation testing of ASTAROT 0.8.0 ran on the same PC during the measurements. The three apps were run in turn, to spread its effect |

On Windows, Tauri uses WebView2, so its memory, start time and frame rate there differ from the figures here.

## The three prototypes

Each prototype drew the same screen in a window of 860 by 640 logical pixels with a dark theme: a text field for Japanese input, a switch, a slider, a button with a label that shows its state, and a scrolling list of 200 rows.

The Tauri prototype used static HTML, CSS and JavaScript. It left out React, Segal (ASTAROT's UI kit) and Jotai, so that it measured the base that ASTAROT's UI stands on and not the UI itself.

All three were built with Cargo's standard `--release` profile, with no LTO and no `strip`, to match ASTAROT's default release settings.

| Prototype | Crates resolved | Clean build (`CARGO_BUILD_JOBS=8`) | Main crates |
|---|---:|---:|---|
| GPUI with gpui-kit | 809 | 1 min 31 s | `gpui-kit` 0.12.0, `gpui-component` 0.12.0, `gpui-base` 0.12.0, `gpui-pre` 0.3.15, `wgpu` 30.0.2, `accesskit` 0.25.2, `cosmic-text` 0.19.0 |
| CPUI | 284 | about 26 s | `cpui` 0.1.3, `cpui-render` 0.1.3, `winit` 0.30.13, `softbuffer` 0.4.8, `swash` 0.2.10, `accesskit` 0.25.2 |
| Minimal Tauri | 435 | 36 s | `tauri` 2.12.5 (the version ASTAROT used), `wry` 0.57.4, `tao` 0.37.3, `webkit2gtk` 2.0.2 |

The sources of the two libraries were read at commit `2eac965` of gpui-kit and commit `16e8457` of CPUI.

## Results

| Measure | GPUI with gpui-kit 0.12.0 | CPUI 0.1.3 | Minimal Tauri 2.12.5 (WebKitGTK) |
|---|---:|---:|---:|
| Start to the first frame (median of 5 runs, with the range) | 184.5 ms (183.1 to 216.0) | 18.1 ms (17.3 to 19.2) | 285.3 ms (277.9 to 293.8) |
| Idle memory, PSS of all processes, 8 s after the start (median of 3 runs, with the range) | 200.3 MiB (199.6 to 200.3) | 23.0 MiB (22.8 to 23.1) | 349.7 MiB (349.5 to 407.6) |
| Idle memory, RSS of all processes (median of 3 runs) | 249.6 MiB | 29.5 MiB | 662.1 MiB |
| Idle private memory, clean and dirty (median of 3 runs) | 189.8 MiB | 20.3 MiB | 229.9 MiB |
| Processes and threads while idle | 1 and 49 | 1 and 5 | 3 and 88 |
| Idle GPU memory, 8 s after the start | 54 MiB | 0 MiB | 59 MiB |
| CPU time in 5 s of idling (median of 3 runs) | 0.0 ms | 0.0 ms | 120.0 ms (120 to 160) |
| Executable, `--release`, not stripped | 58.54 MiB | 14.08 MiB | 10.57 MiB |
| Executable after `strip --strip-all` | 42.39 MiB | 10.22 MiB | 6.78 MiB |
| Shared libraries linked (`ldd`) | 10 | 4 | 143 |
| Scrolling 200 rows, frames per second (median of 5 runs, with the range) | 222.7 (212.7 to 227.4) | 221.8 (220.5 to 224.2) | 60.34 (60.32 to 60.36) |
| Gap between frames while scrolling: p50, p95 and p99 (medians of 5 runs) | 4.17, 8.36 and 9.12 ms | 4.48, 4.70 and 4.81 ms | 17, 18 and 19 ms |
| Longest gap between frames in any run | 12.95 ms | 6.32 ms | 22 ms |
| Gaps over 33.3 ms in 900 frames | 0 | 0 | 0 |
| Time in the UI callback per frame: p50 and p95 (medians of 5 runs) | 18.5 and 34.1 µs | 73.8 and 129.3 µs | 0 and 1,000 µs (the clock has steps of 1 ms) |

The working report gave, as the longest gap, the median over the 5 runs of each run's longest gap: 11.15 ms, 5.30 ms and 20 ms. The row above was taken from the raw results on 2026-12-09 and gives the longest gap in any run.

### How each figure was measured

**Start.** The harness took the time just before it started the process, and each app printed a line when its first frame had been drawn. The three apps were run in turn, 5 times each. GPUI printed from a callback for the frame after its first render. CPUI asked for a repaint after its first frame and printed when the next frame began. The Tauri page built its 200 rows, waited two animation frames and then called a Rust command that printed.

The report put the difference down to what each base sets up before its first frame. CPUI sets up no GPU device and no shaders. GPUI sets up a `wgpu` device on Vulkan and its shaders. Tauri starts two WebKit processes, GTK and the page. ASTAROT's real UI adds the React bundle on top of that.

**Idle memory and GPU memory.** After the first frame the app was left alone. At 3, 5 and 8 seconds the harness added up `Rss`, `Pss`, `Private_Dirty`, `Private_Clean` and `Anonymous` from `/proc/<pid>/smaps_rollup`, and the CPU time from `/proc/<pid>/stat`, over the process and all its descendants. GPU memory is the frame buffer use that `nvidia-smi pmon` reported for those processes. The three apps were run in turn, 3 times each.

The Tauri prototype ran as three processes. In one run its main process held 120.5 MiB (PSS), `WebKitWebProcess` held 172.3 MiB and `WebKitNetworkProcess` held 56.7 MiB. The sum of RSS, 662.1 MiB, counts the shared GTK and WebKit libraries once for each process. PSS divides them among the processes.

**Executable size.** The size is that of the one executable file, before and after `strip --strip-all`. CPUI's own repository builds its releases with `opt-level = 2`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"` and `strip = true`, so the sizes its README gives are smaller than these. The Tauri executable is the smallest because the drawing engine is outside it: WebKitGTK on Linux and the WebView2 Runtime on Windows.

**Scrolling.** With an environment variable set, each app warmed up for 15 frames and then scrolled the list from the top to the bottom and back, one step on every frame, for 180 frames. This was done 5 times, which gives 900 frames. GPUI and CPUI used their virtualized lists. The Tauri page used 200 DOM rows and set `scrollTop` on each animation frame. The scroll was driven through each base's API, not by a mouse wheel, so the delay of delivering input events is not in these figures.

GPUI and CPUI both followed the 240 Hz display at about 222 frames per second, and no gap passed 16.7 ms. CPUI's gaps varied less than GPUI's. This holds for a window of this size. Larger windows, and screens that animate all the time, were not measured.

WebKitGTK ran at 60 frames per second. The raw results count 492 of its 900 gaps as over 16.7 ms. The page's clock, `performance.now()`, came in steps of 1 ms, so a period of 16.67 ms reads as 16 ms or 17 ms. No gap passed 33.3 ms.

## Japanese input

Japanese input was not tried by hand. The prototypes were built and run without a person at the keyboard, and such a run cannot use an input method. What follows was read from the sources of the libraries and was not run.

| Base | How it reaches the input method | What was read in the source |
|---|---|---|
| GPUI with gpui-kit | The platform layer talks to the input method of the OS, and the library itself draws the text being composed | `gpui-base` keeps the marked text and its range (`replace_and_mark_text_in_range`) |
| CPUI | Through `winit` 0.30, and CPUI itself draws the text being composed | When a text field takes focus, CPUI allows the input method and tells it where the caret is (`set_ime_allowed`, `set_ime_cursor_area`). It draws the text being composed and the cursor in it |
| Tauri (WebView) | The browser engine's own support: WebView2 on Windows, and WebKitGTK through GTK's input method modules on Linux | Not read. This is what ASTAROT ships with |

On CPUI, how well Japanese input works on Windows and Linux depends on `winit`. The report asked for a check by hand on a real Windows PC and on a real Linux PC before a base was chosen. The check covers conversion, moving between clauses, the position of the candidate window, undoing a commit and what happens when focus moves.

## Parts, and what a port would cost

On 2026-12-05, `src-ui/` held 1,131 TypeScript and JavaScript files, 145 of them vanilla-extract styles, and 138 files used Segal. `src-tauri/` held seven kinds of special windows and OS integration: the frameless main window, the settings window, the Quick Chat window, the talk AI pill, the caption overlay, the companion overlay with the tray icon, and the VR UI.

### Segal's parts

Segal had 18 families of parts. The table says what each library had for them.

| Segal part | GPUI with gpui-kit 0.12.0 | CPUI 0.1.3 |
|---|---|---|
| Button, TextField and Textarea, Select, Switch, Toggle and ToggleGroup, Dialog, Popover, Tooltip, Progress, Combobox | A part for each | A part for each |
| Card, Badge, Item and ItemGroup | Parts to build them from | Parts to build them from |
| SettingGroup and SettingRow | A part made for settings pages | None. Built from form, row and separator parts |
| InlineConfirm, ChoiceCard | None. Built from a button or a radio | None. Built the same way |

Three points need work on either library:

- Segal's Select uses the native `<select>` of the OS on purpose. Both libraries draw the list themselves, so it needs a check with the VR pointer and in narrow windows.
- The search in Combobox treats full-width and half-width characters, and hiragana and katakana, as the same. That filter is ASTAROT's own and has to be ported.
- The UI text is in `locales/*.yml`, with a check of its own (`tools/i18n_gate`). Either library needs a loader for those files, and the check has to be connected.

### Special windows and OS integration

The report saw a larger gap here than in the parts.

- **Caption overlay** (transparent, always on top, click-through, shown without taking focus). GPUI has a transparent window background. Click-through and showing a window without focus need code for each OS. The published CPUI 0.1.3 had only "always on top". Windows without decorations, transparent windows and click-through were on its unreleased `dev` branch.
- **VR UI.** The Tauri app photographs a window parked off screen on Windows, and uses an offscreen GTK window on Linux (`src-tauri/src/vr_panel_surface.rs`). CPUI has an API that draws a screen into memory as RGBA pixels without a window and takes pointer and wheel input directly (`cpui::Offscreen`). The report judged it the best fit of the three for the VR UI. The existing VR screens would still have to be written again. GPUI's drawing without a window is made for tests, and taking the pixels out for a SteamVR overlay would be the app's own work.
- **Tray icon, global shortcuts, single instance and updates.** Tauri has plugins for all of them, and ASTAROT uses them. With GPUI or CPUI they are outside the UI library and are put together from separate crates. CPUI's roadmap lists them as optional crates for later.
- **A full port.** The UI files, the integration tests through Playwright, the Vitest tests, the kit catalog and the checks of UI text all assume React on the web. A full move builds nearly all of them again, and the report estimated months of work. It named a partial move as a way to try the benefits first, for example the VR UI or the small windows, against the cost of keeping two UI bases.

## Risks the report named

- gpui-kit 0.12.0 pins GPUI to one exact snapshot (`gpui-pre =0.3.15`) and resolves 809 crates. It draws on the GPU, so it shares GPU memory with VRChat and SteamVR.
- CPUI was first published on 2026-11-28 and was at 0.1.3. Its API was changing quickly between 0.1.3 and its `dev` branch. The report asked for time to watch it, on top of the 14 days the project waits before it takes a new version of a tool (`docs/development.md`).
- In CPUI's favor, it resolves 284 crates, builds from clean in about 26 seconds, and runs in one process with the Rust core, in the same language.

## What was not checked

1. Japanese input by hand: on Windows with Microsoft IME and Google Japanese Input, and on Linux with Fcitx5 on Wayland and on X11, and with IBus.
2. Everything on Windows. All figures here are from Linux, with WebKitGTK and Vulkan.
3. CPUI's CPU load in larger windows (1280 by 800 and up, and 4K with a high DPI), and with content that redraws all the time, such as a level meter or a fast log.

## What the report left to the maintainers

The report ended with three questions:

1. Which measure weighs most: memory and GPU memory beside VRChat, the number of ready parts, or the speed of development and the stability of Japanese input.
2. Whether a move would be full, partial or none.
3. Which check to run next.

The maintainers decided on 2026-12-05 to move the whole UI to CPUI. [ADR-021](../adr/adr-021-native-ui-on-cpui.md) records that decision, what it keeps and what still has to be checked, a check of Japanese input by hand among them. The first CPUI crates were measured on Windows in PR #1859.

---

# UI の基盤 3 つの試作（2026-12-05）（日本語版）

同じ設定画面を 3 つの UI の基盤で作り、計測した試作の記録です。基盤は、CPUI、GPUI と gpui-kit、最小の Tauri のアプリです。ASTAROT の次の UI の基盤を選ぶために行い、[ADR-021](../adr/adr-021-native-ui-on-cpui.md) の数値はここから取っています。試作では ASTAROT のコードを変えていません。

文章は 2026-12-05 に作業の報告として書いたものです。2026-12-09 に、この記録の形に直しました。PC の名前とその PC の中のパスを外し、ほかのプロジェクトについてソースに根拠のない記述を落としています。計測はやり直していません。試作のコード、計測のスクリプト、生のデータは、リポジトリの外に置いたままです。

値はすべて下の 1 台の PC で、そこに書いた負荷のもとで測ったものです。ほかの PC での結果を保証するものではありません。

## 要点

- CPUI が大きな差でいちばん軽い結果でした。最初のフレームまでの中央値は 18.1 ms、待機中のメモリは 23.0 MiB（PSS）で、GPU のメモリは使いませんでした。
- 部品がいちばんそろっていたのは GPUI と gpui-kit です。184.5 ms と 200.3 MiB で、GPU のメモリは 54 MiB、実行ファイルは `strip` のあとで 42.39 MiB でした。
- 最小の Tauri のアプリ（静的な HTML で、React なし）は、285.3 ms と、3 つのプロセスで 349.7 MiB で、GPU のメモリは 59 MiB でした。待機している 5 秒の間に CPU を 120 ms 使いました。ほかの 2 つは使っていません。
- CPUI 0.1.3 は、公開から 1 週間でした。公開版には透明なウィンドウもクリックを通すウィンドウもなく、トレイのアイコンとグローバルなショートカットは、ロードマップで後の作業とされていました。
- 日本語の入力は手で試していません。Windows では何も測っていません。大きなウィンドウも測っていません。
- 報告は、Windows と Linux で日本語の入力を手で試し、VR UI と字幕オーバーレイが新しい基盤で成り立つことを確かめるまでは、全面的な移行を決めないよう勧めていました。

## 計測した PC と動かしたもの

| 項目 | 値 |
|---|---|
| OS | Linux、カーネル 6.18（x86_64） |
| セッションと画面 | Wayland の KDE Plasma（XWayland あり）。2560×1440、240 Hz |
| CPU とメモリ | 論理コア 32、RAM 60 GiB |
| GPU とドライバー | NVIDIA GeForce RTX 4080 SUPER（16 GB）、ドライバー 620.85.02、Vulkan 1.4.363 |
| ツールチェーン | Rust 1.100.0 |
| WebView のランタイム | WebKitGTK 2.54.4（`webkit2gtk-4.1`）、GTK 3.24.52 |
| 負荷 | 計測の間、同じ PC で ASTAROT 0.8.0 の変異テストが動いていました。影響をならすため、3 つのアプリを順番に動かしました |

Windows の Tauri は WebView2 を使うので、メモリ、起動の時間、フレームレートは、ここの値と違います。

## 3 つの試作

どの試作も、860×640 論理ピクセルのウィンドウに、暗いテーマで同じ画面を描きました。日本語を入力する欄、スイッチ、スライダー、状態を示すラベルの付いたボタン、200 行のスクロールする一覧です。

Tauri の試作は、静的な HTML、CSS、JavaScript で作りました。React、Segal（ASTAROT の UI のキット）、Jotai を載せていません。ASTAROT の UI そのものではなく、UI が載っている土台を測るためです。

3 つとも、Cargo の標準の `--release` で、LTO なし、`strip` なしでビルドしました。ASTAROT の既定のリリースの設定に合わせています。

| 試作 | 解決したクレートの数 | クリーンビルド（`CARGO_BUILD_JOBS=8`） | 主なクレート |
|---|---:|---:|---|
| GPUI と gpui-kit | 809 | 1 分 31 秒 | `gpui-kit` 0.12.0、`gpui-component` 0.12.0、`gpui-base` 0.12.0、`gpui-pre` 0.3.15、`wgpu` 30.0.2、`accesskit` 0.25.2、`cosmic-text` 0.19.0 |
| CPUI | 284 | 約 26 秒 | `cpui` 0.1.3、`cpui-render` 0.1.3、`winit` 0.30.13、`softbuffer` 0.4.8、`swash` 0.2.10、`accesskit` 0.25.2 |
| 最小の Tauri | 435 | 36 秒 | `tauri` 2.12.5（ASTAROT が使っていた版）、`wry` 0.57.4、`tao` 0.37.3、`webkit2gtk` 2.0.2 |

2 つのライブラリのソースは、gpui-kit のコミット `2eac965` と CPUI のコミット `16e8457` で読みました。

## 結果

| 指標 | GPUI と gpui-kit 0.12.0 | CPUI 0.1.3 | 最小の Tauri 2.12.5（WebKitGTK） |
|---|---:|---:|---:|
| 起動から最初のフレームまで（5 回の中央値と範囲） | 184.5 ms（183.1〜216.0） | 18.1 ms（17.3〜19.2） | 285.3 ms（277.9〜293.8） |
| 待機中のメモリ。全プロセスの PSS、起動から 8 秒後（3 回の中央値と範囲） | 200.3 MiB（199.6〜200.3） | 23.0 MiB（22.8〜23.1） | 349.7 MiB（349.5〜407.6） |
| 待機中のメモリ。全プロセスの RSS（3 回の中央値） | 249.6 MiB | 29.5 MiB | 662.1 MiB |
| 待機中の Private のメモリ。Clean と Dirty（3 回の中央値） | 189.8 MiB | 20.3 MiB | 229.9 MiB |
| 待機中のプロセスとスレッドの数 | 1 と 49 | 1 と 5 | 3 と 88 |
| 待機中の GPU のメモリ、起動から 8 秒後 | 54 MiB | 0 MiB | 59 MiB |
| 待機している 5 秒の CPU 時間（3 回の中央値） | 0.0 ms | 0.0 ms | 120.0 ms（120〜160） |
| 実行ファイル。`--release`、strip なし | 58.54 MiB | 14.08 MiB | 10.57 MiB |
| `strip --strip-all` のあとの実行ファイル | 42.39 MiB | 10.22 MiB | 6.78 MiB |
| リンクしている共有ライブラリの数（`ldd`） | 10 | 4 | 143 |
| 200 行のスクロールの 1 秒あたりのフレーム数（5 回の中央値と範囲） | 222.7（212.7〜227.4） | 221.8（220.5〜224.2） | 60.34（60.32〜60.36） |
| スクロール中のフレームの間隔。p50、p95、p99（5 回の中央値） | 4.17、8.36、9.12 ms | 4.48、4.70、4.81 ms | 17、18、19 ms |
| どの回でもいちばん長かったフレームの間隔 | 12.95 ms | 6.32 ms | 22 ms |
| 900 フレームのうち 33.3 ms を超えた間隔 | 0 | 0 | 0 |
| 1 フレームあたりの UI のコールバックの時間。p50 と p95（5 回の中央値） | 18.5 と 34.1 µs | 73.8 と 129.3 µs | 0 と 1,000 µs（時計が 1 ms 刻み） |

作業の報告は、いちばん長い間隔として、各回のいちばん長い間隔の 5 回の中央値（11.15 ms、5.30 ms、20 ms）を挙げていました。上の行は、2026-12-09 に生のデータから取り直した、どの回でもいちばん長かった間隔です。

### それぞれの値の測り方

**起動。** 計測の道具は、プロセスを起動する直前の時刻を取ります。アプリは、最初のフレームを描き終えたら 1 行を出力します。3 つのアプリを順番に、5 回ずつ動かしました。GPUI は、最初の描画の次のフレームのコールバックで出力します。CPUI は、最初のフレームのあとに描き直しを求め、次のフレームが始まったときに出力します。Tauri のページは、200 行を作り、アニメーションのフレームを 2 つ待ってから、出力する Rust のコマンドを呼びます。

報告は、この差を、最初のフレームまでにそれぞれの基盤が用意するものの違いと見ていました。CPUI は GPU のデバイスもシェーダーも用意しません。GPUI は Vulkan の `wgpu` のデバイスとシェーダーを用意します。Tauri は WebKit のプロセス 2 つ、GTK、ページを起動します。ASTAROT の本物の UI では、そこに React のバンドルが加わります。

**待機中のメモリと GPU のメモリ。** 最初のフレームのあと、アプリには何もしません。3 秒後、5 秒後、8 秒後に、プロセスとその子孫の全部について、`/proc/<pid>/smaps_rollup` の `Rss`、`Pss`、`Private_Dirty`、`Private_Clean`、`Anonymous` と、`/proc/<pid>/stat` の CPU 時間を合計しました。GPU のメモリは、`nvidia-smi pmon` がそれらのプロセスについて報告したフレームバッファーの使用量です。3 つのアプリを順番に、3 回ずつ動かしました。

Tauri の試作は 3 つのプロセスで動きました。ある回では、本体のプロセスが 120.5 MiB（PSS）、`WebKitWebProcess` が 172.3 MiB、`WebKitNetworkProcess` が 56.7 MiB でした。RSS の合計の 662.1 MiB は、共有している GTK と WebKit のライブラリをプロセスごとに数えています。PSS は、それをプロセスの間で分けて数えます。

**実行ファイルの大きさ。** 実行ファイル 1 つの大きさを、`strip --strip-all` の前とあとで測りました。CPUI のリポジトリは、リリースを `opt-level = 2`、`lto = "fat"`、`codegen-units = 1`、`panic = "abort"`、`strip = true` でビルドするので、README の大きさはここの値より小さくなります。Tauri の実行ファイルがいちばん小さいのは、描画のエンジンが外にあるためです。Linux では WebKitGTK、Windows では WebView2 Runtime です。

**スクロール。** 環境変数を指定すると、アプリは 15 フレームの準備のあと、一覧を先頭から末尾まで動かして戻ります。1 フレームに 1 歩ずつ、180 フレーム続けます。これを 5 回行い、合計は 900 フレームです。GPUI と CPUI は、仮想化した一覧を使いました。Tauri のページは 200 個の DOM の行を使い、アニメーションのフレームごとに `scrollTop` を設定しました。スクロールは、マウスのホイールではなく、それぞれの基盤の API で動かしています。そのため、入力のイベントが届くまでの遅れは、この値に入っていません。

GPUI と CPUI は、どちらも 240 Hz の画面に 1 秒あたり約 222 フレームで追従し、16.7 ms を超えた間隔はありませんでした。間隔のばらつきは、CPUI のほうが GPUI より小さい結果でした。これは、この大きさのウィンドウでの結果です。もっと大きなウィンドウと、常にアニメーションする画面は測っていません。

WebKitGTK は 1 秒あたり 60 フレームで動きました。生のデータでは、900 の間隔のうち 492 が 16.7 ms を超えたと数えられています。ページの時計（`performance.now()`）が 1 ms 刻みだったので、16.67 ms の周期が 16 ms か 17 ms と読まれるためです。33.3 ms を超えた間隔はありませんでした。

## 日本語の入力

日本語の入力は、手で試していません。試作は、人がキーボードの前にいない状態でビルドして動かしていて、その形では入力方式を使えないためです。下の内容は、ライブラリのソースを読んだもので、動かして確かめてはいません。

| 基盤 | 入力方式とのつなぎ方 | ソースで読んだこと |
|---|---|---|
| GPUI と gpui-kit | プラットフォームの層が OS の入力方式とやり取りし、未確定の文字はライブラリが自分で描く | `gpui-base` が、未確定の文字とその範囲を持つ（`replace_and_mark_text_in_range`） |
| CPUI | `winit` 0.30 を通し、未確定の文字は CPUI が自分で描く | 入力欄にフォーカスが入ると、CPUI は入力方式を有効にし、キャレットの位置を伝える（`set_ime_allowed`、`set_ime_cursor_area`）。未確定の文字と、その中のカーソルを描く |
| Tauri（WebView） | ブラウザーのエンジンの対応をそのまま使う。Windows では WebView2、Linux では GTK の入力方式のモジュールを通した WebKitGTK | 読んでいない。ASTAROT が配布している形である |

CPUI では、Windows と Linux での日本語の入力の出来は `winit` に左右されます。報告は、基盤を選ぶ前に、実機の Windows と実機の Linux で手で確かめることを求めていました。確かめるのは、変換、文節の移動、候補のウィンドウの位置、確定の取り消し、フォーカスが動いたときの振る舞いです。

## 部品と、移植にかかるもの

2026-12-05 の時点で、`src-ui/` には TypeScript と JavaScript のファイルが 1,131 あり、そのうち 145 が vanilla-extract のスタイルでした。Segal を使うファイルは 138 でした。`src-tauri/` には、特別なウィンドウと OS との連携が 7 種類ありました。枠のないメインのウィンドウ、設定のウィンドウ、Quick Chat のウィンドウ、おしゃべりAI のピル、字幕オーバーレイ、トレイのアイコンを持つコンパニオンのオーバーレイ、VR UI です。

### Segal の部品

Segal には、部品が 18 系統ありました。下の表は、それぞれに当たるものが各ライブラリにあったかを示します。

| Segal の部品 | GPUI と gpui-kit 0.12.0 | CPUI 0.1.3 |
|---|---|---|
| Button、TextField と Textarea、Select、Switch、Toggle と ToggleGroup、Dialog、Popover、Tooltip、Progress、Combobox | それぞれに部品がある | それぞれに部品がある |
| Card、Badge、Item と ItemGroup | 組み立てる元の部品がある | 組み立てる元の部品がある |
| SettingGroup と SettingRow | 設定のページ用の部品がある | ない。フォーム、行、区切りの部品で組み立てる |
| InlineConfirm、ChoiceCard | ない。ボタンかラジオで組み立てる | ない。同じように組み立てる |

次の 3 点は、どちらのライブラリでも作業が要ります。

- Segal の Select は、わざと OS のネイティブの `<select>` を使っています。どちらのライブラリも一覧を自分で描くので、VR のポインターと狭いウィンドウでの確認が要ります。
- Combobox の検索は、全角と半角、ひらがなとカタカナを同じものとして扱います。この絞り込みは ASTAROT のもので、移植が要ります。
- 画面の文言は `locales/*.yml` にあり、専用の検査（`tools/i18n_gate`）があります。どちらのライブラリでも、このファイルを読む仕組みが要り、検査をつなぎ直す必要があります。

### 特別なウィンドウと OS との連携

報告は、部品よりもここに大きな差があると見ていました。

- **字幕オーバーレイ**（透明、最前面、クリックを通す、フォーカスを取らずに表示）。GPUI には透明なウィンドウの背景があります。クリックを通すことと、フォーカスを取らない表示には、OS ごとのコードが要ります。公開版の CPUI 0.1.3 にあったのは「最前面」だけです。装飾のないウィンドウ、透明なウィンドウ、クリックを通すウィンドウは、公開前の `dev` ブランチにありました。
- **VR UI。** Tauri のアプリは、Windows では画面の外に置いたウィンドウを撮影し、Linux では画面に出さない GTK のウィンドウを使います（`src-tauri/src/vr_panel_surface.rs`）。CPUI には、ウィンドウを作らずに画面を RGBA のピクセルとしてメモリに描き、ポインターとホイールの入力を直接受け取る API があります（`cpui::Offscreen`）。報告は、3 つの中で VR UI にいちばん合うと判断していました。ただし、いまの VR の画面は書き直しになります。GPUI のウィンドウなしの描画は試験用で、SteamVR のオーバーレイへピクセルを取り出す部分は、アプリの側で作ることになります。
- **トレイのアイコン、グローバルなショートカット、単一のインスタンス、更新。** Tauri にはどれにもプラグインがあり、ASTAROT が使っています。GPUI と CPUI では UI のライブラリの外になり、別のクレートを組み合わせます。CPUI のロードマップは、これらを後で足す任意のクレートとして挙げています。
- **全面的な移植。** UI のファイル、Playwright の結合テスト、Vitest の試験、キットのカタログ、画面の文言の検査は、どれも Web の React を前提にしています。全面的に移ると、そのほとんどを作り直すことになり、報告は数か月の作業と見積もっていました。先に利点を試す方法として、VR UI や小さなウィンドウだけを移す部分的な移行を挙げ、UI の基盤を 2 つ持つ保守の負担と比べていました。

## 報告が挙げたリスク

- gpui-kit 0.12.0 は、GPUI を 1 つのスナップショットに厳密に固定していて（`gpui-pre =0.3.15`）、809 のクレートを解決します。GPU で描くので、GPU のメモリを VRChat や SteamVR と分け合います。
- CPUI は 2026-11-28 に初めて公開され、0.1.3 でした。API は、0.1.3 と `dev` ブランチの間で速く変わっていました。報告は、道具の新しい版を入れる前に置く 14 日（`docs/development.md`）に加えて、様子を見る期間を求めていました。
- CPUI の良い点として、解決するクレートは 284 で、クリーンビルドは約 26 秒です。Rust の中核と同じ言語で、1 つのプロセスで動きます。

## 確かめていないこと

1. 手での日本語の入力。Windows では Microsoft IME と Google 日本語入力、Linux では Wayland と X11 の Fcitx5、それに IBus です。
2. Windows でのすべて。ここの値はどれも、WebKitGTK と Vulkan の Linux で測ったものです。
3. 大きなウィンドウ（1280×800 以上と、高い DPI の 4K）と、レベルメーターや速く流れるログのように常に描き直す内容での、CPUI の CPU の負荷。

## 報告が保守担当者に残したこと

報告は、3 つの問いで終わっていました。

1. どの指標をいちばん重く見るか。VRChat と並べたときのメモリと GPU のメモリ、すぐ使える部品の数、開発の速さと日本語の入力の安定のどれか。
2. 移行は、全面、部分、なしのどれにするか。
3. 次にどの確認をするか。

保守担当者は 2026-12-05 に、UI の全体を CPUI へ移すと決めました。[ADR-021](../adr/adr-021-native-ui-on-cpui.md) が、その決定、保つもの、まだ確かめる必要があるものを記録しています。手での日本語の入力の確認も、その 1 つです。CPUI の最初のクレートは、PR #1859 で Windows で計測しました。
