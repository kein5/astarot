# ASTAROT guide for development agents

ASTAROT (formerly VRCT-VOX) is a desktop app for VRChat that combines speech recognition (ASR), text to speech (TTS), voice conversion (RVC), chat reading (OCR) and translation. The UI is the Rust CPUI app (`native/app`), and the backend is the Rust core (`native/core`), which runs inside the app's process. The project is derived from [VRCT](https://github.com/misyaguziya/VRCT), and tracking upstream or staying compatible with it is not a goal.

This document holds what the checks cannot tell you. What a check covers is in the message of the check when it fails.

## How to approach the work

- Within the purpose and scope of the request, you may decide on your own which design changes and refactoring are needed and carry them out. The project does not forbid changes to particular files or modules, and does not make approval in advance mandatory.
- This permission does not extend to features the request did not ask for, a complete rebuild or external actions. Keep to the user's instructions, the policies on publishing, sending and distributing, and the license terms.
- Before you start, check the branch, HEAD and uncommitted changes. Do not delete or revert changes you did not make.
- When a repository's documentation and its existing code disagree, follow the conventions used in the existing code, and in your final reply point out each inconsistency you found between the documentation and the code.
- Treat a policy differently from a convention. When the implementation seems to break a policy (for example one under "Important existing boundaries" or in an ADR), do not decide mechanically which of the two is right. Find out whether the description is only out of date or the implementation breaks the policy. If you cannot decide, report it as unresolved.
- `docs/records/`, most of `docs/design/` and the dated sections in `docs/internals/` record the state at the time of writing. [`docs/README.md`](docs/README.md) says which documents are current.
- On your own pull request, read every CodeRabbit review comment, and fix what it points out or reply on the thread with why not before the merge.

## What to read for each kind of change

Reading only what is relevant is enough.

| What you change | Read first |
|---|---|
| The product's purpose, the features it must keep, how users use it | `PRODUCT.md` |
| Features, the API (IPC endpoints), data formats, cross-cutting behavior, contracts | `docs/spec/README.md` (regenerate the lists with `mise run spec`) |
| The UI's look, operation and accessibility | `DESIGN.md` |
| The development environment, verification commands, commit format | `docs/development.md` |
| English text (documents, UI text, release notes, commit messages) | `docs/writing/english-guideline.md` |
| Japanese text (documents, UI text) | `docs/writing/japanese-guideline.md` |
| Launching, builds, CI, release candidates | `docs/readme_build.md`, `docs/internals/release-candidates.md` |
| Branches, pull requests, dependencies, models offered for download, text the app shows | `CONTRIBUTING.md` |
| Licenses of bundled components, models and dependency libraries | `NOTICE.md`, `docs/internals/licensing.md` |
| The Rust backend core | `docs/internals/core.md` (the record of the port from Python, with the numbered decisions, is `docs/records/core-integration.md`) |
| Names, identifiers, storage locations, the relationship to upstream VRCT | `docs/internals/project-rename.md`, `docs/internals/publication-and-upstream.md`; for the rename to ASTAROT, `docs/adr/adr-011-astarot-brand-and-multimodal-accessibility.md` |
| The model download screens and consent | `docs/internals/model-downloads.md` |
| Linux builds, AppImage, GUI tests on a real machine | `docs/internals/linux-build-pipeline.md`, `docs/internals/appimage.md` |
| Design decisions (ADRs) | `docs/adr/README.md` (the index, what the fields mean, how to write a new ADR) and each ADR. Check an ADR's state in the front matter at its top. |

## English and Japanese

For every document in this repository that people read, the English version is authoritative and the Japanese version is derived from it. This covers the root `*.md`, `docs/` (the specification in `docs/spec/`, the ADRs and the writing guidelines in `docs/writing/` included) and the `README.md` files of the crates in `native/` and of the tools in `tools/` (decision of 2026-12-23). Where the two versions differ, the English prevails.

- Make a change in the English version first. The Japanese version follows in the same pull request. A pull request that changes only the Japanese version is acceptable only as a translation fix that brings the Japanese in line with the English.
- In English only: the documents that only agents read (this file, the skills and `docs/agent-tools.md`; decisions of 2026-12-09), `CHANGELOG.md` and the release notes (decision of 2026-11-29), and legal texts such as `NOTICE.md`. `python tools/bilingual_docs.py --check` knows these files and the form of the others. It cannot tell whether the two versions of a document say the same thing.
- Pull request descriptions, and the issue bodies and comments that agents write, are in Japanese, with a few sentences of key points in English at the top (decision of 2026-12-02). Issues and comments that people write may be in either language. Titles and commit messages are in English.

## Facts in documents and comments

No check reads most of what a hand-written document or a code comment states, so write facts in a way that does not go out of date.

- Do not copy a count or a list of things that another file defines, such as the crates, the Git hooks, the files a tool writes, the endpoints or the windows. Point to the place that defines them instead: the constant, the generated page or the tool's docstring. When someone adds an item there, the copy does not change, and nothing fails. A single value, such as a timeout or a default, may be written with the name of its constant.
- Do not write in a code comment how far the project's work has got ("not yet", "for now", "まだ"). Say what the code does now, and name the issue that tracks the rest. A state of the running program ("a child process not yet reaped") is not covered.
- When a document or a comment names the removed Python backend, say in the past tense that something came from it ("ported from"; "由来"), apart from the sentence that says what the code does now.

If a pull request changes `docs/spec/reference/config-keys.md`, explain the intended settings changes in the description. Review the generated diff for unintended changes to keys and defaults before merging.

## Entry points for development and verification

