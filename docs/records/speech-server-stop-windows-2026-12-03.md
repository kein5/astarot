# Stopping the speech server on a real Windows PC (2026-12-03, #1342)

[日本語版](#実機の-windows-での音声サーバーの停止2026-12-031342日本語版)

This is the record of the check on a real Windows PC that #1342 asked for. The question was whether a stop of the speech server hangs on Windows, where `shutdown()` on a socket does not end a read blocked on it (#884). All values were measured on the PC below and are not a guarantee for other environments.

## Summary

- On this PC, `shutdown()` does not end a blocked read, as #884 found. The speech server no longer depends on it: since #1442 its reads wait with `WSAPoll` in 20 ms slices and look at the cancel between them.
- Stops while a low-latency standby request waits, and stops during the first warm-up, end in about 0.1 to 0.2 s on a real GPU, as `Stopped`.
- In 2 of 125 stops with low latency on, the stop was not confirmed. The one whose state was recorded ended as `speech_server_cleanup_unconfirmed`. The cause was not a read: the standby had stopped, and the speech.cpp process was still listed right after the stop, which took 1.55 s. See [A process that is slow to end](#a-process-that-is-slow-to-end).

## The PC and what ran

| Item | Value |
|---|---|
| OS | Windows 11 Home Insider Preview build 26320, x64 |
| CPU and GPU | Intel Core i7-1255U; NVIDIA GeForce RTX 3060 Ti (8 GB) as an external GPU over Thunderbolt, speech.cpp device `Vulkan1` |
| speech.cpp | 0.11.2, `windows-x64-vulkan`, the pinned SHA-256 (`89ffb275…`) |
| Model | Irodori-TTS 866M MF v4.1, Q8_0 |
| Code | `develop` at f56f2baeb |
| Build | Rust 1.100.0, target `x86_64-pc-windows-gnu` (CI builds with MSVC) |

## 1. `shutdown()` and a blocked read

A scratch program (not committed) connected to a listener that accepts and never answers, blocked a thread in `read`, and called `shutdown(Shutdown::Both)` on a clone 300 ms later.

| Read timeout | `shutdown()` | When the read returned (3 runs each) |
|---|---|---|
| None | `Ok(())` | 5.70 s later, when the peer closed (`Ok(0)`) |
| 2 s | `Ok(())` | 1.70 to 1.71 s later, by the read timeout (`TimedOut`) |

`shutdown()` succeeds but does not wake the read. This is what #1342 was about.

## 2. The stop tests with the stand-in server

`cargo test -p astarot-speech-server` passed on this PC (52 tests and 1 ignored; the first run failed 3 tests of `tests/builds.rs` with "the server did not settle", and the next run passed them; see [Other findings](#other-findings)). The two stop tests of #1592 were run 20 times each:

| Test | Failed | Stop took (min / mean / max) |
|---|---|---|
| `a_stop_while_a_standby_request_waits_is_confirmed_at_once` | 0 of 20 | 33 / 72 / 96 ms |
| `a_stop_during_the_warm_up_ends_its_request_at_once` | 0 of 20 | 29 / 46 / 61 ms |

With the transport's read changed to ignore the cancel while it waits (a local change, reverted), both failed 3 of 3 times on this PC: the warm-up stop took 1.056 to 1.066 s, and the standby stop was not confirmed (`close` false). This matches the simulation on Linux recorded on #1342.

## 3. Real GPU: stops while the standby runs

`the_real_standby_server_stops_cleanly_each_time` in `native/speech-server/tests/real.rs` (added for this check) starts the Japanese server with low latency on, waits for the standby, watches it for 1 to 1.3 s, and stops it. It ran 4 times, 125 stops in all. Rounds are counted from 0.

| Run | Stops | Not clean | Stop took (min / median / max) |
|---|---|---|---|
| 1 | 5: rounds 0 to 3, and round 4, whose stop was made and not confirmed (20 were planned; that version of the test ended at the first failure) | 1 (round 4) | 129 ms / 142 ms / not recorded (of rounds 0 to 3) |
| 2 | 20 | 1 (round 19) | 126 ms / 159 ms / 1.550 s |
| 3 | 40 | 0 | 98 ms / 140 ms / 222 ms |
| 4 | 60 | 0 | 97 ms / 142 ms / 734 ms |

- A standby request completed every 216 to 246 ms, of which 100 ms is the pause between requests. So one request took about 120 to 150 ms on this GPU, well under the 1 s the stop waits for the standby.
- The stop of run 2 that was not clean ended as `Failed` with `speech_server_cleanup_unconfirmed`, with the standby `stopped`, after 1.55 s, and the speech.cpp process was still listed by `tasklist` right after. Of the one in run 1 only this is known: `close` returned false within its 5 s. That version of the test did not record the state or the time.

## 4. Real GPU: a stop during the first warm-up

`the_real_server_stops_during_its_warm_up` starts the Japanese server and stops it 30 ms after it answered its checks, while it is still warming up.

| Shader cache | Runs | Stop took | Ended as |
|---|---|---|---|
| Empty (`__GL_SHADER_DISK_CACHE_PATH` set to a new empty folder) | 2 | 144, 152 ms | `Stopped` |
| Warm | 3 | 112, 127, 134 ms | `Stopped` |

A first version of the test stopped 300 ms after the checks. With an empty cache that stop took 156 ms and ended as `Stopped`; with a warm cache the warm-up had already ended by then, so the test now waits 30 ms.

## A process that is slow to end

On Windows, `OwnedChild::end` (`native/ops/src/process.rs`) calls `TerminateProcess` at once, waits 1 s for the exit, kills again and waits another 0.5 s. What was observed is the whole stop, 1.55 s, and the process still listed right after it. That matches both waits running out with the process still there, but it was not measured: `end` does not report an error of the kill or of the wait, and such an error could also end the waits. The 734 ms stop of run 4 may be the same delay within the limit; its parts were not measured.

To see whether the app's way of starting the process matters, a scratch program (not committed) started `speech.exe serve` directly, sent standby-like requests (a request, 100 ms, a request), and called `TerminateProcess` 1 to 1.4 s later.

| Started | Rounds | Exit after `TerminateProcess` (min / median / max) | Over 1 s |
|---|---|---|---|
| Directly, requests running | 80 | 129 / 180 / 454 ms | 0 |
| By the speech server (section 3) | 125 | Not measured. The whole stop took about 100 / 140 / 1,550 ms | Not measured |

The table's second row has the time of the whole stop, not of the process's end, so the two rows cannot be compared directly. The slow end did not show when the process was started directly, but 2 in 125 is too rare to say from 80 rounds that the way of starting matters. When the process of a stop that was not confirmed ended was not measured: the failures came before the test measured it. A few minutes after the failure of run 2, no speech.cpp process was running.

What it means for users on such a PC: rarely, a stop with low latency on shows "Stopping the previous server could not be confirmed. Restart ASTAROT.", and the Start button of that server stays disabled until ASTAROT restarts. When the process ends after that is not known.

> **Addendum** (2026-12-03, #1786): The measurement that followed is on [#1786](https://github.com/kein5/astarot/issues/1786#issuecomment-7379546264). On this PC, with all cores kept busy, 19 of 450 stops ended this way, and each process went 1.9 to 15.4 s after its stop began; with no load, none of 450 did. The stop now keeps its waits. A stop whose process is still there after them stays "Stopping" while the app looks for the process every 0.25 s, for up to 30 s from the start of the cleanup, and turning the feature on meanwhile says that the server is still stopping. Once the process is gone, the server is "Stopped" and starts again as usual. The message above shows only when the process is still there after 30 s. The current behavior is in [the state machine of the bundled server](../spec/reference/state-machines.md#bundled-server-lifecycle).

## Decisions (2026-12-03)

The decision items below were decided as follows.

1. #1342 closes (a). The slow end of the process goes to a new issue.
2. The slow end is measured first (c). The timing values are not changed.

> **Addendum** (2026-12-03, #1786): After the measurement, the slow end was decided as (b) of decision item 2: the waits do not get longer, and the end of a process still there after them is checked later. The measurement is not made finer.

## Decision items

1. **Whether #1342 closes.** What #1342 is about, a read that `shutdown()` does not wake, does not happen any more on Windows: sections 2 to 4. The remaining failure has another cause.
   - (a) Close #1342 with this record, and open a new issue for the slow end of the process.
   - (b) Keep #1342 open until the slow end is fixed too.
2. **What to do about the slow end** (if a fix is wanted).
   - (a) On Windows, wait longer for the exit after `TerminateProcess` (for example up to 5 s) before reporting `speech_server_cleanup_unconfirmed`. A stop or the app's exit then takes longer only when the process is slow to end.
   - (b) Treat a process that `TerminateProcess` was called on as ending, and check later that it is gone instead of disabling Start until a restart.
   - (c) Measure first: how long the slow process takes to end, how often it happens, and whether it depends on the external GPU, before choosing.

## Other findings

- The first run of `tests/builds.rs` failed 3 tests ("the server did not settle" within 10 s), and the run right after passed all 5. That run was the first start of newly built stand-in executables. The cause was not looked into.

---

# 実機の Windows での音声サーバーの停止（2026-12-03、#1342）（日本語版）

#1342 が求めた、実機の Windows での確認の記録です。Windows ではソケットの `shutdown()` で、止まっている読み取りが終わりません（#884）。そのため音声サーバーの停止が引っかかるかを確かめました。値はすべて下の PC で測ったもので、ほかの環境での保証ではありません。

## まとめ

- この PC でも #884 のとおり `shutdown()` では止まっている読み取りが終わりません。音声サーバーはもうこれに頼っていません。#1442 からは、読み取りは `WSAPoll` で 20 ミリ秒ずつ待ち、その合間に取り消しを見ます。
- 低遅延の待機の要求を待っている間の停止と、初回のウォームアップの間の停止は、実際の GPU で約 0.1〜0.2 秒で終わり、`Stopped` になりました。
- ただし低遅延をオンにした 125 回の停止のうち 2 回は、停止を確認できませんでした。状態を記録できた 1 回は `speech_server_cleanup_unconfirmed` で終わりました。原因は読み取りではありません。待機は止まっていて、1.55 秒かかった停止の直後にも speech.cpp のプロセスが残っていました。[終わるのが遅いプロセス](#終わるのが遅いプロセス)を見てください。

## PC と動かしたもの

| 項目 | 値 |
|---|---|
| OS | Windows 11 Home Insider Preview build 26320、x64 |
| CPU と GPU | Intel Core i7-1255U。Thunderbolt でつないだ外付けの NVIDIA GeForce RTX 3060 Ti（8 GB）。speech.cpp のデバイス名は `Vulkan1` |
| speech.cpp | 0.11.2、`windows-x64-vulkan`、固定した SHA-256（`89ffb275…`） |
| モデル | Irodori-TTS 866M MF v4.1、Q8_0 |
| コード | `develop` の f56f2baeb |
| ビルド | Rust 1.100.0、ターゲット `x86_64-pc-windows-gnu`（CI は MSVC でビルドします） |

## 1. `shutdown()` と止まっている読み取り

コミットしていない試しのプログラムで確かめました。接続を受けて何も返さない相手につなぎ、1 つのスレッドを `read` で止めておきます。300 ミリ秒後に複製したソケットで `shutdown(Shutdown::Both)` を呼びました。

| 読み取りの時間切れ | `shutdown()` | 読み取りが戻った時点（各 3 回） |
|---|---|---|
| なし | `Ok(())` | 5.70 秒後、相手が閉じたとき（`Ok(0)`） |
| 2 秒 | `Ok(())` | 1.70〜1.71 秒後、時間切れで（`TimedOut`） |

`shutdown()` は成功しますが、読み取りは起きません。#1342 が問題にしていたのはこの点です。

## 2. 代わりのサーバーでの停止の試験

この PC で `cargo test -p astarot-speech-server` が通りました（52 件、無視 1 件）。初回は `tests/builds.rs` の 3 件が「the server did not settle」で落ち、次の実行では通りました（[ほかに分かったこと](#ほかに分かったこと)）。#1592 の 2 つの停止の試験はそれぞれ 20 回動かしました。

| 試験 | 失敗 | 停止にかかった時間（最小 / 平均 / 最大） |
|---|---|---|
| `a_stop_while_a_standby_request_waits_is_confirmed_at_once` | 20 回中 0 回 | 33 / 72 / 96 ミリ秒 |
| `a_stop_during_the_warm_up_ends_its_request_at_once` | 20 回中 0 回 | 29 / 46 / 61 ミリ秒 |

通信土台の読み取りを、待っている間は取り消しを見ない形に変えると（手元だけの変更で、元に戻しました）、この PC で 2 つとも 3 回中 3 回落ちました。ウォームアップの停止は 1.056〜1.066 秒かかり、待機の停止は確認できませんでした（`close` が false）。#1342 に記録した Linux での模擬と同じ結果です。

## 3. 実際の GPU：待機が動いている間の停止

この確認のために `native/speech-server/tests/real.rs` に `the_real_standby_server_stops_cleanly_each_time` を足しました。低遅延をオンにして日本語のサーバーを起動し、待機の準備ができるのを待ちます。それから待機を 1〜1.3 秒見てサーバーを止めます。4 度動かし、合わせて 125 回止めました。回の番号は 0 から数えます。

| 実行 | 停止の回数 | きれいに止まらなかった回 | 停止にかかった時間（最小 / 中央値 / 最大） |
|---|---|---|---|
| 1 | 5。round 0〜3 と、止めたが確認できなかった round 4（20 回の予定。このときの試験は最初の失敗で終わる形でした） | 1（round 4） | 129 ミリ秒 / 142 ミリ秒 / 記録なし（round 0〜3 の値） |
| 2 | 20 | 1（round 19） | 126 ミリ秒 / 159 ミリ秒 / 1.550 秒 |
| 3 | 40 | 0 | 98 ミリ秒 / 140 ミリ秒 / 222 ミリ秒 |
| 4 | 60 | 0 | 97 ミリ秒 / 142 ミリ秒 / 734 ミリ秒 |

- 待機の要求は 216〜246 ミリ秒ごとに終わりました。このうち 100 ミリ秒は要求と要求の間の休みです。この GPU では要求 1 回が約 120〜150 ミリ秒で、停止が待機を待つ 1 秒より十分に短い時間です。
- 実行 2 できれいに止まらなかった回は、1.55 秒後に `speech_server_cleanup_unconfirmed` の `Failed` で終わりました。待機は `stopped` で、その直後にも speech.cpp のプロセスが `tasklist` に残っていました。実行 1 の回について分かっているのは、`close` が 5 秒以内に false を返したことだけです。そのときの試験は状態も時間も記録していませんでした。

## 4. 実際の GPU：初回のウォームアップの間の停止

`the_real_server_stops_during_its_warm_up` は日本語のサーバーを起動し、サーバーが確認に答えてから 30 ミリ秒後、まだウォームアップしている間に止めます。

| シェーダーのキャッシュ | 回数 | 停止にかかった時間 | 終わった状態 |
|---|---|---|---|
| 空（`__GL_SHADER_DISK_CACHE_PATH` に新しい空のフォルダー） | 2 | 144、152 ミリ秒 | `Stopped` |
| 温まっている | 3 | 112、127、134 ミリ秒 | `Stopped` |

最初の版の試験は、確認に答えてから 300 ミリ秒後に止めていました。空のキャッシュではその停止は 156 ミリ秒で終わり、`Stopped` になりました。温まったキャッシュではその時点でウォームアップが終わっていたので、いまの試験は 30 ミリ秒後に止めます。

## 終わるのが遅いプロセス

Windows の `OwnedChild::end`（`native/ops/src/process.rs`）は、すぐに `TerminateProcess` を呼びます。終了を 1 秒待ち、もう一度終わらせて、さらに 0.5 秒待ちます。測れたのは停止全体の 1.55 秒と、その直後にもプロセスが残っていたことです。2 つの待ちがどちらもプロセスの残ったまま過ぎたと考えると合いますが、それは測っていません。`end` は終わらせる処理や待つ処理のエラーを知らせず、そうしたエラーでも待ちは早く終わりえます。実行 4 の 734 ミリ秒の停止も、上限の内側に収まった同じ遅れかもしれません。その内訳は測っていません。

アプリの起動のしかたが関係するかを見るため、コミットしていない試しのプログラムでも測りました。`speech.exe serve` を直接起動し、待機と同じ形の要求（要求、100 ミリ秒の休み、要求）を送りながら、1〜1.4 秒後に `TerminateProcess` を呼びます。

| 起動のしかた | 回数 | `TerminateProcess` から終わるまで（最小 / 中央値 / 最大） | 1 秒を超えた回 |
|---|---|---|---|
| 直接、要求を送りながら | 80 | 129 / 180 / 454 ミリ秒 | 0 |
| 音声サーバーから（3 節） | 125 | 測っていません。停止全体は約 100 / 140 / 1,550 ミリ秒 | 測っていません |

表の 2 行目は停止全体の時間で、プロセスが終わるまでの時間ではないため、2 つの行はそのまま比べられません。直接起動したときには終わりの遅れが出ませんでした。ただ、125 回に 2 回という頻度では、80 回で出なかったからといって起動のしかたが関係するとは言えません。停止を確認できなかった回のプロセスがいつ終わったかは測れていません。失敗が出たのは試験がその時間を測るようになる前でした。実行 2 の失敗から数分後には、speech.cpp のプロセスは動いていませんでした。

このような PC の利用者には、次のように見えます。低遅延をオンにして止めると、まれに「前回のサーバーの停止を確認できません。ASTAROTを再起動してください。」が出ます。ASTAROT を起動し直すまで、そのサーバーの開始のボタンは押せません。プロセスがそのあといつ終わるかは分かっていません。

> **追記**（2026-12-03、#1786）：続けて行った計測の結果は [#1786](https://github.com/kein5/astarot/issues/1786#issuecomment-7379546264) にあります。この PC で全コアに負荷をかけると、450 回の停止のうち 19 回がこの形で終わり、プロセスは停止の開始から 1.9〜15.4 秒で消えました。負荷がないときは 450 回中 0 回でした。いまは停止の待ちはそのままです。待ちのあとにもプロセスが残っている停止は「停止処理中」のままになり、アプリが後始末を始めてから 30 秒まで、0.25 秒ごとにプロセスを探します。その間に機能をオンにすると、サーバーがまだ停止処理中だと伝えます。プロセスが消えればサーバーは「停止中」になり、いつもどおり開始できます。上のメッセージが出るのは、30 秒たってもプロセスが残っているときだけです。いまの扱いは[同梱サーバーの状態機械](../spec/reference/state-machines.md#同梱サーバーのライフサイクル)にあります。

## 決まったこと（2026-12-03）

下の判断が要ることは、次のとおり決まりました。

1. #1342 は (a) 閉じる。プロセスの終わりが遅い件は新しい Issue に分ける。
2. 終わりが遅いプロセスは (c) 先に測る。時間の値は変えない。

> **追記**（2026-12-03、#1786）：計測のあと、終わりが遅い件は判断 2 の (b) に決まりました。待ちは長くせず、待ちのあとにも残っているプロセスは、あとで消えたかを確かめます。計測は細かくしません。

## 判断が要ること

1. **#1342 を閉じるか。** #1342 が問題にした「`shutdown()` で起きない読み取り」は、Windows でももう起きません（2〜4 節）。残った失敗は別の原因です。
   - (a) この記録で #1342 を閉じ、プロセスの終わりが遅い件は新しい Issue にする。
   - (b) 終わりが遅い件も直るまで、#1342 を開いたままにする。
2. **終わりが遅い件をどうするか**（直す場合）。
   - (a) Windows では `TerminateProcess` の後の終了をもっと長く（たとえば最大 5 秒）待ってから `speech_server_cleanup_unconfirmed` にする。停止やアプリの終了が長くなるのは、プロセスの終わりが遅いときだけです。
   - (b) `TerminateProcess` を呼んだプロセスは終わりかけとみなし、再起動まで開始を止めるのではなく、あとで消えたことを確かめる。
   - (c) 先に測る。遅いプロセスが終わるまでの時間と頻度、外付けの GPU に関係するかを測ってから選ぶ。

## ほかに分かったこと

- `tests/builds.rs` の初回の実行で 3 件が落ち（10 秒以内に「the server did not settle」）、その直後の実行では 5 件とも通りました。初回は新しくビルドした代わりの実行ファイルを初めて起動したときでした。原因は調べていません。
