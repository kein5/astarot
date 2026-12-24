# astarot-audio-routing

[日本語版](#astarot-audio-routing日本語版)

Audio device enumeration, device identity, following the OS default devices, and
voice routing, in Rust (issue #280). Windows uses WASAPI and the MMDevice API; Linux
uses PipeWire through its native client API.

The Rust backend core (`native/core`, #285) uses it for the device lists, the choice
of microphone and speaker, Auto Select and the virtual microphone guide
(`controller/audio_devices.rs`). The table below maps the former Python modules to their Rust equivalents.

## What replaces what

| Python | Rust | Notes |
|---|---|---|
| [`audio_device_identity.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/audio_device_identity.py) | `src/identity.rs` | Same rules: the placeholder has no identity, a saved ID matches only itself, a legacy name migrates only when unique. |
| [`device_manager.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/device_manager.py) | `src/manager.rs`, `src/snapshot.rs` | One snapshot swapped as a whole; the same change flags and callbacks; the same monitor timing (below); Auto Speaker Select through the peak tracker, Auto Microphone Select through the OS default only. |
| [`active_endpoint_tracker.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/active_endpoint_tracker.py) | `src/tracker.rs` | Same 250 ms poll, 3 s window, ×2 ratio held 1 s, silence keeps the choice, meters activated once per endpoint, 2 s stop limit with the restart deferred until cleanup ends. |
| [`audio_routing/audio_router.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/audio_router.py) | `src/router.rs` | Includes the cancellation token with the start deadline (`CancelToken` of [`speechcpp_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/speechcpp_tts.py)). |
| [`audio_routing/monitor_output.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/monitor_output.py) | `src/monitor.rs` | |
| [`audio_routing/mute_state.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/mute_state.py) | `src/mute_state.rs` | Same file and format. |
| [`audio_routing/managed_route.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/managed_route.py) | `src/voice_route.rs` | |
| [`audio_routing/windows_route.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/windows_route.py) | `src/windows_route.rs` | Device access behind a trait, so the queue, stall and mute rules are tested on every OS. |
| [`audio_routing/devices_windows.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/devices_windows.py) | `src/naming.rs` (rules), `src/wasapi/` (devices) | |
| [`audio_routing/devices_pipewire.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/devices_pipewire.py) | `src/pipewire/output.rs`, `src/graph.rs` | A native playback stream instead of `pw-cat`. |
| [`audio_routing/pipewire_graph.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/pipewire_graph.py) | `src/graph_source.rs`, `src/pipewire/observer.rs` | A registry connection with server round trips instead of running `pw-dump`. |
| [`audio_routing/pipewire_graph_pipe.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/pipewire_graph_pipe.py) | `src/pipewire/feed.rs` | Same wire format. |
| [`audio_routing/pipewire_gate.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/pipewire_gate.py) | `src/graph.rs` (`parse_managed`), `src/pipewire/gate.rs` | Still changes mute through `astarot-voice-gate`. |
| [`audio_routing/managed_microphone.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/managed_microphone.py) | `src/pipewire/managed.rs` | The units Python and the core of 0.6.0 wrote are still made byte for byte (`tests/data/managed_units_vrct.json`, Python's output), to tell them apart from the user's. The core now writes them under the ASTAROT names (`tests/data/managed_units_astarot.json`) and retires its old ones (ADR-014, 2.8). |
| [`audio_routing/source_bridge.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/source_bridge.py) | `src/graph.rs` (selection, links), `src/pipewire/bridge.rs` | Still supervises `astarot-source-bridge`. |
| [`audio_routing/gc_guard.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/gc_guard.py) | — | Python's cyclic garbage collector paused playback; Rust has none. |
| [`audio_routing/virtual_mic.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/virtual_mic.py) | `src/virtual_mic.rs`, `src/platform.rs` | The recording end is read as 48 kHz mono converted by WASAPI, not in its own format through PortAudio. |
| The device choice in [`controller.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py) (`_selectedAudioDevice`, `_audioTarget`, the host of `_publishAudioDeviceLocked`) | `src/selection.rs` | Plus moving choices saved under other Windows hosts (`migrate_mic`, `migrate_speaker`). |

Timing kept from Python: the monitoring thread waits for an OS notification for at
most 2 s; without notifications (Linux, or a failed registration) every 2 s timeout
refreshes; with them, a notification refreshes at once and one idle refresh a minute
covers a missed event. A stop wakes the thread at once.

## Differences from the Python implementation

These follow from using the native APIs. The ones marked **needs a decision** are not
settled and are listed again under "Open questions".

- **Windows microphone hosts (needs a decision).** PortAudio listed every microphone
  under each of its hosts (MME, DirectSound, WASAPI, WDM-KS), and the default
  microphone came from MME. WASAPI lists each endpoint once, so the list has only the
  `Windows WASAPI` host. IDs of WASAPI rows are unchanged
  (`mic:Windows WASAPI:<endpoint id>`); at startup the core moves a selection saved
  under another host to the same device under WASAPI (`migrate_mic`).
- **Windows speaker IDs (needs a decision).** Python's loopback rows carried
  PortAudio's host index, so their IDs read `speaker:<index>:<endpoint id>`. The
  index is fixed at 2 (`PORTAUDIO_WASAPI_INDEX`, MME, DirectSound, WASAPI, WDM-KS
  in PyAudioWPatch builds) so saved IDs keep matching; this has not been checked
  against settings saved on a real PC.
- **Windows outputs saved under another host (needs a decision).** Python kept them
  listed while PortAudio showed them, and opened that host. Here such an entry stays
  listed while one WASAPI output has the same name (allowing for MME's 31-character
  cut), and opens that WASAPI output.
- **Windows rate and channel conversion.** WASAPI converts (`AUTOCONVERTPCM`) instead
  of PortAudio plus soxr and the mono-to-stereo widening.
- **Windows underflow.** The virtual microphone path reports a render buffer that ran
  dry after playback started (`output_underflow`), as PortAudio's
  `exception_on_underflow` did. The stream holds 100 ms and starts only once it is
  full (or at the end, for shorter audio). Starting after the first 10 ms write with a
  60 ms buffer made every message fail on the Steam Streaming devices, whose engine
  takes 30 ms at a time and two blocks right after the start (0.5.0-beta.5; measured
  with `tests/wasapi_live.rs`).
- **Windows direct bridge capture.** The Python bridge borrowed the transcription
  capture ([`capture_windows.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_windows.py), outside this issue); here a small WASAPI capture of
  its own delivers 48 kHz mono.
- **Rows without native IDs on Windows.** Every WASAPI row now has its endpoint ID, so
  rows that Python could only identify by slot get stable IDs.
- **`getOpenedDevice`** (resolving a PortAudio slot for the transcription recorder) is
  not ported: it belongs to the PortAudio recorder, which the speech recognition
  migration (#278) replaces.
- **Linux first list.** Python's manager listed Linux inputs only after the first
  monitoring pass; here the constructor enumerates once on every OS.
- **Linux output buffering.** About 85 ms per stream at any format (the pipe to
  `pw-cat` held 4 KiB, which is 85 ms only at 24 kHz mono). The stream requires
  PipeWire 0.3.49 or later for per-cycle sizing; supported distributions ship 1.0+.
- **Diagnostics.** Messages and codes go to a `Reporter` the host supplies; no device
  payload, text or audio is passed to it.

## Open questions

The questions about the Windows hosts, saved selections, the speaker ID prefix and
the PipeWire dependency are item 4 of "Decisions needed" in
`docs/records/core-integration.md`, with what the core does meanwhile (WASAPI
only, saved choices from other hosts moved to the same WASAPI device). Still open
here:

1. Whether the C helpers `astarot-voice-gate` and `astarot-source-bridge` should move to Rust
   too. They are outside #280 and already use libpipewire directly.

## Build

Linux needs the `libpipewire-0.3` development files and libclang (for the bindings);
Windows needs nothing beyond the MSVC toolchain. The PipeWire client is the
`pipewire` feature, on by default. Without it (`default-features = false`, as the
core's tests build) Linux lists no devices and plays nothing, and nothing PipeWire is
needed to build.

## Verification

`cargo test` runs the ports of the Python tests (identity, reconciliation and monitor
timing with a substitute clock, tracker hysteresis and meter cache, router and
monitor, managed route, managed microphone provisioning with real files, source bridge
failure cases, graph feed over a real pipe). OS access is behind traits, so these run
on every OS.

On a Linux desktop, `cargo test --test pipewire_live -- --ignored --test-threads=1`
compares the native graph with `pw-dump`, plays silence to a temporary null sink and
checks that its removal is reported, compares the device manager's list with the
graph, and keeps the observation fresh while short-lived streams come and go, as the
gate helper's own do.

The Windows code type-checks with `cargo check --target x86_64-pc-windows-msvc`. In CI
(`voice-tests.yml`), its unit tests (`cargo test --lib`) run on Windows in `headless`, and the
core's tests run it on Windows in `core-integration`; the playback to a Windows device was
measured with `tests/wasapi_live.rs` (above).

---

# astarot-audio-routing（日本語版）

音声デバイスの一覧、デバイスの識別、OSの既定のデバイスへの追従、声の経路を受け持つRustのクレートです（Issue #280）。WindowsではWASAPIとMMDevice APIを、LinuxではPipeWireのネイティブのクライアントAPIを使います。

Rustのバックエンドの中核（`native/core`、#285）が、デバイスの一覧、マイクとスピーカーの選択、Auto Select、仮想マイクの案内に使います（`controller/audio_devices.rs`）。下の表は、以前のPythonのモジュールとRustの対応です。

## 置き換えの対応

| Python | Rust | 補足 |
|---|---|---|
| [`audio_device_identity.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/audio_device_identity.py) | `src/identity.rs` | 規則は同じ。仮の項目は識別を持たず、保存したIDは同じIDだけに一致し、古い名前は1つに決まるときだけ移す。 |
| [`device_manager.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/device_manager.py) | `src/manager.rs`、`src/snapshot.rs` | 1つのスナップショットを丸ごと差し替える。変更のフラグとコールバック、監視の時間（下）は同じ。スピーカーのAuto Selectはピークの追跡で、マイクのAuto SelectはOSの既定だけで選ぶ。 |
| [`active_endpoint_tracker.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/active_endpoint_tracker.py) | `src/tracker.rs` | 250 msごとの確認、3秒の窓、1秒続く2倍の比、無音では選択を保つこと、エンドポイントごとに1回だけ有効にするメーター、停止の上限の2秒は同じ。後始末が終わるまで再起動を待つ。 |
| [`audio_routing/audio_router.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/audio_router.py) | `src/router.rs` | 開始の締め切りを持つ取り消しのトークン（[`speechcpp_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/speechcpp_tts.py)の`CancelToken`）を含む。 |
| [`audio_routing/monitor_output.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/monitor_output.py) | `src/monitor.rs` | |
| [`audio_routing/mute_state.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/mute_state.py) | `src/mute_state.rs` | ファイルと形式は同じ。 |
| [`audio_routing/managed_route.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/managed_route.py) | `src/voice_route.rs` | |
| [`audio_routing/windows_route.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/windows_route.py) | `src/windows_route.rs` | デバイスへのアクセスはトレイトの裏にあるので、キュー、停滞、ミュートの規則をどのOSでも試験できる。 |
| [`audio_routing/devices_windows.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/devices_windows.py) | `src/naming.rs`（規則）、`src/wasapi/`（デバイス） | |
| [`audio_routing/devices_pipewire.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/devices_pipewire.py) | `src/pipewire/output.rs`、`src/graph.rs` | `pw-cat`の代わりに、ネイティブの再生ストリームを使う。 |
| [`audio_routing/pipewire_graph.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/pipewire_graph.py) | `src/graph_source.rs`、`src/pipewire/observer.rs` | `pw-dump`を実行する代わりに、レジストリにつないでサーバーとの往復で読む。 |
| [`audio_routing/pipewire_graph_pipe.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/pipewire_graph_pipe.py) | `src/pipewire/feed.rs` | 送る形式は同じ。 |
| [`audio_routing/pipewire_gate.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/pipewire_gate.py) | `src/graph.rs`（`parse_managed`）、`src/pipewire/gate.rs` | ミュートは今も`astarot-voice-gate`を通して変える。 |
| [`audio_routing/managed_microphone.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/managed_microphone.py) | `src/pipewire/managed.rs` | Pythonと0.6.0の中核が書いたユニットは、利用者のものと見分けるために、今もバイト単位で同じものを作れる（`tests/data/managed_units_vrct.json`、Pythonの出力）。今の中核はASTAROTの名前で書き（`tests/data/managed_units_astarot.json`）、古いものを片付ける（ADR-014の2.8）。 |
| [`audio_routing/source_bridge.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/source_bridge.py) | `src/graph.rs`（選択とリンク）、`src/pipewire/bridge.rs` | 今も`astarot-source-bridge`を監督する。 |
| [`audio_routing/gc_guard.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/gc_guard.py) | — | Pythonでは循環ガベージコレクターが再生を止めることがあった。Rustにはない。 |
| [`audio_routing/virtual_mic.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/audio_routing/virtual_mic.py) | `src/virtual_mic.rs`、`src/platform.rs` | 録音側は、PortAudioを通して元の形式で読むのではなく、WASAPIが変換した48 kHzのモノラルとして読む。 |
| [`controller.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py)のデバイスの選択（`_selectedAudioDevice`、`_audioTarget`、`_publishAudioDeviceLocked`のホスト） | `src/selection.rs` | Windowsのほかのホストで保存した選択を移す処理を足した（`migrate_mic`、`migrate_speaker`）。 |

Pythonから変えていない時間は次のとおりです。監視のスレッドはOSの通知を最大2秒待ちます。通知がないとき（Linuxか、登録に失敗したとき）は、2秒の待ちが切れるたびに読み直します。通知があるときは、通知のたびにすぐ読み直し、見落としに備えて何もない間も1分に1回読み直します。停止はスレッドをすぐに起こします。

## Pythonの実装との違い

どれもネイティブのAPIを使うことによる違いです。**判断が要る**と書いたものは決まっておらず、「未解決の問い」にも挙げています。

- **Windowsのマイクのホスト（判断が要る）**。PortAudioは、すべてのマイクを各ホスト（MME、DirectSound、WASAPI、WDM-KS）の下に並べ、既定のマイクはMMEから取っていました。WASAPIは各エンドポイントを1回だけ並べるので、一覧にあるホストは`Windows WASAPI`だけです。WASAPIの行のID（`mic:Windows WASAPI:<エンドポイントのID>`）は変わりません。ほかのホストで保存した選択は、中核が起動時にWASAPIの同じデバイスへ移します（`migrate_mic`）。
- **WindowsのスピーカーのID（判断が要る）**。Pythonのループバックの行はPortAudioのホストの番号を持ち、IDは`speaker:<番号>:<エンドポイントのID>`でした。保存したIDが一致し続けるように、番号は2に固定しています（`PORTAUDIO_WASAPI_INDEX`。PyAudioWPatchのビルドではMME、DirectSound、WASAPI、WDM-KSの順）。実際のPCで保存した設定では確かめていません。
- **Windowsでほかのホストの下に保存した出力（判断が要る）**。Pythonは、PortAudioが示す間はその出力を一覧に残し、そのホストで開いていました。ここでは、同じ名前のWASAPIの出力が1つだけある間は一覧に残し（MMEが31文字で切ることを考慮します）、そのWASAPIの出力を開きます。
- **Windowsのサンプリング周波数とチャンネルの変換**。PortAudio、soxr、モノラルからステレオへの拡張の代わりに、WASAPIが変換します（`AUTOCONVERTPCM`）。
- **Windowsのアンダーフロー**。仮想マイクの経路は、再生が始まったあとに再生バッファーが空になったことを、PortAudioの`exception_on_underflow`と同じく知らせます（`output_underflow`）。ストリームは100 msを持ち、いっぱいになってから（短い音声では終わりで）始めます。60 msのバッファーで最初の10 msを書いたあとに始めると、Steam Streamingのデバイスではすべてのメッセージが失敗しました。このデバイスのエンジンは一度に30 msを取り、開始の直後には2ブロックを取るためです（0.5.0-beta.5。`tests/wasapi_live.rs`で計測）。
- **Windowsの直接ブリッジの録音**。Pythonのブリッジは音声認識の録音（[`capture_windows.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_windows.py)、このIssueの範囲外）を借りていました。ここでは、専用の小さなWASAPIの録音が48 kHzのモノラルを渡します。
- **Windowsでネイティブのエンドポイントを持たなかった行**。WASAPIの行はどれもエンドポイントのIDを持つようになったので、Pythonが位置でしか識別できなかった行も、変わらないIDを持ちます。
- **`getOpenedDevice`**（音声認識の録音のためにPortAudioの位置を解決する関数）は移植していません。PortAudioの録音に属するもので、音声認識の移行（#278）が置き換えます。
- **Linuxの最初の一覧**。Pythonの管理は、最初の監視のあとで初めてLinuxの入力を並べていました。ここでは、どのOSでも作るときに1回列挙します。
- **Linuxの出力のバッファー**。どの形式でも1ストリームあたり約85 msです（`pw-cat`へのパイプは4 KiBで、85 msになるのは24 kHzのモノラルのときだけでした）。周期ごとの大きさの指定には、PipeWire 0.3.49以降が要ります。対応するディストリビューションは1.0以降を配っています。
- **診断**。メッセージとコードは、ホストが渡す`Reporter`へ送ります。デバイスのデータ、文章、音声は渡しません。

## 未解決の問い

Windowsのホスト、保存した選択、スピーカーのIDの接頭辞、PipeWireへの依存についての問いは、`docs/records/core-integration.md`の「判断が要ること」の4にあります。それまでの間に中核がすること（WASAPIだけを使い、ほかのホストで保存した選択を同じWASAPIのデバイスへ移す）も書いてあります。ここで残っているのは次の1つです。

1. Cの補助プログラム`astarot-voice-gate`と`astarot-source-bridge`もRustに移すかどうか。#280の範囲の外で、すでにlibpipewireを直接使っています。

## ビルド

Linuxでは`libpipewire-0.3`の開発ファイルと、バインディングのためのlibclangが要ります。WindowsではMSVCのツールチェーンのほかに要るものはありません。PipeWireのクライアントは`pipewire`の機能で、既定で有効です。無効にすると（中核の試験のビルドのように`default-features = false`）、Linuxではデバイスを並べず、何も再生せず、ビルドにもPipeWireのものは要りません。

## 検証

`cargo test`は、Pythonの試験を移植したものを流します（識別、突き合わせ、代わりの時計での監視の時間、追跡のヒステリシスとメーターのキャッシュ、ルーターとモニター、管理された経路、本物のファイルでの管理されたマイクの用意、音源のブリッジの失敗、本物のパイプでのグラフの受け渡し）。OSへのアクセスはトレイトの裏にあるので、どのOSでも動きます。

Linuxのデスクトップでは、`cargo test --test pipewire_live -- --ignored --test-threads=1`が、ネイティブのグラフを`pw-dump`と比べ、一時的なnull sinkに無音を再生してその取り外しが報せられることを確かめ、デバイスの管理の一覧をグラフと比べます。また、ミュートの補助プログラム自身のものなど短い寿命のストリームが出入りする間も、観測が新しいまま保たれることを確かめます。

Windowsのコードは`cargo check --target x86_64-pc-windows-msvc`で型を検査します。CI（`voice-tests.yml`）では、単体の試験（`cargo test --lib`）が`headless`でWindowsの上で動き、中核の試験が`core-integration`でWindowsの上で動かします。Windowsのデバイスへの再生は`tests/wasapi_live.rs`で計測しました（上）。
