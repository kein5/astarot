"""The sizes of DESIGN.md are the sizes of the code.

The front matter of DESIGN.md lists the steps of text, corners and spacing, and
native/segal-cpui/src/tokens.rs holds the same steps for the screens. Two things went wrong when
only the text said so: a step could change in one place, and a screen could write a size between
two steps (11px text and 10px corners were in the workflow screen).

This checks that the two lists are the same, and that a size written as a number in the source of
the screens is one of the steps. It reads the sizes given to Font::ui, Font::mono, text_size and
the style's .rounded, and the floor or ceiling put on a step of the theme. A shape drawn with a
painter (p.rounded(Rect…)), a size worked out from the zoom and the tests are left out.
"""
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOKENS = "native/segal-cpui/src/tokens.rs"
SOURCES = ("native/ui/src", "native/app/src", "native/segal-cpui/src")

NUMBER = r"(\d+(?:\.\d*)?)"
TEXT = re.compile(rf"(?:\bFont::(?:ui|mono)|\.text_size|\btypography\.\w+\.(?:max|min))\({NUMBER}\)")
CORNER = re.compile(rf"\.rounded\({NUMBER}\)")
TESTS = re.compile(r"^#\[cfg\(test\)\]\nmod \w+ \{", re.MULTILINE)
COMMENT = re.compile(r"//[^\n]*")


def front_matter():
    """{section: {step: size}} of the sizes in the front matter of DESIGN.md. A step of text gives
    its size in fontSize; the others are the size itself."""
    text = (ROOT / "DESIGN.md").read_text(encoding="utf-8").split("\n---\n", 1)[0]
    found, section, step = {}, None, None
    for line in text.splitlines():
        if match := re.match(r"^(\w+):$", line):
            section = found.setdefault(match[1], {})
        elif match := re.match(r"^  ([\w-]+):$", line):
            step = match[1]
        elif match := re.match(rf'^  ([\w-]+): "{NUMBER}px"$', line):
            section[match[1]] = float(match[2])
        elif match := re.match(rf'^    fontSize: "{NUMBER}px"$', line):
            section[step] = float(match[1])
    return found


def code_steps(struct, source):
    """{field: pixels} of `struct`'s default_scale in tokens.rs."""
    body = re.search(rf"impl {struct} \{{\n    pub const fn default_scale\(\) -> Self \{{\n        Self \{{\n(.*?)\n        \}}", source, re.DOTALL)
    return {name: float(size) for name, size in re.findall(rf"^\s*(\w+): {NUMBER},$", body[1], re.MULTILINE)}


def off_the_steps(source, pattern, steps):
    """[(line, size)] of the numbers `pattern` finds before the tests of `source`."""
    tests = TESTS.search(source)
    code = COMMENT.sub("", source[: tests.start()] if tests else source)
    return [
        (code.count("\n", 0, match.start()) + 1, float(match[1]))
        for match in pattern.finditer(code)
        if float(match[1]) not in steps
    ]


class DesignSteps(unittest.TestCase):
    maxDiff = None

    def setUp(self):
        self.design = front_matter()

    def test_the_document_and_the_code_list_the_same_steps(self):
        source = (ROOT / TOKENS).read_text(encoding="utf-8")
        for section, struct in (("typography", "SegalTypography"), ("rounded", "SegalRadii"), ("spacing", "SegalSpacing")):
            with self.subTest(section):
                code = code_steps(struct, source)
                listed = {name.replace("-", "_"): size for name, size in self.design[section].items()}
                # The document also names a weight of a size (item-label is body in semibold).
                self.assertEqual({name: listed.get(name) for name in code}, code)
                self.assertEqual(set(listed.values()), set(code.values()))

    def test_the_screens_write_no_size_between_the_steps(self):
        files = subprocess.run(["git", "ls-files", "-z", *SOURCES], cwd=ROOT, check=True, capture_output=True, text=True).stdout.split("\0")
        found = []
        for name in files:
            if not name.endswith(".rs") or name.endswith("tests.rs"):
                continue
            source = (ROOT / name).read_text(encoding="utf-8")
            for pattern, steps in ((TEXT, "typography"), (CORNER, "rounded")):
                off = off_the_steps(source, pattern, self.design[steps].values())
                found += [f"{name}:{line}: {size:g}px" for line, size in off]
        self.assertEqual(found, [], "use a step of the theme (typography, radii); DESIGN.md lists them")

    def test_what_is_read(self):
        source = """
            let font = Font::ui(11.0);
            ui.text(word).text_size(12.);
            let size = t.typography.description.max(12.5);
            ui.column().rounded(10.).rounded(8.);
            p.rounded(Rect::new(0., 0., 5., 5.), 5., ink); // .rounded(3.)
#[cfg(test)]
mod tests {
    fn drawn() { Font::ui(18.2); }
}
"""
        self.assertEqual(off_the_steps(source, TEXT, {12.0}), [(2, 11.0), (4, 12.5)])
        self.assertEqual(off_the_steps(source, CORNER, {8.0}), [(5, 10.0)])


if __name__ == "__main__":
    unittest.main()
