---
date: 2026-01-01
status: proposed
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-01-01
evidence:
  - docs/adr/TEMPLATE.md
---
# ADR-NNN: A title that states the decision in one sentence

[日本語版](#adr-nnn-決めたことを一文で書いた題名日本語版)

Decision owners: the repository maintainers
Related: links to issues, pull requests, related ADRs and documents

> **How to use this template** (delete this whole quote once you have made the ADR)
>
> - The file is `docs/adr/adr-NNN-<short English name>.md`. Use the number after the last one in the [index](README.md). Make the number in the heading match.
> - Set `date` and `implementation_checked` in the front matter to the day you write the ADR. In `evidence`, list this ADR's own path and the files that support the values.
> - Keep `status` at `proposed` until adoption is decided. Once it is adopted, set `accepted`, and change `implementation_status` only after you have checked the implementation. Do not set `implemented` just because the ADR was adopted.
> - Set any value you have not checked to `unknown`; do not fill it in with a guess. The meanings of the fields and values are in the [index](README.md#fields-and-values).
> - When you have finished writing, regenerate the index with `python tools/adr_catalog.py --write`.
> - In the body, write the premises at the time of writing (version, OS, runtime, backend layout), so that later readers can tell which period the decision belongs to.

## 1. Context

What the problem is, and why it is being decided now. Describe the setup it assumes and the implementation at that time.

## 2. Decision

What was decided. Also write down the properties to keep and what does not change.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| | | |

## 4. Consequences

What is gained, the burden and risks, and the migration approach.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| | | |

## 6. Revisit triggers

When to revisit this decision.

## 7. Open questions

What has not been decided yet, and where it will be decided.

---

# ADR-NNN: 決めたことを一文で書いた題名（日本語版）

Decision owners: リポジトリの保守担当者
Related: Issue、プルリクエスト、関係する ADR と文書へのリンク

> **このテンプレートの使い方**（ADR を作ったら、この引用ごと消す）
>
> - ファイルは `docs/adr/adr-NNN-<英語の短い名前>.md`。番号は[一覧](README.md)の最後の次にする。見出しの番号もそろえる。
> - front matter の `date` と `implementation_checked` は書いた日にする。`evidence` には、この ADR 自身のパスと、値の裏付けにしたファイルを書く。
> - `status` は採用を決めるまで `proposed` にする。採用したら `accepted` にし、`implementation_status` は実装を確かめてから変える。採用しただけで `implemented` にしない。
> - 確かめていない値は `unknown` にし、推測で埋めない。項目と値の意味は[索引](README.md#項目と値)にある。
> - 書き終えたら `python tools/adr_catalog.py --write` で一覧を作り直す。
> - 本文には、書いた時点の前提（版、OS、ランタイム、バックエンドの構成）を書く。後から読む人が、どの時期の判断かを判別できるようにする。

## 1. Context（背景）

何が問題で、なぜいま決めるのか。前提にした構成と、その時点の実装を書く。

## 2. Decision（決定）

決めたこと。守る性質や、変えないものも書く。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| | | |

## 4. Consequences（影響）

得るもの、負担とリスク、移行の方針。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| | | |

## 6. Revisit triggers（見直す条件）

この判断を見直すとき。

## 7. 未決のこと

決めていないことと、決める場所。
