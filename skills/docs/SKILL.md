---
name: docs
description: Steps for updating ASTAROT's documents (the root *.md, docs/, the spec in docs/spec, ADRs and the user guide in site/) after a change. Covers which documents to update, regenerating generated ones, keeping the English (authoritative) and Japanese versions in one file, dated records and old ADRs, the user guide's pages and screenshots in both languages, and the checks and how to split pull requests. Use when updating documentation or the user guide after changing a feature, a setting, UI text, the development steps or the packages, when fixing documentation on its own, or when a document and the implementation disagree. Not for release notes (release-notes skill) or how to write an ADR (adr skill).
---

# Updating documents

Update the documents in the same pull request as the behavior you changed. What goes in which document is set by the table "What to read for each kind of change" in [AGENTS.md](../../AGENTS.md) and by [the entry point of the feature spec](../../docs/spec/README.md). This skill covers the steps from a change to updating the documents it affects. Release notes are in the [release-notes skill](../release-notes/SKILL.md), and design decision records in the [adr skill](../adr/SKILL.md).

## 1. Decide which documents to update

The table "What to read for each kind of change" in AGENTS.md names the document of each subject: update the one you had to read. These changes reach more than that document:

| What you changed | Also update |
|---|---|
| The core's endpoints, notifications, error codes or setting keys | Regenerate the lists with `mise run spec`, and describe the behavior in the hand-written documents of `docs/spec/` |
| Promises that must not change (stop, mute, consent and the like) | `docs/spec/contracts.md` and the tests that check them |
| UI text | Both `locales/en.yml` and `locales/ja.yml`. If what users do changes, the same page of the user guide in `site/en` and `site/ja` |
| The look and operation of screens | The user guide's screenshots, if they go out of date (see 5) |
| What a crate or a tool does, how to run it, its tests | Its `README.md`, when it has one |
| Supported environments and checks on real machines | `docs/internals/platform-verification.md` and the user guide's table (`site/*/guide/support.md`; section 7 of the release skill) |

