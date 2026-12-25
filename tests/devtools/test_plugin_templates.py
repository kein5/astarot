"""Verify that the minimal Rust and Go plugin templates keep valid manifests and dictionary hashes."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
TEMPLATES = ROOT / "docs/internals/plugin-templates"


class PluginTemplateTests(unittest.TestCase):
    def test_template_manifests_match_bundled_dict_sha256_and_forbid_secret_types(self):
        for name in ("rust-prefix", "go-prefix"):
            folder = TEMPLATES / name
            manifest_path = folder / "plugin.json.example"
            self.assertTrue(manifest_path.is_file(), f"missing {manifest_path}")
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            self.assertEqual(manifest["protocol"], 2, name)
            self.assertEqual(manifest["kind"], "text.final", name)
            self.assertGreaterEqual(len(manifest["nodes"]), 1, name)
            for node in manifest["nodes"]:
                for param in node.get("params", []):
                    self.assertIn(
                        param["type"],
                        ("string", "int", "float", "bool", "select"),
                        f"{name}: disallowed param type {param['type']}",
                    )
            self.assertGreaterEqual(len(manifest["files"]), 1, name)
            for entry in manifest["files"]:
                target = folder / entry["path"]
                self.assertTrue(target.is_file(), f"{name}: missing bundled file {entry['path']}")
                actual = hashlib.sha256(target.read_bytes()).hexdigest()
                self.assertEqual(actual, entry["sha256"], f"{name}: hash mismatch for {entry['path']}")


if __name__ == "__main__":
    unittest.main()
