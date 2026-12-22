# Measurements behind the README's charts (2026-12-13)

[日本語版](#readme-のグラフのもとになった計測2026-12-13日本語版)

This is the record of the two sets of measurements that the "Performance" section of the README shows as charts: speech recognition and translation on Windows, and eight UI prototypes on Linux. The charts came in with PRs [#2177](https://github.com/kein5/astarot/pull/2177), [#2178](https://github.com/kein5/astarot/pull/2178) and [#2185](https://github.com/kein5/astarot/pull/2185).

The record was written on 2026-12-23 from the working reports of the measurements. Nothing was measured again. The prototypes, the measurement scripts and the raw results were kept outside the repository.

Each set was measured on one PC. The figures do not guarantee the results on other PCs.

## Speech recognition and translation on Windows

The PC ran Windows 11 with a Core i7-1255U and a GeForce RTX 3060 Ti.

| App | Speech recognition, median per utterance after warm-up | Model and how it ran |
|---|---:|---|
| ASTAROT 0.9.0-beta.1 | 93.8 ms | Qwen3-ASR 0.6B Q8_0 on speech.cpp 0.16.0, Vulkan |
| TTS Voice Wizard 1.8.0.2 | 100.2 ms | Windows speech recognition |
| VRCS 0.5.0 | 110.4 ms | Qwen3-ASR 0.6B Q8_0, Vulkan |
| VRCT 3.6.1 | 1,244.3 ms | Whisper base, CPU |

| App | Japanese to English, median per sentence | Model and how it ran |
|---|---:|---|
| ASTAROT 0.9.0-beta.1 | 366.5 ms | NLLB-200 distilled 600M int8, local, four CPU threads |
| VRCT 3.6.1 | 685.7 ms | NLLB-200 distilled 600M int8, local, four CPU threads |

The apps used different speech recognition models, so the first table does not compare the apps on equal terms. The translation table compares the same model with the same number of threads.

This record was made from the medians and conditions handed over for the charts. The full report stayed on the Windows PC. The number of utterances and sentences, their content and the spread of the values are not recorded here.

## UI prototypes on Linux

The method follows [the record of the three prototypes of 2026-12-05](ui-base-prototypes-2026-12-05.md), and the PC is the same one. The versions and the results differ from that record.

| Framework | Version | First frame, median of 5 runs (range) | Idle PSS, median of 3 runs (range) |
|---|---|---:|---:|
| CPUI | 0.3.0 | 16.5 ms (16.1 to 16.9) | 20.8 MiB (20.8 to 20.9) |
| Slint | 1.19.1 | 93.7 ms (83.1 to 123.6) | 113.3 MiB (113.3 to 113.5) |
| egui | 0.37.0 | 163.7 ms (154.1 to 201.0) | 159.6 MiB (157.5 to 159.9) |
| iced | 0.14.0 | 169.2 ms (158.6 to 173.7) | 156.1 MiB (156.0 to 156.3) |
| GPUI | 0.2.2 | 173.2 ms (159.7 to 229.0) | 210.0 MiB (210.0 to 210.1) |
| zgui | 0.1.0 | 177.2 ms (154.0 to 184.0) | 162.3 MiB (162.2 to 162.4) |
| Tauri | 2.13.0 | 301.1 ms (296.1 to 320.2) | 336.6 MiB (328.5 to 336.7) |
| NativeShell | 0.1.12 | 770.6 ms (754.2 to 784.9) | 192.7 MiB (192.7 to 196.9) |

### Conditions

- **PC**: CachyOS Linux 6.18.67, KDE Plasma on Wayland, 2560 by 1440 at 240 Hz, scale 1. Ryzen 9 9950X3D, 60 GiB of RAM, GeForce RTX 4080 SUPER with driver 620.85.02.
- **Toolchain**: Rust 1.100.0 with the standard `--release` profile. Tauri used WebKitGTK 2.54.4 and GTK 3.24.52. NativeShell used Flutter 2.5.3 and Dart 2.14.4.
- **Screen**: a window of 860 by 640 with a dark theme, a text field, a switch, a slider, a button that shows its state and a scrolling list of 200 rows. The Tauri prototype was static HTML, CSS and JavaScript with no React.
- **Time of day**: the six prototypes other than CPUI and Tauri ran in turn from 02:30 JST. CPUI and Tauri ran in turn from 05:06 JST. The one-minute load average was 0.8 to 7.3 in the first session and 2.2 to 4.7 in the second.

### How the figures were measured

- **First frame**: the time from just before the process started until the harness read a line that the app prints when its first frame has been drawn. CPUI printed at the start of the frame after the first one. Tauri printed after it had built the 200 rows and waited for two animation frames. The time until light leaves the screen was not measured.
- **Idle memory**: the sum of `Pss` in `/proc/<pid>/smaps_rollup` over the process and all its descendants, 8 seconds after the start. Tauri ran as three processes and the others as one. No process used swap in any run.

### Limits

- The CPUI and Tauri results come from another session under a different load, so they cannot be compared directly with the other six.
- The code of the prototypes of 2026-12-05 had not been kept. The CPUI and Tauri screens were rebuilt from the record, so a difference from the figures of 2026-12-05 cannot be put down to the versions alone.
- In all eight Tauri runs, WebKitGTK warned that it could not connect to the accessibility bus. Whether this changed the figures is unknown.
- Rune was left out because it had only prereleases.
- Windows, Japanese input and the ASTAROT app itself were not measured.

---

# README のグラフのもとになった計測（2026-12-13）（日本語版）

README の「パフォーマンス」でグラフにしている2組の計測の記録です。1つは Windows での音声認識と翻訳、もう1つは Linux での画面の試作8種類です。グラフは PR [#2177](https://github.com/kein5/astarot/pull/2177)、[#2178](https://github.com/kein5/astarot/pull/2178)、[#2185](https://github.com/kein5/astarot/pull/2185) で入りました。

この記録は計測したときの報告から2026-12-23に書き起こしました。測り直してはいません。試作のコード、計測のスクリプト、生の結果はリポジトリの外にあります。

どちらの組も1台の PC で測りました。ほかの PC での結果を保証するものではありません。

## Windows での音声認識と翻訳

PC は Core i7-1255U と GeForce RTX 3060 Ti を積んだ Windows 11 です。

| アプリ | 音声認識。ウォームアップ後の1発話あたりの中央値 | モデルと実行方式 |
|---|---:|---|
| ASTAROT 0.9.0-beta.1 | 93.8 ms | speech.cpp 0.16.0 の Qwen3-ASR 0.6B Q8_0、Vulkan |
| TTS Voice Wizard 1.8.0.2 | 100.2 ms | Windows 標準の音声認識 |
| VRCS 0.5.0 | 110.4 ms | Qwen3-ASR 0.6B Q8_0、Vulkan |
| VRCT 3.6.1 | 1,244.3 ms | Whisper base、CPU |

| アプリ | 日本語から英語。1文あたりの中央値 | モデルと実行方式 |
|---|---:|---|
| ASTAROT 0.9.0-beta.1 | 366.5 ms | ローカルの NLLB-200 distilled 600M int8、CPU 4スレッド |
| VRCT 3.6.1 | 685.7 ms | ローカルの NLLB-200 distilled 600M int8、CPU 4スレッド |

音声認識はアプリごとにモデルが違うので、最初の表は同じ条件での比較ではありません。翻訳の表は同じモデルを同じスレッド数で動かした比較です。

この記録はグラフのために受け取った中央値と条件から書きました。報告の全文は計測した Windows の PC に残っています。発話と文の数、その内容、値のばらつきの記録はここにありません。

## Linux での画面の試作

測り方は[2026-12-05の3つの試作の記録](ui-base-prototypes-2026-12-05.md)に合わせ、PC も同じものを使いました。ライブラリのバージョンと結果はその記録と違います。

| ライブラリ | 版 | 最初のフレームまで。5回の中央値（範囲） | 待機中の PSS。3回の中央値（範囲） |
|---|---|---:|---:|
| CPUI | 0.3.0 | 16.5 ms（16.1〜16.9） | 20.8 MiB（20.8〜20.9） |
| Slint | 1.19.1 | 93.7 ms（83.1〜123.6） | 113.3 MiB（113.3〜113.5） |
| egui | 0.37.0 | 163.7 ms（154.1〜201.0） | 159.6 MiB（157.5〜159.9） |
| iced | 0.14.0 | 169.2 ms（158.6〜173.7） | 156.1 MiB（156.0〜156.3） |
| GPUI | 0.2.2 | 173.2 ms（159.7〜229.0） | 210.0 MiB（210.0〜210.1） |
| zgui | 0.1.0 | 177.2 ms（154.0〜184.0） | 162.3 MiB（162.2〜162.4） |
| Tauri | 2.13.0 | 301.1 ms（296.1〜320.2） | 336.6 MiB（328.5〜336.7） |
| NativeShell | 0.1.12 | 770.6 ms（754.2〜784.9） | 192.7 MiB（192.7〜196.9） |

### 条件

- **PC**: CachyOS Linux 6.18.67、KDE Plasma の Wayland、2560×1440、240 Hz、倍率1。Ryzen 9 9950X3D、RAM 60 GiB、GeForce RTX 4080 SUPER、ドライバー 620.85.02。
- **道具**: Rust 1.100.0 の標準の `--release`。Tauri は WebKitGTK 2.54.4 と GTK 3.24.52、NativeShell は Flutter 2.5.3 と Dart 2.14.4。
- **画面**: 860×640、ダークテーマ。入力欄、スイッチ、スライダー、状態を示すボタン、200行のスクロールする一覧を置きました。Tauri の試作は静的な HTML、CSS、JavaScript で、React は使っていません。
- **時間帯**: CPUI と Tauri を除く6種類は、日本時間の02時30分から順番に動かしました。CPUI と Tauri は05時06分から交互に動かしました。1分間のロードアベレージは、前の組が0.8〜7.3、後の組が2.2〜4.7でした。

### 測り方

- **最初のフレーム**: プロセスを起動する直前から、アプリが最初のフレームを描いたあとに出す1行を計測側が読むまでの時間です。CPUI は最初の次のフレームの始まりで出し、Tauri は200行を作ってアニメーションフレームを2回待ってから出しました。画面から光が出るまでの時間は測っていません。
- **待機中のメモリ**: 起動から8秒後に、プロセスとその子孫すべての `/proc/<pid>/smaps_rollup` の `Pss` を合計しました。Tauri は3プロセス、ほかは1プロセスでした。どの回でもスワップは使われていませんでした。

### 限界

- CPUI と Tauri は別の時間帯に違う負荷で測ったので、ほかの6種類と直接は比べられません。
- 2026-12-05の試作のコードは残っていませんでした。CPUI と Tauri の画面は記録から作り直したので、2026-12-05の値との差をバージョンの違いだけのせいにはできません。
- Tauri の8回すべてで、アクセシビリティバスに接続できないという警告が出ました。値に影響したかどうかは分かっていません。
- Rune はプレリリース版しかなかったので外しました。
- Windows、日本語入力、ASTAROT 本体は測っていません。