- Keep one document to one feature. Do not write the same thing in two places; connect them with links (the spec's "Update rules").
- When a document and the implementation disagree, do not decide mechanically that one of them is right. Find out whether the description is only out of date or the implementation breaks a policy. If you cannot decide, write it in `docs/spec/open-issues.md` or in an issue.
- Point to a file or a function by the file name and its name, not by line number.
- A new document for developers goes in `docs/internals/`, a dated record in `docs/records/` and a design or a proposal in `docs/design/`. Add it to the index, [`docs/README.md`](../../docs/README.md), in the same pull request.

## 2. Do not edit generated documents by hand

Tools write `docs/spec/reference/`, the index table of `docs/adr/README.md`, `CHANGELOG.md` and `site/theme/tokens.css`. Each says so at its top, with the command. Change the source, run the command, and put the result in the same pull request. `check` fails when one is out of date and prints the command, except for two: the Pages workflow checks the site's tokens, and `CHANGELOG.md` is written only when preparing a stable release (the release skill).

## 3. Keep the documents in one form

- The English version is authoritative. Which version changes first, what the rule covers and what is out of scope are in "English and Japanese" in [AGENTS.md](../../AGENTS.md#english-and-japanese).
- The root `*.md`, the documents in `docs/` and the `README.md` files in `native/` and `tools/` carry the English and Japanese versions in one file (decisions of 2026-11-24, #1080 to #1084, and of 2026-12-23 for the READMEs). Put the English version first, with one line that links to the Japanese version right under the title. After the divider (`---`), the Japanese version follows under `# <title>（日本語版）`. Give the two versions the same headings in the same order.
- `AGENTS.md`, the skills in `skills/` and the list of the tools agents use (`docs/agent-tools.md`) are read by agents only, so they are in English only: no Japanese version, no link to one and no divider for one (decisions of 2026-12-09). The `jp-writing` skill alone has its title and its body in Japanese; its description is in English, as every skill's is. When you add a skill, write it in English and its description in English.
- `python tools/bilingual_docs.py --check` (`tooling` in `check`) checks that both versions exist and that their headings match. It does not check that they mean the same, so read the two versions side by side before you open the pull request. What it covers, and what it cannot tell in the files that agents alone read, is in "Checking bilingual documents" in `docs/development.md`.
- The user guide keeps a page of the same name in each language's folder (`site/en/` and `site/ja/`). Do not add or remove a page on one side only.
- When you edit an existing document, follow its style. The Japanese version of `docs/spec/` is written in the plain form (常体).
- A heading that gives both languages puts English first ("Summary / 概要"; decision of 2026-11-23).

## 4. Write

- Follow the [jp-writing skill](../jp-writing/SKILL.md) for Japanese and `docs/writing/english-guideline.md` for English. Documents for users (the user guide, UI text, release notes) also follow each guideline's rules for user-facing text.
- Write facts after checking them against the code. Quote UI text as `locales` has it, and write a settings location in the form "Settings" → "page" → "item".
- `docs/records/` holds the dated verification records. `docs/design/` holds designs and proposals, most of them records too. The index [`docs/README.md`](../../docs/README.md) says which documents there are current. The documents in `docs/internals/` also have many dated sections. Words such as "unreleased" (未公開), "next step" (次工程) and "this time" (今回) describe the state at the time of writing. Do not rewrite the body of a record. Show the current state in another document or in a note.
- Do not rewrite what the body of an old ADR decides or why. Show what changed in the front matter, in a note or in a later ADR. A mechanical fix to a path or a term goes into the body without a note (the adr skill).
- When a dated record linked to a file you delete, replace the link with a GitHub link pinned to the commit before the deletion.
- Do not write people's names, who was in charge or the environment used for the work in a published document.
- The README (`README.md` and `docs/readmes/README.ja.md`) describes the latest stable version only (decision of 2026-12-22). Do not add what a beta or `main` changed, not even marked as beta. Put the changes for the next version in a pull request that is merged after that version is published. The steps, and the list of changes waiting for 0.10.0, are in "Update the README after publishing" in `docs/internals/release-candidates.md`.

## 5. Update the user guide

- Follow "The user guide (site/)" in `DESIGN.md` for its layout and design. Give a feature the same name on its main switch, its settings page, its hotkey and in the user guide (`DESIGN.md`).
- Capture current CPUI screens for the guide when a screen changes.
- The site is published from `main`, so a merged page reaches the users of the stable version at once. Which version a page describes was decided on 2026-12-22:
  - The pages describe the latest stable version only. The description of the next version is published when that version is released. The steps for 0.8.0 move to a page for old versions.
  - Until 0.10.0 is released, publish what is new in the 0.10.0 beta in sections marked as beta. End the heading with "(beta)" (「（ベータ）」), and say in a `> **Beta**` (`> **ベータ**`) note under it, or at the top of the page for several sections, that the stable version does not have it. Give a section that still shows 0.8.0 a `> **0.8.0**` note that says what differs in the stable version. `site/en/guide/tasks.mdx` and `site/ja/guide/tasks.mdx` show the form.
  - After 0.10.0 is released, put the guide's changes for the next version in a pull request of their own, and merge it after the stable version is released. The table of supported environments already works this way (section 7 of the release skill). What to do on the site when 0.10.0 is released is in "Update the user guide after publishing" in `docs/internals/release-candidates.md`.
- To check locally, run the steps in the same order as the Pages workflow.

  ```sh
  node tools/site_tokens.mjs --check
  (cd site && npm ci --ignore-scripts && npm run build)
  node tools/check_site_search.mjs site/dist
  node tools/check_site_anchors.mjs site/dist
  node tools/check_site_downloads.mjs
  node tools/check_site_manual.mjs site/dist
  ```

## 6. Checks and pull requests

1. With `python tools/dev.py check`, pass the prose and UI text checks (`tools/text-gates`), the bilingual document check (`tools/bilingual_docs.py`) and the checks of the ADR and spec lists.
2. With `python tools/dev.py check --scope links`, check the links between Markdown files and the links to headings. The links between the user guide's pages are checked by `check_site_anchors.mjs` after the site build.
3. When you changed only documents, the verification may be scaled to match (AGENTS.md). Write the verification you did not run in the pull request description, with the reason.
4. Put moves of files and metadata-only changes in a separate pull request from changes to content.
5. A pull request that includes a file in the code owners' list (`.github/CODEOWNERS`: `CHANGELOG.md`, `docs/release-notes/`, `docs/internals/release-candidates.md`, `NOTICE.md` and others) is merged by a maintainer (the pull-request skill). The user guide (`site/`), the workflow that publishes it (`.github/workflows/pages.yml`), the root `README.md` and `docs/readmes/` are not in the list (decisions of 2026-12-09), so a pull request that changes only those follows the usual conditions for merging.
