"""Verify that the official Rust and Go plugin samples keep valid manifests and bundled file hashes."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
TEMPLATES = ROOT / "docs/internals/plugin-templates"
SAMPLES = ("rust-prefix", "rust-multi-tools", "go-prefix")


class PluginTemplateTests(unittest.TestCase):
    def test_template_manifests_match_bundled_file_sha256_and_forbid_secret_types(self):
        seen_param_types = set()
        seen_node_kinds = set()
        for name in SAMPLES:
            folder = TEMPLATES / name
            manifest_path = folder / "plugin.json.example"
            self.assertTrue(manifest_path.is_file(), f"missing {manifest_path}")
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            self.assertEqual(manifest["protocol"], 2, name)
            self.assertIn(manifest["kind"], ("text.final", "text.sink"), name)
            self.assertGreaterEqual(len(manifest["nodes"]), 1, name)
            for node in manifest["nodes"]:
                seen_node_kinds.add(node["kind"])
                self.assertIn(node["kind"], ("text.final", "text.sink"), name)
                for param in node.get("params", []):
                    seen_param_types.add(param["type"])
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

        # Across the official samples, all five non-secret parameter types and both node kinds are demonstrated.
        self.assertEqual(seen_param_types, {"string", "int", "float", "bool", "select"})
        self.assertEqual(seen_node_kinds, {"text.final", "text.sink"})


if __name__ == "__main__":
    unittest.main()
