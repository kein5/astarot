"""The names of the workflows (docs/development.md, "GitHub Actions workflows"; decision 5 of
#1541): "<group>: <what>" with one of four groups and without "ASTAROT", and no two alike. Read
without a YAML library, as the tooling tests use the standard library only."""
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
GROUPS = ("CI", "Release", "Publish", "Report")


def names():
    """{file name: the workflow's name}."""
    found = {}
    for path in sorted((ROOT / ".github/workflows").glob("*.yml")):
        match = re.search(r'^name: "([^"]+)"$', path.read_text(encoding="utf-8"), re.MULTILINE)
        found[path.name] = match.group(1) if match else None
    return found


class WorkflowNameTests(unittest.TestCase):
    def test_every_workflow_is_named_by_its_group(self):
        workflows = names()
        self.assertTrue(workflows)
        for file_name, name in workflows.items():
            with self.subTest(workflow=file_name):
                self.assertIsNotNone(name, "no quoted name: line")
                group, _, what = name.partition(": ")
                self.assertIn(group, GROUPS)
                self.assertTrue(what, name)
                self.assertNotIn("ASTAROT", name)

    def test_no_two_workflows_share_a_name(self):
        workflows = list(names().values())
        self.assertEqual(len(workflows), len(set(workflows)))


if __name__ == "__main__":
    unittest.main()
