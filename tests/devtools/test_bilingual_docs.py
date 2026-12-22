"""The bilingual documents carry an English and a Japanese version with matching headings (#1367),
and the documents that only agents read stay in one language (decision of 2026-12-09)."""
import contextlib
import importlib.util
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock


ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools/bilingual_docs.py"


def load_tool():
    spec = importlib.util.spec_from_file_location("bilingual_docs_under_test", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


TOOL = load_tool()

GOOD = """# Guide

[日本語版](#ガイド日本語版)

Intro.

## 1. Start

Text.

### Run `tool`

Text.

## 🔧 Internal changes

```sh
# a comment, not a heading
```

---

# ガイド（日本語版）

はじめに。

## 1. 始める

本文。

### `tool` を流す

本文。

## 🔧 内部の変更
"""


class RepositoryTests(unittest.TestCase):
    def test_repository_passes_the_check(self):
        run = subprocess.run([sys.executable, str(SCRIPT), "--check"], cwd=ROOT,
                             capture_output=True, text=True, encoding="utf-8", timeout=60)
        self.assertEqual(run.returncode, 0, run.stdout + run.stderr)


class AnchorTests(unittest.TestCase):
    def test_full_width_punctuation_goes_and_letters_stay(self):
        self.assertEqual(TOOL.anchor("ASTAROT 開発エージェント向けガイド（日本語版）"),
                         "astarot-開発エージェント向けガイド日本語版")

    def test_code_and_link_markup_go(self):
        self.assertEqual(TOOL.anchor("Run `tool` from [here](x.md)"), "run-tool-from-here")


class FixtureTests(unittest.TestCase):
    """A small tree with no listed files; each test writes one document and reads the findings."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.addCleanup(self.temp.cleanup)
        for name, value in (("EXEMPT", {}), ("ENGLISH_ONLY", {}), ("SHIFTED", set()), ("PAIRS", {}),
                            ("SECTION_LINK_EXEMPT", {}), ("AGENT_ONLY", {}), ("JAPANESE_ONLY", {}),
                            ("JAPANESE_ONLY_SECTIONS", {})):
            patcher = mock.patch.object(TOOL, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)

    def write(self, path, text):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")

    def findings(self):
        return TOOL.check(self.root)

    def assertFinds(self, fragment):
        errors = self.findings()
        self.assertTrue(any(fragment in error for error in errors), f"{fragment!r} not in {errors}")

    def test_a_document_in_the_form_passes(self):
        self.write("docs/guide.md", GOOD)
        self.assertEqual(self.findings(), [])

    def test_files_outside_the_scope_are_not_read(self):
        self.write("site/en/page.md", "# Page\n")
        self.write("native/core/NOTES.md", "# Notes\n")
        self.assertEqual(self.findings(), [])

    def test_the_readmes_of_the_crates_and_the_tools_are_read(self):
        self.write("native/core/README.md", "# Core\n\nOnly English.\n")
        self.write("native/ops/data/README.md", GOOD)
        self.write("tools/lab/README.md", "# Lab\n\nOnly English.\n")
        self.assertEqual([error.split(":")[0] for error in self.findings()],
                         ["native/core/README.md", "tools/lab/README.md"])

    def test_a_document_without_a_japanese_version_fails(self):
        self.write("NOTES.md", "# Notes\n\nOnly English.\n")
        self.assertFinds("NOTES.md:1: no Japanese version")

    def test_an_exempt_document_is_not_read(self):
        self.write("NOTICE.md", "# NOTICE\n\nLegal text.\n")
        with mock.patch.object(TOOL, "EXEMPT", {"NOTICE.md": "legal text"}):
            self.assertEqual(self.findings(), [])

    def test_the_release_notes_and_the_changelog_are_english_only(self):
        # The decision of 2026-11-29: the changelog has no Japanese version, the notes have none from
        # 0.7.0, and the Japanese versions of the notes up to 0.6.0 are kept without being compared.
        english_only = {"CHANGELOG.md": "reason", "docs/release-notes/[0-9]*.md": "reason"}
        self.write("CHANGELOG.md", "# Changelog\n\n## [0.7.0] - 2026-11-28\n\n## [0.6.0] - 2026-11-22\n")
        self.write("docs/release-notes/0.7.0.md", "# ASTAROT 0.7.0\n\nIn ASTAROT 0.7.0, things.\n\n## 🔧 Internal changes\n")
        self.write("docs/release-notes/0.6.0.md", GOOD)
        self.write("docs/release-notes/README.md", "# Release notes format\n\nOnly English.\n")
        with mock.patch.object(TOOL, "ENGLISH_ONLY", english_only):
            self.assertEqual(self.findings(), ["docs/release-notes/README.md:1: no Japanese version (a heading "
                                               "'# <title>（日本語版）' after the English version and a '---' line)"])

    def test_an_english_only_pattern_that_matches_no_file_fails(self):
        with mock.patch.object(TOOL, "ENGLISH_ONLY", {"docs/release-notes/[0-9]*.md": "reason"}):
            self.assertFinds("docs/release-notes/[0-9]*.md: listed in ENGLISH_ONLY in tools/bilingual_docs.py but "
                             "matches no file")

    def test_the_divider_is_required(self):
        self.write("docs/guide.md", GOOD.replace("---\n\n# ガイド", "# ガイド"))
        self.assertFinds("put the divider before the Japanese title")

    def test_a_divider_right_under_text_is_a_heading_not_a_divider(self):
        self.write("docs/guide.md", GOOD.replace("```\n\n---\n", "```\ntext\n---\n"))
        self.assertFinds("put the divider before the Japanese title")

    def test_the_link_to_the_japanese_version_is_required(self):
        self.write("docs/guide.md", GOOD.replace("[日本語版](#ガイド日本語版)", "[日本語版](#wrong)"))
        self.assertFinds("link to the Japanese version under the English title: [日本語版](#ガイド日本語版)")

    def test_the_english_title_is_required(self):
        self.write("docs/guide.md", GOOD.replace("# Guide\n\n", "", 1))
        self.assertFinds("the English version starts without its title")

    def test_a_front_matter_name_stands_in_for_the_english_title(self):
        self.write("DESIGN.md", "---\nname: Studio\n---\n\n" + GOOD.replace("# Guide\n\n", "", 1))
        self.assertEqual(self.findings(), [])

    def test_no_english_version_at_all_fails(self):
        self.write("docs/guide.md", "---\n\n# ガイド（日本語版）\n\nはじめに。\n")
        self.assertFinds("no English version before the Japanese one")

    def test_an_english_version_written_in_japanese_fails(self):
        self.write("docs/guide.md", GOOD.replace("## 1. Start", "## 1. 始める"))
        self.assertFinds("the English version has a heading in Japanese: '1. 始める'")

    def test_a_japanese_version_without_japanese_fails(self):
        english_twice = GOOD.split("---\n")[0] + "---\n\n# ガイド（日本語版）\n\n" + GOOD.split("\n\n", 2)[2].split("---\n")[0]
        self.write("docs/guide.md", english_twice)
        self.assertFinds("the Japanese version contains no Japanese text")

    def test_a_heading_at_another_level_fails(self):
        self.write("docs/guide.md", GOOD.replace("### `tool` を流す", "## `tool` を流す"))
        self.assertFinds("level 3 in English but 2 in Japanese")

    def test_a_japanese_section_without_an_english_one_fails(self):
        self.write("docs/guide.md", GOOD + "\n## 日本語だけの節\n\n本文。\n")
        self.assertFinds("the Japanese heading '日本語だけの節' has no English heading to match; write the English section first")

    def test_an_english_section_without_a_japanese_one_fails(self):
        self.write("docs/guide.md", GOOD.replace("```sh", "## Only English\n\n```sh"))
        self.assertFinds("the English heading 'Only English' has no Japanese heading to match")

    def test_a_section_number_must_match(self):
        self.write("docs/guide.md", GOOD.replace("## 1. 始める", "## 2. 始める"))
        self.assertFinds("the Japanese heading does not start with the number '1.' of the English one")

    def test_a_longer_number_does_not_count_as_the_same(self):
        self.write("docs/guide.md", GOOD.replace("## 1. 始める", "## 10. 始める").replace("## 1. Start", "## 1 Start"))
        self.assertFinds("does not start with the number '1'")

    def test_a_number_inside_the_japanese_wording_alone_is_fine(self):
        self.write("docs/guide.md", GOOD.replace("## 1. Start", "## Start with 0.6.0").replace("## 1. 始める", "## 0.6.0 から始める"))
        self.assertEqual(self.findings(), [])

    def test_inline_code_must_match(self):
        self.write("docs/guide.md", GOOD.replace("### `tool` を流す", "### `other` を流す"))
        self.assertFinds("different inline code")

    def test_emoji_must_match(self):
        self.write("docs/guide.md", GOOD.replace("## 🔧 内部の変更", "## 🐞 内部の変更"))
        self.assertFinds("different emoji")

    def test_headings_in_code_fences_and_comments_do_not_count(self):
        self.write("docs/guide.md", GOOD.replace("Intro.", "Intro.\n\n~~~md\n## Example\n~~~\n\n<!--\n## Hidden\n-->"))
        self.assertEqual(self.findings(), [])

    def test_the_shifted_form_of_the_community_files(self):
        text = ("# Security policy\n\n[日本語版](#脆弱性の報告日本語)\n\n## Scope\n\nText.\n\n---\n\n"
                "## 脆弱性の報告（日本語）\n\n### 対象\n\n本文です。\n")
        self.write("SECURITY.md", text)
        self.assertFinds("no Japanese version")
        with mock.patch.object(TOOL, "SHIFTED", {"SECURITY.md"}):
            self.assertEqual(self.findings(), [])

    def test_a_pair_of_files(self):
        self.write("README.md", "[日本語](/docs/readmes/README.ja.md)\n\n## Features\n")
        self.write("docs/readmes/README.ja.md", "[English](/README.md)\n\n## できること\n")
        with mock.patch.object(TOOL, "PAIRS", {"README.md": "docs/readmes/README.ja.md"}):
            self.assertEqual(self.findings(), [])
            self.write("docs/readmes/README.ja.md", "## できること\n\n## 開発\n")
            errors = self.findings()
        self.assertIn("docs/readmes/README.ja.md:1: no link to README.md", errors)
        self.assertTrue(any("'開発' has no English heading" in error for error in errors), errors)

    def test_a_file_read_by_agents_only_is_english_only(self):
        # The decision of 2026-12-09: AGENTS.md and the skills have no Japanese version.
        # A document in docs/ that agents alone read is listed the same way (docs/agent-tools.md).
        agent_only = {"AGENTS.md": "reason", "skills/*.md": "reason", "docs/tools.md": "reason"}
        skill = "---\nname: demo\ndescription: Steps for a demo.\n---\n\n# Demo\n\n## 1. Start\n\nText.\n"
        self.write("AGENTS.md", "# Guide\n\n## Start\n\nText with a quoted word (未公開).\n")
        self.write("skills/demo/SKILL.md", skill)
        self.write("skills/demo/reference.md", "# Reference\n\nText.\n")
        self.write("docs/tools.md", "# Tools\n\n## Recommended\n\nText.\n")
        with mock.patch.object(TOOL, "AGENT_ONLY", agent_only):
            self.assertEqual(self.findings(), [])
            self.write("docs/tools.md", "# Tools\n\n## Recommended\n\nText.\n\n---\n\n# 道具（日本語版）\n\n## 推奨\n")
            self.assertFinds("docs/tools.md:9: this file is in English only (AGENT_ONLY in tools/bilingual_docs.py); "
                             "remove its Japanese version")
            self.write("docs/tools.md", "# Tools\n\n## Recommended\n\nText.\n")
            self.write("AGENTS.md", GOOD)
            self.assertFinds("AGENTS.md:23: this file is in English only (AGENT_ONLY in tools/bilingual_docs.py); "
                             "remove its Japanese version")
            self.write("AGENTS.md", "# Guide\n\n## 始める\n\nText.\n")
            self.assertFinds("AGENTS.md:3: an English-only file has a heading in Japanese: '始める'")
        self.assertFinds("AGENTS.md:1: no Japanese version")

    def test_an_agent_only_pattern_that_matches_no_file_fails(self):
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            self.assertFinds("skills/*.md: listed in AGENT_ONLY in tools/bilingual_docs.py but matches no file")

    def test_the_skill_for_writing_japanese_keeps_its_title_and_body_in_japanese(self):
        # The decisions of 2026-12-09: the body reads more naturally in Japanese, and the description is in
        # English, as every skill's is.
        tables = {"AGENT_ONLY": {"skills/*.md": "reason"}, "JAPANESE_ONLY": {"skills/demo/SKILL.md": "reason"}}
        skill = "---\nname: demo\ndescription: Steps for a demo.\n---\n\n# 手順\n\n1. 本文です。\n"
        self.write("skills/demo/SKILL.md", skill)
        with mock.patch.multiple(TOOL, **tables):
            self.assertEqual(self.findings(), [])
            self.write("skills/demo/SKILL.md", skill.replace("# 手順", "# 手順（日本語版）"))
            self.assertFinds("skills/demo/SKILL.md:6: this file's title and body are in Japanese (JAPANESE_ONLY in "
                             "tools/bilingual_docs.py); drop '（日本語版）' from its title")
            self.write("skills/demo/SKILL.md", skill.replace("Steps for a demo.", "手順をまとめる。"))
            self.assertFinds("skills/demo/SKILL.md:3: the description holds Japanese; every skill's description is "
                             "in English")
            self.write("skills/demo/SKILL.md", "---\nname: demo\ndescription: Steps for a demo.\n---\n\n# Steps\n\nText.\n")
            self.assertFinds("skills/demo/SKILL.md:1: listed in JAPANESE_ONLY in tools/bilingual_docs.py but "
                             "contains no Japanese text")
            (self.root / "skills/demo/SKILL.md").unlink()
            self.write("skills/other/SKILL.md", "---\nname: other\ndescription: Steps.\n---\n\n# Other\n")
            self.assertFinds("skills/demo/SKILL.md: listed in JAPANESE_ONLY in tools/bilingual_docs.py but not found")

    def skill(self, description):
        self.write("skills/demo/SKILL.md", f"---\nname: demo\ndescription: {description}\n---\n\n# Demo\n\nText.\n")

    def test_a_skill_description_is_in_english(self):
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            self.skill("Steps. 手順をまとめる。")
            self.assertFinds("skills/demo/SKILL.md:3: the description holds Japanese; every skill's description is "
                             "in English")
            self.skill("Steps for a demo.")
            self.assertEqual(self.findings(), [])

    def test_a_skill_needs_a_description(self):
        self.write("skills/demo/SKILL.md", "---\nname: demo\n---\n\n# Demo\n\nText.\n")
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            self.assertFinds("skills/demo/SKILL.md:1: no description in the front matter")
            for empty in ("", '""', ">\n"):
                with self.subTest(empty=empty):
                    self.skill(empty)
                    self.assertFinds("skills/demo/SKILL.md:3: the description is empty")

    def test_a_skill_description_stays_within_the_limit(self):
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            self.skill("a" * 1025)
            self.assertFinds("the description has 1025 characters; the limit is 1024")

    def test_a_skill_description_avoids_yaml_syntax_unless_quoted(self):
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            self.skill("Steps after a change: which.")
            self.assertFinds("skills/demo/SKILL.md:3: the description holds ': ' or ' #'")
            self.skill("Steps for #1367 and #12.")
            self.assertFinds("the description holds ': ' or ' #'")
            self.skill('"Steps after a change: which."')
            self.assertEqual(self.findings(), [])
            # A value without quotes cannot start with one of YAML's indicators.
            for broken in ("[Draft] Steps for a demo.", "`demo` steps.", "- Steps for a demo.", "*Steps* for a demo.",
                           "\n  {Steps} for a demo."):
                with self.subTest(broken=broken):
                    self.skill(broken)
                    self.assertFinds("skills/demo/SKILL.md:3: the description starts with")
            for fine in ('"[Draft] Steps for a demo."', "-Steps for a demo.", "Steps [draft] for a `demo`."):
                with self.subTest(fine=fine):
                    self.skill(fine)
                    self.assertEqual(self.findings(), [])

    def test_a_quoted_skill_description_closes_its_quote(self):
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            # A backslash escapes the character after it, another backslash included: `\\"` closes the
            # value and `\\\"` does not.
            for broken in ('"Steps after a change: which.', "'Steps for a demo.", '"Steps for a "demo" skill."',
                           "'Steps for a demo's skill.'", '"Steps for a demo.\\"', '"Steps before \\\\" demo"',
                           '"Steps for a demo.\\\\\\"'):
                with self.subTest(broken=broken):
                    self.skill(broken)
                    self.assertFinds("skills/demo/SKILL.md:3: the description opens with")
            for fine in ("\"Steps for ASTAROT's demo: which.\"", "'Steps for a demo''s skill.'",
                         '"Steps for a \\"demo\\" skill."', '"Steps end with \\\\"', '"Steps \\\\\\" more."'):
                with self.subTest(fine=fine):
                    self.skill(fine)
                    self.assertEqual(self.findings(), [])

    def test_a_quoted_skill_description_may_run_over_lines(self):
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            for fine in ('"Steps for a demo.\n  Use when updating documentation."',
                         "'Steps for a demo.\n  It''s short.'", '"Steps for a \\"demo\\".\n  More steps." # a note'):
                with self.subTest(fine=fine):
                    self.skill(fine)
                    self.assertEqual(self.findings(), [])
            # The lines after the first are part of the value: its language and its closing quote are checked.
            self.skill('"Steps for a demo.\n  手順をまとめる。"')
            self.assertFinds("skills/demo/SKILL.md:3: the description holds Japanese; every skill's description is "
                             "in English")
            for broken in ('"Steps for a demo.\n  Use when updating documentation.',
                           '"Steps for a demo.\n  Use when "updating" documentation."'):
                with self.subTest(broken=broken):
                    self.skill(broken)
                    self.assertFinds("skills/demo/SKILL.md:3: the description opens with")

    def test_a_folded_skill_description_is_read_whole(self):
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            for fine in (">\n  Steps.\n  More steps.", ">-\n  Steps.\n\n  More steps.", "|+\n  Steps: more."):
                with self.subTest(fine=fine):
                    self.skill(fine)
                    self.assertEqual(self.findings(), [])
            # A blank line between its lines does not end the value.
            for japanese in (">\n  Steps.\n  手順をまとめる。", ">\n  Steps.\n\n  手順をまとめる。"):
                with self.subTest(japanese=japanese):
                    self.skill(japanese)
                    self.assertFinds("the description holds Japanese; every skill's description is in English")

    def test_an_unquoted_skill_description_is_read_over_its_lines(self):
        # A plain YAML scalar runs over the indented lines that follow it, and may start on the next line.
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            for fine in ("Steps for a demo.\n  Use when updating documentation.", "\n  Steps for a demo.",
                         "Steps for a demo.\n\n  More steps."):
                with self.subTest(fine=fine):
                    self.skill(fine)
                    self.assertEqual(self.findings(), [])
            for japanese in ("Steps.\n  手順をまとめる。", "\n  手順をまとめる。", "Steps.\n\n  手順をまとめる。"):
                with self.subTest(japanese=japanese):
                    self.skill(japanese)
                    self.assertFinds("skills/demo/SKILL.md:3: the description holds Japanese; every skill's "
                                     "description is in English")
            self.skill("Steps for a demo.\n  Use when: updating.")
            self.assertFinds("skills/demo/SKILL.md:3: the description holds ': ' or ' #'")
            self.skill("a" * 600 + "\n  " + "a" * 600)
            self.assertFinds("the description has 1201 characters; the limit is 1024")
            # The next key ends the value: what follows it is not the description.
            self.write("skills/demo/SKILL.md",
                       "---\nname: demo\ndescription: Steps.\nmetadata:\n  note: てじゅん\n---\n\n# Demo\n\nText.\n")
            self.assertEqual(self.findings(), [])

    def test_a_skill_description_may_start_on_the_line_after_its_key(self):
        # Whether the value is quoted, a block or plain is read from the line it starts on, so what a
        # quoted value or a block may hold is not taken for the syntax of a plain one.
        with mock.patch.object(TOOL, "AGENT_ONLY", {"skills/*.md": "reason"}):
            for fine in ('\n  "Steps: update docs."', "\n  'Steps: update docs.'", '\n  "Steps: update\n  docs."',
                         "\n  >-\n  Steps: update docs.\n  More steps.", "\n  |\n    Steps: update docs.",
                         '\n\n  "Steps: update docs."', ">- # folded\n  Steps: update docs."):
                with self.subTest(fine=fine):
                    self.skill(fine)
                    self.assertEqual(self.findings(), [])
            for japanese in ('\n  "手順: まとめる。"', "\n  >-\n  Steps.\n  手順をまとめる。"):
                with self.subTest(japanese=japanese):
                    self.skill(japanese)
                    self.assertFinds("skills/demo/SKILL.md:3: the description holds Japanese; every skill's "
                                     "description is in English")
            self.skill('\n  "Steps: update docs.')
            self.assertFinds("skills/demo/SKILL.md:3: the description opens with")
            self.skill("\n  >-")
            self.assertFinds("skills/demo/SKILL.md:3: the description is empty")
            # A key with nothing under it has no value: the next key's value is not the description.
            self.write("skills/demo/SKILL.md",
                       "---\nname: demo\ndescription:\nmetadata:\n  note: Steps.\n---\n\n# Demo\n\nText.\n")
            self.assertFinds("skills/demo/SKILL.md:3: the description is empty")

    def test_a_japanese_only_section_is_skipped_until_it_is_gone(self):
        self.write("docs/guide.md", GOOD + "\n## 日本語だけの節\n\n本文。\n")
        with mock.patch.object(TOOL, "JAPANESE_ONLY_SECTIONS", {"docs/guide.md": ("日本語だけの節",)}):
            self.assertEqual(self.findings(), [])
            self.write("docs/guide.md", GOOD)
            self.assertFinds("the Japanese-only section '日本語だけの節' is gone")

    def test_a_listed_file_that_does_not_exist_fails(self):
        with mock.patch.object(TOOL, "EXEMPT", {"GONE.md": "reason"}):
            self.assertFinds("GONE.md: listed in EXEMPT in tools/bilingual_docs.py but not found")

    def test_english_section_linking_to_japanese_heading_fails(self):
        self.write("docs/guide.md", GOOD.replace("Intro.", "See [start](#1-始める)."))
        self.assertFinds("docs/guide.md:5: the English version links to the Japanese heading '#1-始める'")

    def test_japanese_section_linking_to_english_heading_fails(self):
        self.write("docs/guide.md", GOOD.replace("はじめに。", "[始める](#1-start) を参照。"))
        self.assertFinds("docs/guide.md:25: the Japanese version links to the English heading '#1-start'")

    def test_explicit_language_switcher_and_dual_site_links_pass(self):
        extra_en = (
            "Intro ([the Japanese version](#1-始める)). "
            "See [Support](../../site/en/guide/support.md) and ([対応環境](../../site/ja/guide/support.md))."
        )
        extra_ja = (
            "はじめに（[the English version](#1-start)）。"
            "[対応環境](../../site/ja/guide/support.md)（英語は[Support](../../site/en/guide/support.md)）。"
        )
        self.write("docs/internals/guide.md", GOOD.replace("Intro.", extra_en).replace("はじめに。", extra_ja))
        self.assertEqual(self.findings(), [])

    def test_single_cross_language_site_link_fails_in_both_directions(self):
        self.write("docs/internals/guide.md", GOOD.replace("Intro.", "See [Install](../../site/ja/guide/install.mdx)."))
        self.assertFinds("links to '../../site/ja/guide/install.mdx' under site/ja/")
        self.write("docs/internals/guide.md", GOOD.replace("はじめに。", "[対応環境](../../site/en/guide/support.md)を参照。"))
        self.assertFinds("links to '../../site/en/guide/support.md' under site/en/")

    def test_inline_code_link_label_is_checked_and_multi_backtick_code_is_ignored(self):
        self.write("docs/guide.md", GOOD.replace("Intro.", "See [`tool`](#1-始める)."))
        self.assertFinds("docs/guide.md:5: the English version links to the Japanese heading '#1-始める'")
        self.write("docs/guide.md", GOOD.replace("Intro.", "Example: ``a ` [start](#1-始める) ` b``."))
        self.assertEqual(self.findings(), [])
        self.write("docs/guide.md", GOOD.replace("Intro.", "Marker `<!--` here.\nSee [start](#1-始める)."))
        self.assertFinds("docs/guide.md:6: the English version links to the Japanese heading '#1-始める'")
        self.write("docs/guide.md", GOOD.replace("Intro.", "Literal \\` <!-- `\n[start](#1-始める)\n-->"))
        self.assertEqual(self.findings(), [])
        self.write("docs/guide.md", GOOD.replace("Intro.", "Literal \\\\`<!--`\n[start](#1-始める)"))
        self.assertFinds("docs/guide.md:6: the English version links to the Japanese heading '#1-始める'")

    def test_section_link_exempt_skips_accepted_adr_body(self):
        self.write("docs/adr/adr-013-secret-store.md", GOOD.replace("Intro.", "See [start](#1-始める)."))
        with mock.patch.object(TOOL, "SECTION_LINK_EXEMPT", {"docs/adr/adr-013-secret-store.md": "reason"}):
            self.assertEqual(self.findings(), [])

    def test_main_exits_one_and_prints_the_findings(self):
        self.write("NOTES.md", "# Notes\n")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(TOOL.main(["--check"], root=self.root), 1)
        self.assertIn("NOTES.md:1: no Japanese version", out.getvalue())
        self.write("NOTES.md", GOOD)
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(TOOL.main(["--check"], root=self.root), 0)


if __name__ == "__main__":
    unittest.main()
