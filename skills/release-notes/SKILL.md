---
name: release-notes
description: Steps for writing, revising and checking ASTAROT's release notes (docs/release-notes/<version>.md for a stable release, the prerelease body for a beta). The notes are in English only (decision of 2026-11-29). Covers the pull requests in range, checking UI text and settings locations, wording for users (avoiding the developer's point of view), revising, and the prose check and updating the draft. Use when writing or revising notes for a stable release or a beta, preparing a beta's notes or checking the facts in notes. The version bump and publishing themselves are in the release skill. ASTAROTのリリースノート（正式版のdocs/release-notes/<版>.mdと、ベータ版のプレリリースの本文）を書き、推敲し、検査する手順。ノートは英語だけで書く（2026-11-29の決定）。範囲のPRの集め方、画面の文言と設定の場所の確かめ方、利用者向けの言い回し（開発者の視点の言葉を避ける）、推敲、文章の検査と下書きへの反映を扱う。リリースノートを書く、直す、ベータのノートを用意する、ノートの事実を確かめるときに使う。版上げや公開の手順そのものはreleaseスキル。
---

# Writing release notes

[日本語版](#リリースノートを書く日本語版)

Release notes are the text users read to decide whether to update, written by hand, whereas `CHANGELOG.md` (`tools/changelog.py`) lists every change from the commits; when the two disagree, fix `CHANGELOG.md` first, then the notes. [The release notes format](../../docs/release-notes/README.md) is the authoritative source for the format, and this skill covers only the steps for writing them. The steps for the version bump, the draft and publishing are in the [release skill](../release/SKILL.md). The notes are in English only, with no Japanese version, for stable releases and betas alike (decision of 2026-11-29). The notes up to 0.6.0 keep their Japanese versions as they are.

## 1. Decide the range

1. Decide which pull requests the notes cover. Under `release/X.Y` branches (ADR-020), earlier release tags live on their own `release/X.Y` branches rather than as ancestors of `main` or the next `release/X.Y` branch, so the previous tag is the highest earlier release tag by semantic version:
   - Stable release or patch: the pull requests merged from the previous stable release's tag up to the commit being released, excluding commits already cherry-picked into that previous release
   - Beta: the pull requests merged from the previous release tag by semantic version (the previous beta, or the previous stable release for the first beta) up to the commit being released, excluding commits already cherry-picked into it
2. Compare the range with `python tools/changelog.py print` (for both stable releases and betas) alongside `git log --first-parent --merges <previous tag>..<commit>`. `changelog.py` drops commits that already shipped in `<previous tag>` via `git cherry-pick -x` or patch-id, whereas raw `git log` still lists their `main` pull requests. For a stable release or patch, start `docs/release-notes/<version>.md` with `python tools/changelog.py scaffold-notes` (`mise run changelog:notes`), which lists the pull requests in range under `## 🔧 Internal changes` in three groups (compatibility-changing, user-facing and internal-only) without overwriting an existing file. When running `print` or `scaffold-notes` before `package.json` is bumped, pass `--version <version>` (otherwise both default to `package.json`'s current version and fail if its tag already exists).
3. Candidates and the draft are built from the tip of `release/X.Y` after the version bump pull request is merged. When you drafted the notes earlier, add any pull requests that merged beforehand (and, for a stable release or patch, update the `CHANGELOG.md` date anchor in `docs/release-notes/<version>.md` if `scaffold-notes` ran before `changelog.py write` and the section's date differs, landing that update on `release/X.Y` via pull request before building the candidates) before putting the notes in the draft.
4. Check where the notes go. For a stable release or patch, write `docs/release-notes/<version>.md` on `release/X.Y`, use it as the body of the GitHub release, and bring it back into `main` with `CHANGELOG.md` after publishing (the release skill). For a beta, write the notes neither in `docs/release-notes/` nor in `CHANGELOG.md`; they are only the body of the prerelease.

## 2. Gather the facts

Do not write from the pull request descriptions alone. What a description plans can differ from the code that was merged. Check the following for each pull request.

- Whether users can see the change. If they cannot, move it to "Internal changes".
- What users can now do, or what was fixed. For a fix, also note what happened before.
- UI text. For each key, note the wording in `locales/en.yml`. For an item that was renamed, also note its previous name from `locales/en.yml` at the previous version's tag.
- Settings locations. Check in `src-ui` which item on which page it is. Also check whether it is inside the "More settings" fold.
- Conditions and limits: the supported OS, only while another setting is on, and what has not been checked.
- Data sent and consent: what is sent to outside services and when, and what users are asked to confirm.

When there are many pull requests, you may hand the listing of facts to another agent. Even then, have it check UI text by the keys in `locales` and settings locations in `src-ui`.

Do not write about a feature that is not implemented as if it were. When only the parts went in and there is no screen yet (such as Talk AI in 0.7.0-beta.1 and 0.7.0-beta.2), write what went in and what cannot be used yet.

## 3. Put the notes together

The structure follows the authoritative format. Only the main points are listed here.

- Write the notes in English only, under the title `# ASTAROT <version>`. Do not add a Japanese version, a link to one or a divider (`---`) for one. A beta's notes are in English only too (decision of 2026-11-29, which replaces the bilingual beta notes of the decision of 2026-11-25).
- Write the opening paragraph without a heading, in 2 to 4 sentences, about the biggest change in the version. If there is a privacy or security fix, mention it in the opening paragraph too.
- For each change that matters to users, make a heading of "one emoji + a short title" and write the body in paragraphs. Use a list only when you list three or more things.
- Do not add a `## Breaking Changes` heading (unlike `CHANGELOG.md` and the initial draft skeleton). Describe user-visible changes under their item headings, put what is no longer compatible and what users must do when updating from the previous stable release under `## ⚠️ When you update`, and put limitations and what could not be checked before publishing (on real machines, with headsets and so on) under `## 🐞 Known issues`. Place both after the other items and before the internal changes, and leave out either section when there is nothing to write.
- Under `## 🔧 Internal changes`, make each item one short line and end it with the pull request numbers. Write the numbers as `(#1, #2)`, and combine consecutive numbers as in `#1121〜#1123`.
- At the end of the section, a stable release puts a link to this version's section of `CHANGELOG.md`. A beta puts a note that it is not in `CHANGELOG.md` and a link to the page that compares it with the previous version's tag. Both then end with the Code signing policy line that the format gives.

In a beta's notes, write these three things in the paragraph after the opening paragraph.

- That bugs may remain, because it is a beta
- How to get it (that it arrives through the in-app update from the previous beta, that it does not arrive on the stable channel and how to switch "Update channel")
- Where to report bugs (Issues)

## 4. Write for users

Readers have no knowledge of audio processing or programming. Follow "User-facing text" in `docs/writing/english-guideline.md`. In particular, keep to the following.

- Do not use words from the developer's point of view. Do not call the user's PC "this PC" or "the host"; write "your PC". Mention names such as crates, endpoints and sidecars only when they affect what users do.
- Name who acts. When you can write "ASTAROT saves" instead of "the settings are saved", write that.
- Quote UI text exactly as `locales/en.yml` has it. Write a settings location in the form "Settings" → "page" → "item", and include "More settings" when it is inside the fold.
- Be specific about what cannot be done, the data that is sent and consent.
- Give measured values with their conditions. Do not write that every PC gets the same result.
- Do not write people's names, who was in charge or the environment used for development. Do not write the maintainer's nickname either. Refer to a decision by its date, as in "by the decision of 2026-11-24".
- Write "not verified" or "expected" for what has not been checked. Do not make a statement more certain than it is.

## 5. Revise

1. Revise the notes with the English writing guideline and humanizer ([docs/agent-tools.md](../../docs/agent-tools.md)). When humanizer flags the emoji at the start of a heading, keep it, because it is part of the format.
2. Read the notes again against the facts you gathered in section 2: the same conditions, limits and UI names.
3. Keep each paragraph on one line, with one blank line between paragraphs. The prose check in section 6 checks the line breaks.

## 6. Check

1. Pass the prose check with `--user`. The check treats a file as release notes only when its path starts with `docs/release-notes/`: it then allows emoji in headings and also checks the form of line breaks (`tools/writing_gate/release_notes.mjs`).

   ```sh
   node tools/writing_gate/check.mjs --file docs/release-notes/<version>.md --user
   ```

   A beta's notes are not kept in the repository, so copy them into `docs/release-notes/` in the worktree for the check and delete them right after. Do not commit them.
2. Check that the text the notes quote in "" is in `locales/en.yml` exactly as written. Check names from before a change in `locales/en.yml` at the previous version's tag.
3. For a stable release, check the links with `python tools/dev.py check --scope links`. Some links to the comparison page and to the release cannot be opened until the release is published.

## 7. Put the notes into the draft

When the notes are ready, replace the body of the draft with the steps in section 4 of the release skill ("Before publishing").

```sh
gh api -X PATCH repos/{owner}/{repo}/releases/<id> -F body=@<notes file>
```

After replacing it, read the body again and check that the title and the numbers in the internal changes are in place, and that no Japanese version has come in with it. A maintainer checks the release before it is published.

---

# リリースノートを書く（日本語版）

リリースノートは利用者が更新するかどうかを決めるための手書きの文章で、コミットからすべての変更を並べる`CHANGELOG.md`（`tools/changelog.py`）とは役割を分けています。両方が食い違ったときは`CHANGELOG.md`を先に直してからノートを直します。書式の正本は[リリースノートの書式](../../docs/release-notes/README.md)で、このスキルには書く手順だけを書きます。版上げ、下書き、公開の手順は[releaseスキル](../release/SKILL.md)にあります。ノートは正式版もベータ版も英語だけで書き、日本語版を載せません（2026-11-29の決定）。0.6.0までのノートの日本語版はそのまま残します。

## 1. 範囲を決める

1. 対象のPRを決めます。`release/X.Y`ブランチ運用（ADR-020）では前のリリースタグが別の`release/X.Y`ブランチ上にあり、`main`や次の`release/X.Y`の祖先にならないため、前のタグはセマンティックバージョニング順で直前のリリースタグを取ります。
   - 正式版・パッチ版：前の正式版のタグからリリースするコミットまでにマージしたPR（その前の版へcherry-pick済みのコミットを除く）
   - ベータ版：セマンティックバージョニング順で直前のリリースタグ（前のベータ版、最初のベータなら前の正式版のタグ）からリリースするコミットまでにマージしたPR（直前の版へcherry-pick済みのコミットを除く）
2. 範囲の突き合わせには`git log --first-parent --merges <前のタグ>..<コミット>`とあわせて`python tools/changelog.py print`（正式版・ベータ版の両方で使える）を使います。素の`git log`には`<前のタグ>`へcherry-pick済みの`main`上のPRも残りますが、`changelog.py`は`git cherry-pick -x`の元SHAとpatch-idで除外します。正式版・パッチ版は`python tools/changelog.py scaffold-notes`（`mise run changelog:notes`）で`docs/release-notes/<版>.md`の雛形を作れます（既存ファイルは上書きせず、`## 🔧 Internal changes`の下に対象PRを互換性の変更・利用者向け・内部のみの3群に分けて並べます）。`package.json`の版上げ前に`print`や`scaffold-notes`を実行するときは`--version <版>`を付けます（省略すると現在の`package.json`の版が使われ、既存タグと重なって失敗します）。
3. 配布候補と下書きは、版上げPRをマージしたあとの`release/X.Y`の先頭コミットから作ります。ノートを先に書いていたときは、それまでに入ったPRを足してから下書きに入れます（正式版・パッチ版で`changelog.py write`より前に`scaffold-notes`を実行して見出しの日付とアンカーが食い違った場合は、`docs/release-notes/<版>.md`末尾の`CHANGELOG.md`リンクの日付アンカーを直して候補ビルド前に`release/X.Y`へPRで反映します）。
4. 置き場所を確かめます。正式版・パッチ版は`docs/release-notes/<版>.md`を`release/X.Y`で書いてGitHubのリリースの本文にし、公開後に`CHANGELOG.md`とあわせて`main`へPRで戻します（releaseスキル）。ベータ版は`docs/release-notes/`にも`CHANGELOG.md`にも書かず、プレリリースの本文だけにします。

## 2. 事実を集める

PRの本文だけを読んで書きません。PRの本文の予定と、マージしたコードが違うことがあります。PRごとに次を確かめます。

- 利用者に見える変更か。見えなければ「内部の変更」に回します。
- 何ができるようになったか、何が直ったか。直したものは前に何が起きていたかも控えます。
- 画面の文言。キーごとに`locales/en.yml`の表記を控えます。名前を変えた項目は前の版のタグの`locales/en.yml`で前の名前も控えます。
- 設定の場所。どのページのどの項目かを`src-ui`で確かめます。"More settings"の折りたたみの中にあるかも確かめます。
- 条件と制限。対応するOS、ほかの設定がオンのときだけ、確かめていないこと。
- 送るデータと同意。外のサービスへ何をいつ送るか、利用者に何を確かめるか。

PRが多いときは、事実の書き出しを別のエージェントに任せてもかまいません。そのときも、画面の文言は`locales`のキーで、設定の場所は`src-ui`で確かめさせます。

実装されていない機能を、実装したように書きません。部品だけが入って画面がないとき（0.7.0-beta.1と0.7.0-beta.2のおしゃべりAIなど）は、何が入って何がまだ使えないかを書きます。

## 3. 組み立てる

構成は書式の正本のとおりです。要点だけを挙げます。

- ノートは題`# ASTAROT <版>`の下に英語だけで書きます。日本語版も、日本語版へのリンクも、そのための区切り（`---`）も置きません。ベータ版のノートも英語だけです（2026-11-29の決定。ベータ版のノートを2か国語にした2026-11-25の決定を置き換えます）。
- 序文は見出しを付けずに2〜4文で、その版でいちばん大きな変更を書きます。プライバシーやセキュリティの修正があれば、序文でも触れます。
- 利用者に関係のある変更は、項目ごとに「絵文字1つ＋短い題」の見出しを作り、本文は段落で書きます。3つ以上を並べるときだけ箇条書きにします。
- `CHANGELOG.md`や自動生成の下書き骨組みと違い、`## Breaking Changes`という見出しは置きません。利用者に見える変更は各見出しで説明し、互換性がなくなる点と前の正式版から更新するときに利用者がすることは`## ⚠️ When you update`に、制限と公開の前に確かめられなかったこと（実機、ヘッドセットなど）は`## 🐞 Known issues`にまとめます。どちらもほかの項目のあと、内部の変更の前に置き、書くことがなければ節ごと省きます。
- `## 🔧 Internal changes`は1項目を短い1行にし、末尾にPRの番号を付けます。番号は`(#1, #2)`の形にし、続く番号は`#1121〜#1123`のようにまとめます。
- 節の最後に、正式版は`CHANGELOG.md`のこの版の節へのリンクを置きます。ベータ版は`CHANGELOG.md`に載せないことと、前の版のタグとの比較のページへのリンクを置きます。どちらも、そのあとを書式にあるCode signing policyの1行で終えます。

ベータ版のノートでは序文の次の段落に次の3つを書きます。

- ベータ版なので不具合が残っていることがあること
- 受け取り方（前のベータ版からはアプリの中の更新で届くこと、安定版のチャンネルでは届かないこと、「アップデートのチャンネル」の切り替え方）
- 不具合の知らせ先（Issues）

## 4. 利用者に向けて書く

読み手は音声処理やプログラムの知識を持っていない人です。`docs/writing/english-guideline.md`の「User-facing text」に従います。とくに次を守ります。

- 開発者の視点の言葉を使いません。利用者のPCを"this PC"や"the host"と書かず、"your PC"と書きます。クレート、エンドポイント、サイドカーなどの名前は、利用者がすることに関わるときだけ書きます。
- 動作の主を書きます。"the settings are saved"より"ASTAROT saves"と書けるときはそう書きます。
- 画面の文言は`locales/en.yml`の表記のまま引きます。設定の場所は"Settings" → "page" → "item"の形で、折りたたみの中なら"More settings"も入れます。
- できないこと、送るデータ、同意は具体的に書きます。
- 計測した値は条件と一緒に書きます。どのPCでも同じ結果になるとは書きません。
- 人の名前、担当、開発に使った環境を書きません。保守担当者の呼び名も書きません。決定は「2026-11-24の決定で」のように日付で示します。
- 確かめていないことは"not verified"や"expected"と書きます。言い切りを強めません。

## 5. 推敲する

1. 英語の文章ルールとhumanizer（[docs/agent-tools.md](../../docs/agent-tools.md)）で推敲します。humanizerが見出しの先頭の絵文字を指摘しても、書式の一部なので残します。
2. 2で集めた事実とノートを読み比べ、条件、制限、画面の名前が同じかを確かめます。
3. 段落は1行で、段落の間の空行は1つにします。6の文章の検査が改行を確かめます。

## 6. 検査する

1. 文章の検査を`--user`で通します。検査はパスが`docs/release-notes/`で始まるときだけリリースノートとして扱い、見出しの絵文字を許し、改行の形も確かめます（`tools/writing_gate/release_notes.mjs`）。

   ```sh
   node tools/writing_gate/check.mjs --file docs/release-notes/<版>.md --user
   ```

   ベータ版のノートはリポジトリに置かないので、作業ツリーの`docs/release-notes/`に一時的にコピーして検査し、すぐに消します。コミットはしません。
2. ノートで""で引いた文言が、`locales/en.yml`にそのままあるかを照らし合わせます。変える前の名前は前の版のタグの`locales/en.yml`で確かめます。
3. 正式版は`python tools/dev.py check --scope links`でリンクを確かめます。比較のページとリリースのリンクは、公開するまで開けないものがあります。

## 7. 下書きに入れる

ノートができたら、releaseスキルの「4. 公開の前」の手順で、下書きの本文を差し替えます。

```sh
gh api -X PATCH repos/{owner}/{repo}/releases/<id> -F body=@<ノートのファイル>
```

差し替えたあとで本文を読み直し、題と内部の変更の番号がそろっていて、日本語版が紛れ込んでいないかを確かめます。公開は保守担当者が確認してから行います。
