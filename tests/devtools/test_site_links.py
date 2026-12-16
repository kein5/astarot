"""Check repository links inside site/{en,ja}/ so retired branches do not slip past lychee (#1792)."""
from __future__ import annotations

import re
from pathlib import Path
import unittest


ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "site"

FENCE = re.compile(r"^\s*(`{3,}|~{3,})")
CODE_SPAN = re.compile(r"`[^`]+`")
DEVELOP_URL = re.compile(
    r"https://(?:github\.com/kein5/astarot/(?:blob|tree)/(?:refs/heads/)?develop(?:/|(?=$|[\s?#)>\]\"']))|"
    r"raw\.githubusercontent\.com/kein5/astarot/(?:refs/heads/)?develop/)"
)


def prose_lines(text: str) -> list[tuple[int, str]]:
    """Return (1-based line number, text outside code fences, inline code and HTML comments)."""
    found: list[tuple[int, str]] = []
    fence = ""
    comment = False
    for index, raw in enumerate(text.splitlines(), 1):
        if fence:
            stripped = raw.strip()
            if stripped.startswith(fence) and not stripped.strip(fence[0]):
                fence = ""
            continue
        if comment:
            if "-->" not in raw:
                continue
            raw = raw.split("-->", 1)[1]
            comment = False
        match = FENCE.match(raw)
        if match:
            fence = match.group(1)
            continue
        while "<!--" in raw:
            before, after = raw.split("<!--", 1)
            if "-->" in after:
                raw = before + after.split("-->", 1)[1]
            else:
                raw = before
                comment = True
                break
        found.append((index, CODE_SPAN.sub("", raw)))
    return found


def find_develop_links(site_root: Path) -> list[str]:
    """List every link in site/{en,ja}/**/*.{md,mdx} that still points at the retired develop branch."""
    violations: list[str] = []
    for lang in ("en", "ja"):
        lang_dir = site_root / lang
        if not lang_dir.is_dir():
            continue
        for path in sorted(lang_dir.rglob("*")):
            if not path.is_file() or path.suffix not in (".md", ".mdx"):
                continue
            rel = path.relative_to(site_root.parent).as_posix()
            for line_no, line in prose_lines(path.read_text(encoding="utf-8")):
                for match in DEVELOP_URL.finditer(line):
                    violations.append(f"{rel}:{line_no}: {match.group(0)}")
    return violations


class SiteLinksTests(unittest.TestCase):
    def test_site_pages_do_not_link_to_retired_develop_branch(self):
        violations = find_develop_links(SITE)
        self.assertEqual(
            violations,
            [],
            "site/ pages still link to the retired develop branch:\n" + "\n".join(violations),
        )

    def test_detector_flags_develop_links_outside_code_and_ignores_fences(self):
        sample = (
            "See [LICENSE](https://github.com/kein5/astarot/blob/develop/LICENSE).\n"
            "https://github.com/kein5/astarot/tree/refs/heads/develop/site\n"
            "https://raw.githubusercontent.com/kein5/astarot/refs/heads/develop/LICENSE\n"
            "https://github.com/kein5/astarot/blob/refs/heads/main/LICENSE\n"
            "[branch](https://github.com/kein5/astarot/tree/develop)\n"
            "https://github.com/kein5/astarot/tree/refs/heads/develop-next/site\n"
            "https://raw.githubusercontent.com/kein5/astarot/refs/heads/develop\n"
            "```md\n"
            "https://github.com/kein5/astarot/blob/develop/IGNORED.md\n"
            "```\n"
            "And `https://github.com/kein5/astarot/blob/develop/INLINE.md`.\n"
        )
        hits = [
            (line_no, match.group(0))
            for line_no, line in prose_lines(sample)
            for match in DEVELOP_URL.finditer(line)
        ]
        self.assertEqual(
            hits,
            [
                (1, "https://github.com/kein5/astarot/blob/develop/"),
                (2, "https://github.com/kein5/astarot/tree/refs/heads/develop/"),
                (3, "https://raw.githubusercontent.com/kein5/astarot/refs/heads/develop/"),
                (5, "https://github.com/kein5/astarot/tree/develop"),
            ],
        )


if __name__ == "__main__":
    unittest.main()
