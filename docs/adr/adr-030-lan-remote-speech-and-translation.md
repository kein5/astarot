---
date: 2026-12-26
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-26
evidence:
  - docs/adr/adr-030-lan-remote-speech-and-translation.md
  - docs/adr/adr-001-external-speechcpp-and-voice-worker.md
  - docs/adr/adr-008-external-speech-engines.md
  - docs/adr/adr-012-audio-ai-runtime-consolidation.md
  - docs/adr/adr-013-secret-store.md
  - native/net-transport/src/url.rs
  - native/core/src/net_policy.rs
---
# ADR-030: Allow LAN remote inference for speech and translation under the shared network policy, with optional client API keys and a later server mode

[日本語版](#adr-030-音声認識読み上げ翻訳のlanリモート推論を共通の通信方針と任意のクライアントapiキーおよび後続のサーバーモードで許可する日本語版)

Decision owners: the repository maintainers
Related: [ADR-001](adr-001-external-speechcpp-and-voice-worker.md) (external speech.cpp and voice worker), [ADR-008](adr-008-external-speech-engines.md) (external speech synthesis engines), [ADR-012](adr-012-audio-ai-runtime-consolidation.md) (audio AI runtime consolidation), [ADR-013](adr-013-secret-store.md) (OS credential store), [ADR-015](adr-015-translation-llm-runtime-exception.md) (TranslateGemma runtime exception), [ADR-018](adr-018-talk-ai-through-external-services.md) (Talk AI external services), [ADR-021](adr-021-native-ui-on-cpui.md) (native CPUI app), [ADR-028](adr-028-node-kinds-by-runtime.md) (node kinds by runtime)

Status: Accepted on 2026-12-26 (maintainer decision set 567). The premises are the Rust core and CPUI desktop app on `main`, with 0.10.0 in beta.

## 1. Context

Running speech recognition, text to speech, and local translation alongside VRChat competes for GPU memory and compute on the VR PC. ASTAROT already supports connecting to external inference servers over HTTP and WebSocket for translation, batch recognition, Talk AI, and external speech servers, and already enforces a shared client network policy that allows plain HTTP and WebSocket on loopback and private LAN ranges while requiring TLS elsewhere.

However, speech recognition over `speech.cpp`, text to speech over `speech.cpp`, and external Japanese synthesis engines (VOICEVOX, SHAREVOX, AivisSpeech, and COEIROINK v2) remain restricted to plain loopback HTTP under ADR-001 and ADR-008. In addition, the speech listener monitor probes external addresses every 20 ms and checks the local OS TCP listener table on Windows, which falsely treats a remote host as unavailable, and the OpenAI-compatible translation client requires a non-empty API key even for keyless LAN servers.

Because users want minimal setup on the remote PC, forcing users to manage multiple standalone server binaries and reverse proxies permanently is not enough, while shipping a separate server application from the start would duplicate model management, updates, and distribution maintenance.

## 2. Decision

1. **Staged architecture: LAN client support first, ASTAROT server mode second.**
   First extend ASTAROT as a client so it can connect to external speech and translation servers on the LAN with minimal configuration. Next, introduce an in-app server mode in ASTAROT itself so the remote PC reuses existing model downloads, GPU selection, and updates behind one listening port and one API key. A separate standalone server package is not built now.
2. **Unify client network policy for speech with the existing LAN policy (revising ADR-001 and ADR-008).**
   - External `speech.cpp` servers (realtime ASR, Server VAD, and TTS) and external Japanese synthesis engines (VOICEVOX, SHAREVOX, AivisSpeech, and COEIROINK v2) may connect over plain HTTP/WebSocket to loopback and LAN addresses (RFC 1918 private IPv4 ranges, IPv4/IPv6 link-local, IPv6 unique local addresses, and `.local` names resolved to those ranges), and over HTTPS/WSS with standard root certificate verification elsewhere. Optional base path prefixes are allowed so reverse proxies and single-port gateways can route by path.
   - Overlay VPN and carrier-grade NAT space (`100.64.0.0/10`, including Tailscale) remains refused over plain HTTP/WebSocket. Users reaching a remote server across that range must use HTTPS/WSS.
   - Bundled child servers started by ASTAROT itself and the local microphone caption worker stay restricted to loopback.
   - The rest of ADR-001 (PCM format validation, streaming playback, no automatic resend, and no extra inference runtimes outside ADR-012) and ADR-008 (no bundling or redistribution of engines or voice libraries, and user responsibility for voice credits and terms) remain unchanged.
   - This client-side LAN plaintext allowance is intentionally distinct from the existing TLS requirement for ASTAROT's WebSocket and OBS listener adapters.
3. **Plaintext LAN warning and explicit remote visibility.**
   When a user configures a non-loopback plain HTTP/WebSocket address for speech or translation, the settings UI displays a clear warning that audio or text is sent to that host unencrypted across the local network. Saving the address and turning on the feature serve as consent, matching external translation and batch recognition; no unsolicited network connection is made at launch for unselected remote servers.
4. **API key authentication: optional on the client, required by default in server mode.**
   - Client connections to external `speech.cpp` servers and LAN OpenAI-compatible translation endpoints treat API keys as optional so keyless local servers work without extra setup.
   - When an API key is configured, the client sends it as a Bearer token on HTTP requests and WebSocket handshakes, stores it exclusively in the OS credential store per ADR-013 (never in plain config files or logs), and blocks silent reuse across a changed destination URL until the key is re-entered or removed.
   - In the future ASTAROT server mode, API key authentication is required by default to prevent unauthenticated LAN exposure.
5. **Local boundaries and server-side responsibilities.**
   - Audio capture, virtual microphone output, stop, mute, voice conversion (RVC), and VRChat Chatbox sending and ordering remain strictly on the client PC. Remote servers never send OSC directly to VRChat.
   - Periodic low-latency keep-alive loops must not be sent across the LAN from the client; in server mode, keep-alive stays local on the server PC.
   - Remote speech listeners must not be polled with local OS TCP table queries or rapid 20 ms reconnect probes; stream timeouts and cancellation govern remote failures.
   - TranslateGemma prompt template handling is deferred to the future server mode and is not added to the generic OpenAI-compatible client now.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Client-only forever | Keep users launching standalone `speech.cpp` and translation servers manually on the remote PC | Leaves high setup and multi-port management burden on the remote PC |
| Separate standalone server app from the start | Build and ship a new server binary and installer alongside ASTAROT | Duplicates model catalog, consent, updater, CI, and release maintenance |
| Require TLS for all LAN speech connections | Mandate certificates and custom CA or certificate pinning on LAN | Adds certificate management and pairing friction on both PCs, conflicting with minimal server-side setup |
| Allow plaintext HTTP on `100.64.0.0/10` | Treat CGNAT and overlay VPN addresses as trusted LAN | `100.64.0.0/10` is also used by ISP CGNAT; unencrypted transmission there risks unintended network exposure |
| Require API keys on all client LAN connections | Reject empty keys for external `speech.cpp` and LAN OpenAI-compatible servers | Blocks connecting to unauthenticated standalone servers on a private LAN |
| Keep ADR-008 engines loopback-only | Allow LAN only for `speech.cpp` and block LAN VOICEVOX/COEIROINK | Uses the same HTTP client path with near-zero extra cost while serving a common dual-PC VRChat setup |

## 4. Consequences

- Users with a second PC on the same LAN can offload ASR, TTS, external Japanese synthesis engines, and translation without extra runtime dependencies or changes to ADR-012.
- Client-side transport, credential storage, and warning behavior become consistent across speech, translation, and Talk AI.
- Sending audio or text over plain HTTP on a LAN exposes traffic to observers on that network; the UI warns the user clearly, and HTTPS/WSS remains supported for encrypted setups.
- Because the standard TLS verifier trusts Mozilla root certificates only, self-signed LAN certificates are not accepted without a separate trust mechanism.
- Remote TTS streams rely on HTTP deadlines rather than local listener-table polling to detect a dropped server.
- Existing loopback configurations remain compatible without migration.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| URL policy | Loopback, RFC 1918, link-local, IPv6 ULA, `.local`, base paths, and HTTPS/WSS are accepted; public plaintext HTTP and `100.64.0.0/10` plaintext HTTP are refused | Unit tests in `native/tts`, `native/transcription`, `native/net-transport`, and `native/core` |
| Remote listener handling | Non-loopback TTS requests do not invoke local TCP listener tables or 20 ms external probe loops | Unit tests in `native/tts` |
| Optional auth & secrets | Optional Bearer headers are sent when configured, omitted when empty, stored in the OS credential store, never written to `config.json` or logs, and guarded on URL change | Unit and core tests in `native/tts`, `native/transcription`, `native/translation`, and `native/core` |
| Plaintext LAN warning | Configuring a non-loopback plain HTTP URL shows an unencrypted-LAN warning in the settings UI without unsolicited startup traffic | CPUI tests in `native/ui` and `native/app` |
| Real LAN hardware latency | Wired LAN and Wi-Fi TTS onset latency, realtime ASR latency, and VRCT-Server prompt compatibility are not yet measured on physical dual-PC hardware | Deferred to dedicated physical LAN testing before promoting remote inference as a headline feature |

## 6. Revisit triggers

- Demand for headless Linux or Docker deployments that cannot run the desktop app's server mode justifies a separate server binary.
- Users need encrypted LAN transport without public CA certificates, requiring CA bundle or TOFU certificate pinning.
- Physical LAN measurements show client-side pre-warm requests hurt multi-client contention or latency and need a dedicated toggle.
- Upstream `speech.cpp` adds built-in authentication or native multi-model routing that simplifies standalone deployment.

## 7. Open questions

- Partial ADR supersession metadata: whether ADR-001 and ADR-008 should stay `validity: implementation_changed` with partial-revision notes or move to `validity: replaced` with `superseded_by: ADR-030` (to be decided in the pull request introducing this ADR).
- Whether `Custom_Whisper` batch recognition should be selectable on Linux main switches alongside realtime `speech.cpp` (deferred to a separate issue if needed).
- Exact endpoint paths, capability discovery format, and headless CLI options for Stage 2 ASTAROT server mode (to be decided when Stage 2 begins).

---

# ADR-030: 音声認識・読み上げ・翻訳のLANリモート推論を、共通の通信方針と任意のクライアントAPIキーおよび後続のサーバーモードで許可する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-001](adr-001-external-speechcpp-and-voice-worker.md)（外部speech.cppと独立した音声ワーカー）、[ADR-008](adr-008-external-speech-engines.md)（外部の合成音声エンジン）、[ADR-012](adr-012-audio-ai-runtime-consolidation.md)（音声AIランタイムの集約）、[ADR-013](adr-013-secret-store.md)（OSの資格情報ストア）、[ADR-015](adr-015-translation-llm-runtime-exception.md)（TranslateGemmaのランタイム例外）、[ADR-018](adr-018-talk-ai-through-external-services.md)（おしゃべりAIの外部サービス接続）、[ADR-021](adr-021-native-ui-on-cpui.md)（CPUIによるネイティブUI）、[ADR-028](adr-028-node-kinds-by-runtime.md)（ランタイムごとのノード種別）

Status: 2026-12-26に採用（保守担当者の判断セット567）。前提は`main`上のRust中核とCPUIデスクトップアプリ、0.10.0ベータ段階。

## 1. Context（背景）

VRChatと同時に音声認識、読み上げ、ローカル翻訳を動かすと、VR用PCのGPUメモリと計算資源が競合する。ASTAROTはすでに翻訳、バッチ音声認識、おしゃべりAI、外部音声サーバー向けにHTTPとWebSocketの外部接続経路を持ち、ループバックとプライベートLAN帯域では平文HTTP/WebSocketを許可し、それ以外ではTLSを必須とする共通のクライアント通信方針を備えている。

しかし、`speech.cpp`による音声認識と読み上げ、および外部の日本語合成音声エンジン（VOICEVOX、SHAREVOX、AivisSpeech、COEIROINK v2）は、ADR-001とADR-008のもとでループバックの平文HTTPに限定されたままだった。さらに、読み上げ側の生存監視は外部アドレスへ20 msごとに接続プローブを送り、Windowsでは自PCのTCPリッスン表を参照するため、LAN上の別PCを誤って停止扱いにする問題があった。また、OpenAI互換の翻訳接続は認証不要なLANサーバーであっても空でないAPIキーを要求していた。

利用者からは「リモートサーバー側の設定をできるだけ少なくしたい」という要望がある。単体サーバーの手動運用だけでは負担が残る一方、最初から別の専用サーバーアプリを新設すると、モデル管理、更新、配布の保守負担が二重になる。

## 2. Decision（決定）

1. **段階的な構成を採る。第1段階で接続側のLAN対応を入れ、第2段階でASTAROT本体のサーバーモードを追加する。**
   まずASTAROTを接続側としてLAN上の外部音声サーバーと翻訳サーバーへ最小限の設定で繋げるようにする。続いて第2段階でASTAROT自身にサーバーモードを入れ、リモートPC側でも既存のモデル取得、GPU選択、自動更新を単一ポートと単一APIキーの後ろで再利用する。別の専用サーバー配布物は現段階では作らない。
2. **音声系のクライアント通信方針を既存のLAN方針へ統一する（ADR-001とADR-008の改訂）。**
   - 外部の`speech.cpp`サーバー（リアルタイムASR、Server VAD、TTS）と外部の日本語合成音声エンジン（VOICEVOX、SHAREVOX、AivisSpeech、COEIROINK v2）について、ループバックおよびLAN帯域（RFC 1918のプライベートIPv4、IPv4/IPv6リンクローカル、IPv6ユニークローカル、およびこれらへ解決される`.local`名）宛ての平文HTTP/WebSocketを許可し、それ以外は標準のルート証明書検証を伴うHTTPS/WSSを要求する。リバースプロキシや単一ポートのゲートウェイに対応するため、任意のベースパス接頭辞も許可する。
   - オーバーレイVPNおよびキャリアグレードNAT帯域（Tailscaleを含む`100.64.0.0/10`）への平文HTTP/WebSocketは引き続き拒否する。この帯域越しの接続にはHTTPS/WSSを使う。
   - ASTAROT自身が起動する同梱サーバー子プロセスと、ローカルのマイク字幕ワーカーはループバック限定のまま維持する。
   - ADR-001のその他の決定（PCM形式の検証、逐次再生、自動再送の禁止、ADR-012の範囲外で推論ランタイムを増やさないこと）と、ADR-008のその他の決定（エンジンと音声ライブラリを同梱・再配布しないこと、クレジット表記と利用規約の遵守責任は利用者にあること）は維持する。
   - クライアント側のLAN平文許可は、ASTAROTのWebSocketおよびOBS待ち受けアダプターの既存TLS必須方針とは意図的に区別する。
3. **平文LAN警告とリモート送信の明示。**
   音声や翻訳でループバック以外の平文HTTP/WebSocketアドレスを設定したときは、音声やテキストが指定したPCへ暗号化されずにローカルネットワーク経由で送信される旨の警告を設定画面に表示する。アドレスの保存と機能のオン操作を同意とみなし、既存の外部翻訳やバッチ音声認識と揃える。選んでいないリモートサーバーへ起動時に自動接続することはしない。
4. **APIキー認証は接続側では任意、サーバーモード側では既定必須とする。**
   - 外部`speech.cpp`サーバーとLAN上のOpenAI互換翻訳サーバーへの接続では、認証なしサーバーでも手間なく使えるようAPIキーを任意とする。
   - APIキーが設定された場合はHTTP要求とWebSocketハンドシェイクの両方でBearerトークンとして送信し、ADR-013に従いOSの資格情報ストアのみに保管する（平文の設定ファイルやログには出さない）。接続先URLが変わったときは、キーを再入力または削除するまで元のキーを新しい先へ送らない。
   - 後続のASTAROTサーバーモードでは、無認証でのLAN公開を防ぐためAPIキー認証を既定で必須とする。
5. **ローカル側で守る境界とサーバー側へ切り離す責務。**
   - 音声の録音・出力、仮想マイク、停止、ミュート、声質変換（RVC）、VRChatのチャットボックス送信と順序保証は、すべて接続側PCに留める。リモートサーバーからVRChatへ直接OSC送信させない。
   - 低遅延維持のための高頻度な待機要求はクライアントからLAN越しに送らない。サーバーモードではサーバー側PCのローカル処理として完結させる。
   - リモートの読み上げサーバーに対しては、自PCのTCPリッスン表参照や20 ms間隔の再接続プローブを行わず、HTTPストリームのタイムアウトとキャンセルで失敗を扱う。
   - TranslateGemma専用のプロンプトテンプレート処理は第2段階のサーバーモードで吸収し、第1段階では汎用OpenAI互換クライアントへ追加しない。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 接続側のみを恒久案にする | リモートPCで単体の`speech.cpp`や翻訳サーバーを毎回手動起動してもらう | 複数ポート管理や配置の手間がリモートPC側に残り続ける |
| 最初から専用サーバーアプリを別配布する | ASTAROTとは別のサーバーバイナリとインストーラーを作って配布する | モデルカタログ、同意、更新機構、CI、リリース運用の保守が二重になる |
| LAN内でも音声通信にTLSを必須とする | LANサーバーにも証明書と独自CA指定やピン留めを必須とする | 証明書手配や初回確認の手間が両PCで増え、サーバー側の手間を減らす方針と反する |
| `100.64.0.0/10`でも平文HTTPを許可する | CGNATやオーバーレイVPN帯域を信頼できるLAN扱いに含める | ISPのCGNATでも使われる帯域であり、意図しないネットワークへの平文送信リスクがある |
| 接続側の全LAN接続でAPIキーを必須にする | 外部`speech.cpp`やLAN上のOpenAI互換サーバーでも空キーを拒否する | プライベートLAN上の認証なし単体サーバーへ接続できなくなる |
| ADR-008の外部合成音声はループバック限定のまま残す | `speech.cpp`だけLAN対応とし、VOICEVOX系・COEIROINKはループバックに留める | 同じHTTPクライアント基盤で追加コストがほぼゼロであり、2台PCでのVRChat利用需要が高い |

## 4. Consequences（影響）

- 同一LAN内に別PCがある利用者は、ADR-012に反するランタイム追加なしで音声認識、読み上げ、外部合成音声エンジン、翻訳を別PCへ逃がせる。
- クライアント側の通信方針、資格情報保管、警告表示が音声・翻訳・おしゃべりAIで一貫する。
- LAN上で平文HTTPを使うと同一ネットワークの監視者に通信内容が見えるため、設定画面で明確に警告し、暗号化が必要な構成向けにはHTTPS/WSSも引き続き使えるようにする。
- 標準のTLS検証はMozillaのルート証明書のみを信頼するため、自己署名証明書を使うLAN構成は別途の信頼機構がない限り通らない。
- リモートの読み上げストリームでは、サーバー断の検知をローカルのリッスン表監視ではなくHTTPのタイムアウトに委ねる。
- 既存のループバック設定は移行操作なしでそのまま動く。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| URL方針 | ループバック、RFC 1918、リンクローカル、IPv6 ULA、`.local`、ベースパス、HTTPS/WSSが通り、公開アドレスおよび`100.64.0.0/10`の平文HTTPが拒否される | `native/tts`、`native/transcription`、`native/net-transport`、`native/core`の単体テスト |
| リモート生存監視 | ループバック以外の読み上げ要求でローカルTCPリッスン表参照や20 ms間隔の外部プローブが動かない | `native/tts`の単体テスト |
| 任意の認証と秘密情報 | キー設定時はBearerヘッダーを送り、未設定時は送らず、OS資格情報ストアに保管して`config.json`とログへ出さず、URL変更時に保護される | `native/tts`、`native/transcription`、`native/translation`、`native/core`のテスト |
| 平文LAN警告 | ループバック以外の平文HTTP URLを設定すると暗号化なしの警告が表示され、起動時の勝手な通信が発生しない | `native/ui`と`native/app`のCPUIテスト |
| 実機LANでの遅延実測 | 有線LANとWi-FiでのTTS初回遅延、リアルタイムASR遅延、VRCT-Serverとのプロンプト互換性は実機2台でまだ測っていない | リモート推論を主要機能として案内する前に別の実機検証で確認する |

## 6. Revisit triggers（見直す条件）

- デスクトップアプリのサーバーモードでは賄えないヘッドレスLinuxやDocker常駐の需要が明確になり、専用サーバーバイナリが正当化されるとき。
- 公開CA証明書なしで暗号化LAN通信を必須にしたい需要が高まり、CA指定やTOFUピン留めが必要になったとき。
- 実機LAN計測でクライアント側プリウォームが複数クライアント競合や遅延悪化を招くと分かり、専用設定が必要になったとき。
- 上流の`speech.cpp`に認証機能や複数モデル統合が標準搭載され、単体運用が大きく簡単になったとき。

## 7. 未決のこと

- ADRの一部改訂のメタデータ表記：ADR-001とADR-008を部分改訂の注記付きで`validity: implementation_changed`のまま残すか、`validity: replaced`と`superseded_by: ADR-030`へ変えるか（このADRを入れるPRで決める）。
- Linuxのメインスイッチでバッチ音声認識（`Custom_Whisper`）も選べるようにするか（必要が出たら別Issueで決める）。
- 第2段階のASTAROTサーバーモードの具体的なエンドポイント、機能発見形式、ヘッドレスCLIオプション（第2段階の着手時に決める）。