The entry point is `python tools/dev.py`. `doctor` shows what is missing, `setup` prepares it, and `--help` lists the scopes. The tools for UI audits, revising text, real-machine checks and diagrams are in `docs/agent-tools.md`.

After a change, run `python tools/dev.py check --changed --base origin/main`. It runs the light checks and the scopes that the changed files can fail. `--scope all` runs every scope.

- Run native GUI tests and checks of audio and model inference on a real machine explicitly, by their own procedures. The steps are in the sections of the documents above. The usual `check` does not include them. On a Linux desktop, run the GUI tests under `tools/display_power_guard.py`: rendering stops when the display turns off, and the failure is misread.
- When the impact is small, for example when only documents changed, verification may be scaled to match.

## Verification and completion reports

- Passing the light checks does not mean that the full tests or the checks on a real machine passed.
- Report successes, failures, skips, checks not run and missing environments separately. For a failure, add the relevant lines of its output.
- A completion report states these four points:
  - The main points of the change
  - The verification you ran, and its results
  - The verification you did not run, and why
  - Remaining concerns
- Put the outcome in the first sentence or two of the report: done, blocked, or waiting for a decision.
- Keep what you verified apart from what you infer. Write "done" or "fixed" only after a check confirmed it, and "not verified" with the reason instead of "this should work".
- Give measured values with the environment and conditions they were measured under. Do not present performance on one PC as a general guarantee.

## Commits and the changelog

Commit messages are Conventional Commits. How to choose the type, the scope and the `Changelog:` footer is in "Commit messages" in `CONTRIBUTING.md`, and the rules are the same as for human developers.

- When a setting, a file format, an IPC or OSC contract, or a supported environment can no longer be used as before, mark it with `!` and a `BREAKING CHANGE:` footer. In the footer, write what users or developers need to do.
- Do not edit `CHANGELOG.md` unless you were asked to prepare a stable release. `tools/changelog.py` writes it.
- Do not use `cog bump`. Do not create tags or push them. A tag is created when a maintainer publishes the GitHub Releases draft.

## Skills

The steps of recurring work are in `skills/`. When your work matches a skill, read the skill before you go on. In a clone without symbolic links (the default of Git on Windows), `.claude/skills` and `.agents/skills` are files that hold one line, so read `skills/<name>/SKILL.md` directly.

## Important existing boundaries

The details are in the authoritative document for each.

- **External actions**: Contact upstream VRCT, propose that it take changes, or create a pull request for it (drafts included) only when explicitly instructed (`publication-and-upstream.md`). Push, open pull requests, publish Releases and upload to Hugging Face when the request covers it. A Release is published after a maintainer has checked it (`release-candidates.md`).
- **Packages and licenses**: Do not put OCR weights (the upstream chat bubble detection model included), models without permission to redistribute, or the Mia2026 voice into the packages. When you change dependencies or bundled components, check `NOTICE.md` and the license register. List each model offered for download in the catalog with its version, size, SHA-256 and license pinned. Do not make a model with a restrictive license, such as a non-commercial one, the default.
- **Compatibility**: Do not bulk-replace the internal identifier `VRCT`, the settings format or the IPC and OSC contracts only because of a rename. When you change an identifier such as a storage location or the app ID, also provide a migration (`project-rename.md`).
- **User actions and consent**: Download a model only after showing its license and size and getting consent. Make sure a UI change does not by itself turn on a microphone, download a model, send a message or change an audio route.
- **Audio AI runtimes**: Bring in a new audio AI model first as an upstream contribution to speech.cpp. Add an app-specific inference engine or a separate runtime only when you have confirmed both a technical reason the existing foundation cannot do it and a clear advantage in performance, maintenance and distribution costs, and an ADR for that exception has approved it. The split is: audio AI inference (ASR, TTS, VAD, speaker, speech enhancement) goes to speech.cpp; OCR and local translation to ONNX Runtime; audio input and output and non-AI DSP to Rust and the OS; and control specific to the app, such as captions and OSC, to the app. As a managed exception, RVC keeps its ONNX Runtime implementation, and moving it is not required. The steps, non-functional requirements and verification are in ADR-012 (`docs/adr/adr-012-audio-ai-runtime-consolidation.md`).
- **Stop and independent controls**: Keep the behavior of stop and mute, the separate switches for TTS and RVC, Quick Chat, the VR UI and hotkeys (`PRODUCT.md`, `DESIGN.md`).
- **UI**: The UI is Rust (`cpui` and `segal-cpui`). ADR-021 says what a CPUI screen keeps: the policy, the colors, the roles, the names and the way settings save. ADR-020 D5 governs unfinished work on `main`. Do not bring in remote fonts. Put the text the app shows in `locales/`, and always update both `en.yml` and `ja.yml`. Keyboard operation, visible focus, long Japanese text and narrow windows are also part of what you check.
- **Parallel work**: When you have split the work with another session, do not edit or commit files outside the scope you agreed on.

## Updating AGENTS.md itself

- You may correct paths, commands and references, or correct facts within existing policy, as part of related work.
- To add a new prohibition, a new thing to protect or a new rule of approval in advance, or to make an existing rule stronger, first only propose it to the user.
- A change that loosens an existing prohibition or an approval boundary is not treated as a simple correction of facts either.
- When you add a condition to protect, write out the specification, behavior or compatibility to keep, rather than forbidding changes file by file, wherever you can.
- You may tidy up temporary notes and duplicated explanations. Do not, however, delete protection conditions agreed with the user without asking.
- Do not write here test counts, the latest commit, a list of what is unimplemented at a given time, performance figures on a particular PC, design proposals that have not been adopted, or instructions for one-off work.
