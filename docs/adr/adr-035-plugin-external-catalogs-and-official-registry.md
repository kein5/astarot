---
date: 2026-12-27
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-27
evidence:
  - docs/adr/adr-035-plugin-external-catalogs-and-official-registry.md
  - docs/adr/adr-023-final-text-plugins.md
  - docs/spec/external-interfaces.md
  - docs/spec/contracts.md
  - docs/internals/model-downloads.md
  - native/core/src/plugin/registry.rs
  - native/ops/src/downloads/manager.rs
  - native/app/src/update.rs
---
# ADR-035: Support consent-gated external plugin catalogs and a signed static official plugin registry with revocation handling

[日本語版](#adr-035-同意付きの外部プラグインカタログと失効処理を備えた署名付き静的公式プラグインレジストリを導入する日本語版)

Decision owners: the repository maintainers
Related: [ADR-023](adr-023-final-text-plugins.md) (final text plugins and revised decision 1), [ADR-027](adr-027-remove-vr-ui-until-rebuilt.md) (desktop-only management and VR UI boundaries), [ADR-032](adr-032-graph-text-execution-and-plugin-placement.md) (graph text execution and plugin placement), [Final text plugins](../spec/external-interfaces.md#final-text-plugins), [Contracts](../spec/contracts.md), [Model downloads](../internals/model-downloads.md)
Status: Accepted. Decided by the maintainers on 2026-12-27 for the 0.11.0 desktop app (Windows and Linux, Rust core and CPUI native UI).

This ADR applies to the desktop app on Windows and Linux with the Rust core and CPUI native UI, and to the project's public static plugin registry repository (`kein5/astarot-plugin-registry`).

## 1. Context

ADR-023, Decision, item 1 established that ASTAROT runs programs registered from a local folder, bundles only one example, offers no plugins for download and does not search for any. While local installation preserves a strict boundary, it prevents users from discovering official plugins or community catalogs inside Settings, checking for updates safely, or learning quickly when a published plugin copy is compromised.

Introducing plugin downloads and an official listing crosses three boundaries that existed in December 2026:

1. **Network acquisition versus consent**: downloading plugin packages over the network must keep the same strict consent boundary as model downloads so that no package byte is ever fetched without explicit user consent after displaying license, size, SHA-256 and declared capabilities.
2. **Unsandboxed execution (ADR-023, Decision, item 3)**: ASTAROT does not yet isolate plugin processes in an OS sandbox on Windows and Linux. Showing plugins inside the app creates a risk that users mistake listing for a safety guarantee unless warnings, review limits and revocation controls are explicit.
3. **Sustainable solo maintenance**: an always-on API registry with accounts, package hosting and ratings cannot be operated sustainably by a solo maintainer and introduces attack surfaces such as popularity ranking manipulation.

## 2. Decision

1. **Share one archive package format and validator across offline import, external catalogs and the official registry.**
   - Offline archive import (stage 6a), user-added external catalogs (stage 6b) and the official registry (stage 6c) share the `.astarot-plugin` package format and the core's memory-bounded validation rules (uncompressed size limit, entry count limit, traversal and symlink refusal, manifest validation and full-file SHA-256 verification).
   - Catalog metadata and downloaded archives are validated in two stages: archive size and SHA-256 must match the catalog entry, and the manifest inside the archive must match the exact metadata (plugin ID, version, license, platform, executable digest, declared nodes, bundled files and capabilities) shown when the user gave consent. Any mismatch aborts installation and discards staged data without altering existing installs.

2. **Enforce explicit, snapshot-bound consent in the core before fetching any package byte.**
   - Reading catalog metadata or checking for updates is separate from downloading a package and never fetches a plugin archive. Opening Settings or saving a catalog URL performs no network request on its own.
   - Before any package download or update begins, the desktop UI shows the source type and review status, catalog host and package download host, plugin ID, version (and version transition on updates), license and license restrictions, exact archive and unpacked sizes, SHA-256 digests and declared nodes and capabilities.
   - The core binds each consent request to a canonical digest of the offer displayed to the user, requires explicit boolean consent plus acknowledgement of the existing four plugin risk items, any license restrictions and (for external catalogs) unreviewed-source risk, and refuses requests whose offer snapshot changed or whose target is revoked or yanked.
   - Updating an installed plugin always requires fresh consent before downloading and replacing the copy. Installing or updating never enables or wires workflow nodes automatically.
   - Catalog management, browsing, consent, downloading and updating stay strictly desktop-only (ADR-027) and are never exposed in VR UI or CLI.

3. **Allow user-added external catalogs (stage 6b) over HTTPS with SSRF blocking and explicit dual-host disclosure.**
   - External catalogs use static HTTPS URLs (port 443, no user info, no fragments, no control characters) explicitly added and refreshed by the user. ASTAROT ships no built-in third-party catalog URL.
   - Every connection and redirect resolves and checks destination IP addresses before connecting and refuses loopback, RFC 1918 private networks, IPv6 unique local addresses, link-local addresses, CGNAT, documentation/multicast/unspecified ranges and `.local` names.
   - External catalog entries may reference a package URL on a host different from the catalog host (for example, static JSON pointing to GitHub Releases) provided both URLs satisfy HTTPS and SSRF rules. The consent screen must display both the catalog origin host and the package download host prominently.
   - Network requests send no user credentials, cookies, settings, conversation text or list of installed plugins.

4. **Operate the official registry (stage 6c) as a public static Git repository with dedicated minisign signing and no always-on API server.**
   - The official registry lives in a dedicated public Git repository (`kein5/astarot-plugin-registry`) where updates enter through pull requests and CI generates static signed metadata (`index.json`, `revocations.json` and their `.minisig` signatures) for static hosting. No always-on API server, user account system, popularity ranking, star rating or safety badge is operated.
   - A dedicated minisign key pair is created solely for the plugin registry, separate from the app updater signing key. Only the public key is bundled with ASTAROT. The private key is stored only in the registry repository's protected GitHub Secrets and offline backup, and is never written to code, logs, issues, pull requests or reports.
   - Signed metadata carries a monotonic sequence number (`seq`) and an expiry timestamp (`expires_at`), refreshed on a scheduled weekly re-sign. The app persists the highest verified sequence number and rejects rollbacks; expired metadata fails closed for new downloads while keeping already-installed plugins usable offline with a warning.
   - Published plugin versions are immutable: CI enforces append-only rules forbidding edits or deletions of published versions. External developers host their own release archives on allowed HTTPS hosts while the registry pins archive SHA-256 and exact byte size; only official plugins are hosted on official repository Releases.

5. **Keep plugins unsandboxed in 0.11.0 with clear review limits, curated launch scope and a 14-day waiting gate.**
   - ADR-023, Decision, item 3 remains in force for 0.11.0: plugins run unsandboxed with user permissions, and OS process isolation continues on a separate track. Both external catalogs and the official registry explicitly state that listing is not a safety guarantee.
   - Official registry review is restricted to official plugins and open-source plugins with public source code, a clear license and reproducible build steps (no closed-source binaries), with a target pace of two to four reviews per month and no SLA.
   - At the 0.11.0 launch, the official registry opens as a curated set of official plugins only, with external third-party submissions closed until signing, update notification and revocation operations are proven in practice.
   - CI enforces a 14-day waiting period after upstream release publication for third-party new registrations and normal version updates. Official plugins and maintainer-verified urgent security fixes are explicit, audited exceptions.

6. **Make update notifications and revocation checks opt-in, and enforce automatic permission invalidation on emergency revocation.**
   - Startup checks against the official signed metadata follow the app's opt-in update check preference (off performs no startup network request). Startup checks fetch only signed metadata and never download or modify plugin binaries automatically.
   - The signed revocation list supports three severities:
     - `deprecated`: advisory notice only; installed copies continue running and new downloads remain allowed with a notice.
     - `yanked`: blocks new downloads and shows a warning on installed copies while letting them keep running until updated or removed.
     - `revoked` (emergency revocation): blocks new downloads, automatically invalidates the local permission for the matching SHA-256, terminates any running plugin processes for that copy, turns off all workflow nodes referencing it and displays a warning banner with a manual removal action. The app does not silently delete the plugin's files on disk so users can inspect or back up data before removal.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Delay stages 6b and 6c until OS sandboxing is ready on both Windows and Linux | Build AppContainer and bubblewrap/Landlock isolation before enabling any plugin catalog or official registry | OS sandboxing on both platforms is a separate multi-milestone track. Delaying 6b/6c blocks safe update notifications and emergency revocation for 0.11.0; explicit non-warranty warnings, curated official-only launch and enforced consent manage the interim risk |
| Restrict stage 6b package downloads to the exact same host as the catalog JSON | Refuse external catalog entries whose package URL uses a different host | Static catalogs commonly live on a documentation host or GitHub Pages while archives live on GitHub Releases. HTTPS + SSRF blocking + explicit disclosure of both hosts supports that pattern safely |
| Operate a Comfy Registry-style always-on web API server and mirror all third-party packages | Run a dedicated backend with accounts, search API, ratings and package storage | Unsustainable for a solo maintainer, adds 24/7 operational and redistribution license burdens, and exposes rankings/accounts to abuse |
| Reuse the app updater minisign key for the plugin registry | Sign `index.json` and `revocations.json` with the existing app release key | Compromising or rotating the registry signing workflow would affect trust in application binary updates |
| Keep revocation checks manual-only or auto-delete files on `revoked` | Never check at startup, or silently erase revoked plugin directories | Manual-only delays emergency revocation awareness; silent file deletion risks destroying user-inspected artifacts or evidence. Opt-in startup metadata checks plus automatic permission revocation and process stop without silent deletion balance safety and user control |
| Allow third-party submissions immediately at 0.11.0 launch without a 14-day gate | Open public PR submissions on day one with immediate publishing | Exposes the initial launch to supply-chain attacks and unverified operational load before signing, notification and revocation flows are validated on official plugins |

## 4. Consequences

- Users can install and update plugins from external catalogs or the official curated registry through a consistent, consent-enforced desktop flow with verified SHA-256 integrity.
- Emergency revocation can stop a compromised plugin across opted-in installations within minutes of updating `revocations.json` without deleting files silently.
- Solo maintenance cost stays low because Git, GitHub Actions and static hosting handle validation, append-only enforcement, 14-day waiting checks and weekly re-signing with no API server to babysit.
- Because plugins remain unsandboxed in 0.11.0, official listing cannot be represented as a safety guarantee, and closed-source plugins remain outside the official registry (they use offline stage 6a or user-managed stage 6b catalogs instead).
- External URL hosting means a third-party author deleting a release produces a download error rather than a silent replacement; weekly automated link and SHA-256 health checks surface broken links.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Zero consentless downloads | No code path fetches a plugin archive on startup, page open, URL save, metadata refresh, workflow import, partial checkbox state, offer mismatch or revoked/yanked status | Core and UI automated tests with fake HTTPS server verifying request counts and refusal codes |
| Dual-host and SSRF safety | Stage 6b rejects HTTP, non-443 ports, credentials, fragments, loopback, RFC 1918, ULA, link-local, `.local` and redirects to private IPs; consent displays both catalog and package hosts | Unit and integration tests covering URL validation, DNS/IP filtering and redirect chains |
| Two-stage archive integrity | Tampered archive digest, gzip/tar bomb, path traversal, symlink or mismatch between catalog metadata and embedded `plugin.json` is rejected and leaves existing installs intact | Core tests using forged catalog responses and `.astarot-plugin` archives |
| Signed registry and anti-replay | Valid minisign signatures verify against the bundled registry public key; wrong key, tampered bytes, lower `seq` rollback and expired `expires_at` are rejected | Unit tests with test minisign keypairs and `minisign-verify` |
| Emergency revocation | Receiving `revoked` invalidates local permission, stops active processes, turns off workflow nodes, shows banner and delete action, and preserves files on disk | Core and UI tests simulating signed `revocations.json` delivery |
| Registry CI gates | Append-only check blocks edits/deletes of published versions; 14-day check blocks early third-party releases while honoring official and security-fix exceptions; closed-submission check holds during 0.11.0 launch | Automated Python test suite and GitHub Actions workflow in `kein5/astarot-plugin-registry` |

## 6. Revisit triggers

- OS-level sandboxing for plugin child processes becomes practical on both Windows and Linux (allows tightening ADR-023, Decision, item 3).
- Operational experience after 0.11.0 justifies opening third-party OSS submissions to `kein5/astarot-plugin-registry` under the documented review policy.
- Registry signing key rotation or multi-maintainer threshold signing becomes necessary.
- Frequent third-party link rot makes an official mirror for redistributable OSS packages worth its redistribution and bandwidth cost.

## 7. Open questions

- When to open third-party OSS pull request submissions in `kein5/astarot-plugin-registry` after the 0.11.0 curated official launch. To be decided by the maintainers after operating the curated official registry in 0.11.0.
- Which OS isolation mechanism to adopt for Windows and Linux plugin processes. Tracked separately as the OS sandboxing track under ADR-023's revisit triggers.

---

# ADR-035: 同意付きの外部プラグインカタログと失効処理を備えた署名付き静的公式プラグインレジストリを導入する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-023](adr-023-final-text-plugins.md)（確定文のプラグインと決定1の改訂）、[ADR-027](adr-027-remove-vr-ui-until-rebuilt.md)（デスクトップ専用の管理と VR UI の境界）、[ADR-032](adr-032-graph-text-execution-and-plugin-placement.md)（テキストのグラフ実行とプラグイン配置）、[確定文のプラグイン](../spec/external-interfaces.md#確定文のプラグイン)、[契約](../spec/contracts.md)、[モデルダウンロード](../internals/model-downloads.md)
Status: 採用。0.11.0 のデスクトップアプリ（Windows と Linux、Rust の中核と CPUI ネイティブ UI）向けに、2026-12-27 に保守担当者が決定した。

この ADR は、Rust の中核と CPUI ネイティブ UI を持つ Windows と Linux のデスクトップアプリ、およびプロジェクトの公開静的プラグインレジストリ用リポジトリ（`kein5/astarot-plugin-registry`）に当てはまる。

## 1. Context（背景）

ADR-023 の決定 1 では、ASTAROT はローカルのフォルダーから登録したプログラムを動かし、見本を 1 つだけ同梱し、ダウンロードを用意せず探しもしないと定めていた。ローカル導入だけでは境界を固く保てる一方、利用者が設定画面から公式プラグインや外部カタログを見つけたり、安全に更新を確認したり、公開済みコピーの侵害をすぐ知ったりできない。

プラグインのダウンロードと公式一覧を導入すると、2026年12月時点の 3 つの境界を越える。

1. **ネットワーク取得と同意の境界**: ネットワーク経由のプラグイン取得でも、ライセンス・サイズ・SHA-256・宣言された能力を示して明示の同意を得る前に本体を 1 バイトも取得しないという、モデルダウンロードと同等の厳格な同意境界を保つ必要がある。
2. **未隔離の実行（ADR-023 の決定 3）**: ASTAROT は Windows と Linux の双方でプラグインの子プロセスを OS サンドボックスへ隔離する仕組みをまだ持たない。アプリ内に一覧を並べると、利用者が「公式が安全を保証した」と誤認するおそれがあるため、警告・審査の限界・失効制御を明示する必要がある。
3. **1 人保守で回る運用**: 常時稼働の API サーバー、アカウント基盤、パッケージ保管、人気ランキングを備えたレジストリは 1 人の保守担当者では維持できず、ランキング操作などの攻撃面も増える。

## 2. Decision（決定）

1. **オフライン導入・外部カタログ・公式レジストリで 1 つのアーカイブ形式と検証器を共有する。**
   - オフラインの単一アーカイブ導入（段階6a）、利用者が追加する外部カタログ（段階6b）、公式レジストリ（段階6c）は、`.astarot-plugin` パッケージ形式と中核のメモリ境界付き検証器（展開サイズ上限・エントリ数上限・パストラバーサルとシンボリックリンクの拒否・マニフェスト検証・全ファイル SHA-256 照合）を共有する。
   - カタログのメタデータと取得したアーカイブは二段階で照合する。アーカイブ全体のサイズと SHA-256 がカタログ記載値と一致することに加え、内部の `plugin.json` が同意画面で提示した内容（プラグイン ID・版・ライセンス・対象環境・実行ファイルハッシュ・宣言ノード・付属ファイル・能力一覧）と完全に一致しなければならない。1 項目でも食い違えば導入を中止し、一時領域を破棄して既導入コピーを変えない。

2. **中核側でスナップショット固定の明示同意を強制し、同意前の本体取得経路をゼロにする。**
   - カタログのメタデータ取得や更新確認と、プラグイン本体の取得は別の操作・別の経路に分け、メタデータ確認ではアーカイブを 1 バイトも取得しない。設定画面を開く操作やカタログ URL の保存だけでは通信しない。
   - 初回取得・更新のいずれも、開始前にデスクトップ画面で配信元区分と審査区分、カタログ配信元ホストとダウンロード先ホスト、プラグイン ID、版（更新時は旧版から新版への変化）、ライセンスと制限事項、正確なアーカイブサイズと展開後サイズ、SHA-256、宣言ノードと能力一覧を提示する。
   - 中核は同意画面で提示した内容から算出した正規化ダイジェストへ同意要求を結び付け、明示的な真偽値の同意に加えて既存の 4 項目のリスク確認、ライセンス制限の確認、外部カタログ時の未審査リスク確認を求める。スナップショットが変わった要求や、失効・取り下げ済みの版への要求は通信せずに拒否する。
   - 既導入コピーの更新では、ダウンロード前と置き換え前に毎回あらためて同意を求める。導入や更新に成功しても、ワークフローのノードを自動で有効化したり配線したりはしない。
   - カタログ管理・閲覧・同意・ダウンロード・更新はすべてデスクトップ専用（ADR-027）とし、VR UI と CLI には出さない。

3. **外部カタログ（段階6b）は HTTPS・SSRF 遮断・両ホスト明示のもとで許可する。**
   - 外部カタログには、利用者が明示的に登録して読み込みを指示した静的 HTTPS URL（ポート 443 のみ、ユーザー情報・フラグメント・制御文字を拒否）だけを使う。ASTAROT にはサードパーティ製カタログの既定 URL を同梱しない。
   - 接続およびリダイレクトのたびに DNS 解決後の接続先 IP を検査し、ループバック、RFC 1918 プライベート IP、IPv6 ULA、リンクローカル、CGNAT、予約・マルチキャスト・未指定アドレス、`.local` 名を拒否する。
   - 外部カタログの項目がカタログとは別のホスト上のパッケージ URL を指す構成（例: 静的 JSON から GitHub Releases を指す構成）は、双方の URL が HTTPS と SSRF 遮断を満たす場合に許可し、同意画面にカタログ配信元ホストとダウンロード先ホストの両方を明示する。
   - 通信時には認証情報、Cookie、設定値、会話文、導入済みプラグイン一覧を一切送信しない。

4. **公式レジストリ（段階6c）は専用 minisign 署名付きの公開静的 Git リポジトリとして運用し、常時稼働 API サーバーは持たない。**
   - 公式レジストリは専用の公開 Git リポジトリ（`kein5/astarot-plugin-registry`）で PR ベース運用し、CI が静的メタデータ（`index.json`、`revocations.json` と各 `.minisig` 署名）を生成して静的配信する。常時稼働の API サーバー、アカウント基盤、人気順位、星評価、安全バッジは置かない。
   - アプリ本体の更新署名鍵とは独立した、プラグインレジストリ専用の minisign 鍵ペアを新設する。ASTAROT 本体には公開鍵だけを同梱する。秘密鍵は専用リポジトリの保護された GitHub Secrets とオフライン控えだけで管理し、コード・ログ・Issue・PR・報告書のどこにも書かない。
   - 署名付きメタデータには単調増加連番（`seq`）と有効期限（`expires_at`）を持たせ、定期 CI が週 1 回再署名して更新する。アプリは最後に検証した `seq` を保存してロールバックを拒否し、期限切れ時は新規ダウンロードをフェイルクローズで止めつつ、既導入プラグインはオフラインでも警告表示のうえ動作を続けられるようにする。
   - 公開済みの版は改変禁止とする。CI の追記専用ゲートで既存の版の変更と削除を拒否する。外部開発者のパッケージは許可ホスト上の外部リリース URL を参照してレジストリ側で SHA-256 とサイズをピン固定し、公式プラグインのみ公式リポジトリの Releases へ置く。

5. **0.11.0 は未隔離のまま進め、審査の限界・公式厳選での初期公開・14 日待機ルールを明記する。**
   - 0.11.0 では ADR-023 の決定 3 を維持し、プラグインは OS 隔離なしで利用者権限のまま動かす。OS 隔離は別トラックで継続検討する。外部カタログと公式レジストリの双方で、掲載は安全保証ではない旨を明示する。
   - 公式レジストリの審査対象は公式プラグインと、ソース公開・明確なライセンス・再現可能なビルド手順を備えたオープンソースプラグインに限る（クローズドソースのバイナリ単体提出は受け付けない）。審査目安は月 2〜4 件、SLA なしと明記する。
   - 0.11.0 の公開時は公式プラグイン数本だけの厳選レジストリとして立ち上げ、署名検証・更新通知・失効リストの運用実績を積むまで外部からの申請受付は開かない。
   - サードパーティの新規登録と通常版上げには公開から 14 日以上の待機期間を CI で求める。公式プラグインと保守担当者が確認した緊急セキュリティ修正に限って明示的な例外を認める。

6. **更新通知と失効リスト確認はオプトイン制御に従い、緊急失効時は許可を自動で無効化する。**
   - 起動時の公式メタデータ確認はアプリの更新確認と同じオプトイン設定に従い、オフのときは起動時に一切通信しない。オンのときも署名付きメタデータだけを取得し、プラグイン本体を自動取得したり置き換えたりしない。
   - 署名付き失効リストは次の 3 区分を持つ。
     - `deprecated`（非推奨）: 案内表示のみ。既導入コピーはそのまま動き、新規導入も注意付きで許可する。
     - `yanked`（新規導入停止）: 新規ダウンロードを拒否し、既導入コピーには警告を出しつつ更新または削除まで動作を続ける。
     - `revoked`（緊急失効）: 新規ダウンロードを拒否し、該当 SHA-256 のローカル許可を自動で無効化して実行中プロセスを止め、関連するワークフローノードをすべてオフにし、警告バナーと手動の削除ボタンを出す。調査や退避のため、ファイル自体は自動で消さない。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| Windows と Linux の OS 隔離完了まで段階6b・6c を延期する | AppContainer や bubblewrap/Landlock による隔離を先に実装する | 両 OS の隔離基盤は独立した大型トラックであり、0.11.0 で安全な更新通知と緊急失効を出せなくなる。強い非保証表示・公式厳選での開始・強制同意で当面の境界を保つ |
| 段階6b のダウンロード先をカタログと同一ホストに限る | カタログ JSON と別ホストのパッケージ URL をすべて拒否する | 静的 JSON を GitHub Pages 等に置きアーカイブを GitHub Releases に置く一般的な配布形が使えなくなる。HTTPS・SSRF 遮断・両ホスト明示で安全に扱える |
| Comfy Registry 型の常時稼働 API サーバーと公式ミラーを運用する | アカウント・検索 API・評価・全サードパーティのミラー保管を新設する | 1 人保守で維持できず、再配布ライセンス義務と帯域負担が重く、人気順位やアカウント自体が攻撃面になる |
| アプリ本体の更新用 minisign 鍵をプラグインレジストリへ共用する | 既存のリリース署名鍵で `index.json` と `revocations.json` も署名する | レジストリ側の鍵運用やローテーションの影響がアプリ本体の更新信頼へ波及する |
| 失効確認を手動のみにする、または `revoked` 時にファイルを自動削除する | 起動時確認を置かないか、失効検知時にコピーを黙って消す | 手動のみでは緊急失効の到達が遅れ、自動削除は利用者のデータ消失や原因調査不能を招く。オプトイン確認と許可無効化・プロセス停止・ファイル保持で安全と利用者制御を両立する |
| 0.11.0 公開と同時にサードパーティ申請と 14 日待機なしの即時公開を開く | 初日から外部 PR を受け入れ審査通過後すぐ公開する | 初期運用の実績前にサプライチェーン攻撃と審査負荷が集中するリスクが高い |

## 4. Consequences（影響）

- 利用者は外部カタログや厳選された公式レジストリから、SHA-256 検証と明示同意を備えた一貫したデスクトップ導線でプラグインを入手・更新できる。
- 緊急失効が発生しても、`revocations.json` の更新から数分以内にオプトイン済みの環境で該当コピーの許可を無効化して止められる一方、ファイルは黙って消さない。
- Git・GitHub Actions・静的配信だけで検証・追記専用・14 日待機・週次再署名を回せるため、常時稼働サーバーなしの低い運用負荷で維持できる。
- 0.11.0 では未隔離のままのため、公式掲載を安全保証としては示せず、クローズドソースのプラグインは公式レジストリの対象外（段階6a または段階6b を利用）となる。
- 外部 URL 参照方式のため作者がリリースを削除するとダウンロードエラーになるが、改ざんはハッシュ不一致で防げ、週次の自動リンク・ハッシュ監視でリンク切れを検知できる。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 同意なし取得ゼロ | 起動・画面表示・URL 保存・メタデータ更新・ワークフロー取込・チェック不足・スナップショット不一致・失効該当のいずれでもアーカイブを取得しない | 偽 HTTPS サーバーを使った中核と UI の自動試験で通信件数と拒否コードを検証 |
| 両ホスト表示と SSRF 遮断 | HTTP・非 443 ポート・認証情報・フラグメント・ループバック・RFC 1918・ULA・リンクローカル・`.local`・プライベート IP へのリダイレクトを拒否し、同意画面に両ホストを表示する | URL 検査・IP フィルタ・リダイレクト連鎖の単体・結合試験 |
| 二段階の完全性検証 | アーカイブハッシュ改ざん・ボム・パストラバーサル・シンボリックリンク・カタログと内部 `plugin.json` の不一致を拒否し、既存導入を壊さない | 偽装カタログ応答と `.astarot-plugin` アーカイブを用いた中核試験 |
| 署名検証とリプレイ防止 | 同梱公開鍵で minisign 署名を検証し、鍵違い・改ざん・低い `seq`・期限切れを拒否する | テスト用 minisign 鍵ペアと `minisign-verify` の単体試験 |
| 緊急失効 | `revoked` 受信時に許可無効化・実行中プロセス停止・ノードオフ・警告バナーと削除導線表示・ファイル保持が行われる | 署名付き `revocations.json` 配信を模擬した中核と UI の試験 |
| レジストリ CI ゲート | 追記専用チェック・14 日待機チェック（公式と緊急修正の例外を含む）・外部申請閉鎖チェックが期待どおり動作する | `kein5/astarot-plugin-registry` の自動テストと GitHub Actions ワークフロー |

## 6. Revisit triggers（見直す条件）

- Windows と Linux の双方で実用的なプラグイン向け OS 隔離基盤が整い、ADR-023 の決定 3 を厳しくできるようになったとき。
- 0.11.0 の公式厳選レジストリの運用実績を踏まえ、`kein5/astarot-plugin-registry` のサードパーティ OSS 申請受付を開く判断をするとき。
- レジストリ署名鍵のローテーションや複数保守担当者による署名体制が必要になったとき。
- 外部リリース URL のリンク切れが頻発し、再配布可能な OSS パッケージの公式ミラー保管が費用と義務に見合うと判断したとき。

## 7. 未決のこと

- 0.11.0 の公式厳選レジストリ公開後、いつサードパーティ OSS の PR 申請受付を開くか。0.11.0 での運用実績を確認したうえで保守担当者が決める。
- Windows と Linux のプラグイン実行にどの OS 隔離方式を採るか。ADR-023 の見直し条件に紐づく OS 隔離トラックで別途決定する。
