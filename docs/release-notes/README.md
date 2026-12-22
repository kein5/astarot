# Release notes format

[日本語版](#リリースノートの書式日本語版)

The notes that become the body of a GitHub release go in `docs/release-notes/<version>.md`, one file per version. Notes are written in this format from 0.5.0. Notes up to 0.4.0 are not reworked into this format. From 0.7.0 the notes are in English only, with no Japanese version, because the Japanese version made them too long (decision of 2026-11-29). The notes up to 0.6.0 keep the Japanese version after their English version as it is, and it is not updated. The body of a beta's prerelease, which is not kept in this folder, is written in the same format and in English only too (decision of 2026-12-23). [The body of a beta](#the-body-of-a-beta) lists what differs.

`CHANGELOG.md` is the record that lists every change from the commits (`tools/changelog.py`), and it is in English only, with no Japanese version. The release notes are text for deciding whether to update, and they are written by hand. When the two disagree, fix `CHANGELOG.md` first, then the notes.

## Overall shape

Put the parts in this order under the title `# ASTAROT X.Y.Z`:

1. Opening paragraph
2. Changes that matter to users (one heading per item)
3. `## 🔧 Internal changes` (only one, at the end)

Apart from the title, make every heading `##` and keep them flat. Do not add a parent heading called "Changes that matter to users". Do not add a Japanese version or a link to one.

```markdown
# ASTAROT 0.7.0

In ASTAROT 0.7.0, (the biggest change). (What users can do with it.)

## 🎙️ (Short title)

(Paragraph)

## ⚠️ When you update

(Paragraphs, and a list if needed)

## 🔧 Internal changes

- (Item) (#123)
```

## Opening paragraph

Put it at the top of the notes, without a heading. In 2 to 4 sentences, briefly tell readers the biggest change in that version. If there is a privacy or security fix, mention it in the opening paragraph too and point to its section.

## Changes that matter to users

Write about new features, usability improvements, bug fixes, changes in compatibility and what users do when they update.

- Make one heading per item. A heading has the form "one emoji + a short title" (for example `## 🔄 Update in the app`). Put the emoji only at the start of the heading, and do not use emoji in the body.
- Write the body in paragraphs. Use a list only for things that are easier to read as a list, such as steps, options and conditions.
- Write in plain words, following "User-facing text" in `docs/writing/english-guideline.md`. Mention the names of the internal implementation (crates, libraries, endpoints and so on) only when they affect what users do.
- Quote UI text as `locales/en.yml` writes it. Write a settings location in the form "Settings" → "page" → "item".
- When an internal change shows up in a way users can see (for example, data goes to a different place), write the visible part here.
- Put what users do when they update from the previous stable release, and what is no longer compatible, under `## ⚠️ When you update`. Put limitations, and what could not be checked before publishing, under `## 🐞 Known issues`. Place both after the other items and before the internal changes. If there is nothing to write, leave out the whole section.

## Internal changes

Collect replaced implementations, dependency updates, development infrastructure and work on licenses and documentation under the last heading, `## 🔧 Internal changes`.

- Use a list, with each item as one short line.
- Technical terms are fine as they are.
- End each item with the pull request number (for example `(#341)`). It is the number of the pull request that brought in the change, not the issue number.
- At the end of the section, put a link to this version's section of `CHANGELOG.md`.
- End the notes, of a beta too, with the line `Which release files are submitted for code signing, and who approves each signing, is in the [Code signing policy](https://kein5.github.io/astarot/en/guide/code-signing).`

## The body of a beta

A beta's body has the same parts, headings and order as the notes of a stable release. Use `## ⚠️ When you update` and `## 🐞 Known issues` for the two sections they name. Do not give them other headings such as "Known limitations" or "Not in this version yet". Only these points differ:

- The notes cover the changes since the previous release tag: the previous beta, or the previous stable release for the first beta.
- A paragraph after the opening paragraph says that bugs may remain, how to get the beta and where to report bugs.
- `## ⚠️ When you update` covers updating from the previous beta and from the stable release.
- "🔧 Internal changes" has no link to `CHANGELOG.md`, which lists stable releases only. Say so there, and link to the page that compares the beta with the previous release tag.
- The scaffold is not made for a beta, and the text is not committed to this folder.

The bodies of the betas up to 0.10.0-beta.2 were published before this rule and stay as they are.

## Starting from the scaffold

Running `python tools/changelog.py scaffold-notes` (`mise run changelog:notes`) creates a scaffold of the release notes for the version in `package.json` at `docs/release-notes/<version>.md`. Pass a different version with `--version`. The scaffold is in English only and has the sections in the order of this format; the opening paragraph and the changes that matter to users are left blank. "⚠️ When you update" and "🐞 Known issues" have empty placeholders. If there is nothing to write, delete the whole section.

Under "🔧 Internal changes", the scaffold lists the pull requests merged after the previous stable release's tag, with their numbers. It reads the same commits as `python tools/changelog.py print`, and its categories are the same as in `CHANGELOG.md`. Each pull request goes into one of three groups, following the category of its most user-facing commit: changes that alter compatibility, user-facing changes and internal-only changes. Rewrite the pull requests that matter to users as a heading and a paragraph and move them to the sections above, and rewrite the rest as one short line each. A commit that came in without a pull request carries its short hash in place of a pull request number.

At the end are a link to this version's section of `CHANGELOG.md` and the line for the Code signing policy. If the section has not been written yet, the link uses the date the scaffold was made, so check the date after `write`. If a file with the same name already exists, the tool stops without overwriting it, to protect what was written by hand. No scaffold is made for a beta.

## Things to watch when writing

- The notes cover the pull requests merged from the previous stable release's tag up to the commit being released. Check that nothing is missing against the output of `python tools/changelog.py print` and the list of pull requests in `git log --merges`. Do not add `--first-parent`: `main` comes into `release/X.Y` as one merge, and the pull requests inside it would not be listed.
- Do not write people's names, who was in charge, or the PC environment used for development.
- Do not refer to the reader's PC from the developer's side, as in "this PC".
- Give measured values together with their conditions.
- Keep the emoji at the start of headings as part of this format, even where a writing rule says not to use emoji.

## How this relates to the release draft

The body of the draft that "Release: verified draft" creates is the skeleton from `tools/changelog.py` (Highlights, Breaking Changes, Upgrade Notes, Known Issues and the list of changes), with the English part of the release draft checklist in a comment. Before publishing, replace the body with the whole notes file in this format. The steps are in [CONTRIBUTING.md](../../CONTRIBUTING.md#changelog-and-releases) and [ASTAROT release candidates and release drafts](../internals/release-candidates.md).

---

# リリースノートの書式（日本語版）

GitHub のリリースの本文にするノートを、バージョンごとに `docs/release-notes/<バージョン>.md` に置きます。0.5.0 からこの書式で書きます。0.4.0 までのノートは、この書式に組み替えません。0.7.0 からのノートは英語だけで書き、日本語版を載せません。日本語版を載せるとノートが長くなりすぎるためです（2026-11-29 の決定）。0.6.0 までのノートは、英語版のあとの日本語版をそのまま残し、更新しません。このフォルダーに置かないベータ版のプレリリースの本文も、同じ書式で、英語だけで書きます（2026-12-23の決定）。違うところは[ベータ版の本文](#ベータ版の本文)にまとめています。

`CHANGELOG.md` は、コミットからすべての変更を並べる記録です（`tools/changelog.py`）。これも英語だけで、日本語版はありません。リリースノートは、更新するかどうかを決めるための文章で、手で書きます。両方が食い違ったときは、`CHANGELOG.md` を先に直してから、ノートを直します。

## 全体の形

題 `# ASTAROT X.Y.Z` の下に、次の順に並べます。

1. 序文
2. 利用者に関係のある変更（項目ごとに1つの見出し）
3. `## 🔧 Internal changes`（最後に1つだけ）

題のほかは、見出しをどれも `##` にして、平らに並べます。「利用者に関係のある変更」という大見出しは置きません。日本語版も、日本語版へのリンクも置きません。

```markdown
# ASTAROT 0.7.0

In ASTAROT 0.7.0, (the biggest change). (What users can do with it.)

## 🎙️ (Short title)

(Paragraph)

## ⚠️ When you update

(Paragraphs, and a list if needed)

## 🔧 Internal changes

- (Item) (#123)
```

## 序文

ノートの先頭に、見出しを付けずに置きます。そのバージョンでいちばん大きな変更を、2〜4文で短く伝えます。プライバシーやセキュリティの修正があれば、序文でも触れて、その節へ案内します。

## 利用者に関係のある変更

新しい機能、使い勝手の改善、不具合の修正、互換性の変化、更新するときに利用者がすることを書きます。

- 項目ごとに見出しを1つ作ります。見出しは「絵文字1つ＋短い題」の形にします（例：`## 🔄 Update in the app`）。絵文字は見出しの先頭にだけ置き、本文には使いません。
- 本文は段落で書きます。手順、選択肢、条件のように並べると読みやすいものだけを箇条書きにします。
- `docs/writing/english-guideline.md` の「User-facing text」に従い、平易な言葉で書きます。内部の実装の名前（クレート、ライブラリ、エンドポイントなど）は、利用者がすることに関わるときだけ書きます。
- 画面の文言は、`locales/en.yml` の表記のまま引きます。設定の場所は "Settings" → "page" → "item" の形で書きます。
- 内部の変更が利用者に見える形で現れるとき（データの送り先が変わるなど）は、見える部分をこちらに書きます。
- 前の正式版から更新するときにすることと、互換性がなくなった点は、`## ⚠️ When you update` にまとめます。制限と、公開する前に確かめられなかったことは、`## 🐞 Known issues` にまとめます。どちらも、ほかの項目のあと、内部の変更の前に置きます。書くことがなければ節ごと省きます。

## 内部の変更

実装の置き換え、依存の更新、開発の基盤、ライセンスやドキュメントの整備を、最後の `## 🔧 Internal changes` にまとめます。

- 箇条書きで、1項目を短い1行にします。
- 専門用語のままで構いません。
- 各項目の末尾に PR の番号を付けます（例：`(#341)`）。Issue の番号ではなく、変更を入れた PR の番号です。
- 節の最後に、`CHANGELOG.md` のこの版の節へのリンクを置きます。
- ノートの最後は、ベータ版も含めて、`Which release files are submitted for code signing, and who approves each signing, is in the [Code signing policy](https://kein5.github.io/astarot/en/guide/code-signing).` の1行で終えます。

## ベータ版の本文

ベータ版の本文も、節、見出し、並べる順は正式版のノートと同じです。更新するときのことと既知の問題には、見出し `## ⚠️ When you update` と `## 🐞 Known issues` を使います。"Known limitations" や "Not in this version yet" のような別の見出しにはしません。違うのは次の点だけです。

- 対象は、前のリリースのタグからあとの変更です。前のベータ版があればそのタグ、最初のベータ版なら前の正式版のタグから数えます。
- 序文の次の段落に、不具合が残っている可能性があること、入手のしかた、不具合の報告先を書きます。
- `## ⚠️ When you update` には、前のベータ版からの更新と、正式版からの更新の両方を書きます。
- `CHANGELOG.md` は正式版だけを載せるので、「🔧 Internal changes」にはこの版の節へのリンクを置きません。載っていないことを書き、前のリリースのタグと比べるページへリンクします。
- ベータ版の雛形はなく、本文はこのフォルダーにコミットしません。

0.10.0-beta.2までのベータ版の本文は、この決まりの前に公開したものなので、そのまま残します。

## 雛形から書き始める

`python tools/changelog.py scaffold-notes`（`mise run changelog:notes`）を実行すると、`package.json`の版のリリースノートの雛形が`docs/release-notes/<バージョン>.md`にできます。別の版は`--version`で指定します。雛形は英語だけで、この書式の順に節を置いたものです。序文と利用者に関係のある変更は空欄です。「⚠️ When you update」と「🐞 Known issues」には空の置き場所があります。書くことがなければ節ごと消します。

「🔧 Internal changes」には前の正式版のタグのあとにマージしたPRを番号付きで並べます。もとにするコミットは`python tools/changelog.py print`と同じで、分類も`CHANGELOG.md`と同じです。各PRは含むコミットのうち最も利用者に近いものの分類に従って、互換性が変わるもの、利用者に関係のあるもの、内部だけのものの3つに分かれます。利用者に関係のあるPRは見出しと段落に書き直して上の節へ移し、残りは短い1行に書き直します。PRを通らずに入ったコミットには、PRの番号の代わりに短いハッシュが付きます。

末尾には`CHANGELOG.md`のこの版の節へのリンクと、Code signing policyの1行があります。節をまだ書いていないときは雛形を作った日の日付でリンクを作るので、`write`のあとで日付を確かめます。同じ名前のファイルがすでにあるときは、手で書いた内容を守るために上書きせずに止まります。ベータ版の雛形は作りません。

## 書くときの注意

- 対象は、前の正式版のタグから、リリースするコミットまでにマージした PR です。漏れがないかは、`python tools/changelog.py print` の結果と、`git log --merges` の PR の一覧で確かめます。`--first-parent` は付けません。`main` は1つのマージで `release/X.Y` に入るので、付けると、その中の PR が一覧に出ません。
- 人の名前、担当、開発に使った PC の環境は書きません。
- 読み手の PC を「この PC」のように開発者の側から指す言い方はしません。
- 計測した値は、条件とあわせて書きます。
- 文章の決まりが絵文字を使わないとしていても、見出しの先頭の絵文字はこの書式の一部として残します。

## リリースの下書きとの関係

「Release: verified draft」が作る下書きの本文は、`tools/changelog.py` の骨組み（Highlights、Breaking Changes、Upgrade Notes、Known Issues と変更の一覧）です。コメントの中に、リリースの下書きの確認事項の英語の部分も入ります。公開する前に、本文をこの書式のノートのファイル全体に差し替えます。手順は [CONTRIBUTING.md](../../CONTRIBUTING.md#変更履歴とリリース) と [配布候補とリリース下書き](../internals/release-candidates.md) にあります。
