"""tools/update_version.py: the app's version reaches Cargo.toml, Cargo.lock and package-lock.json."""
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import update_version  # noqa: E402

MANIFEST = """[package]
name = "app"
# package.json's version
version = "0.0.0"
edition = "2024"

[dependencies]
serde = { version = "1.0.0" }
"""
LOCK = """version = 4

[[package]]
name = "app"
version = "0.0.0"
dependencies = [
 "app-core",
]

[[package]]
name = "app-core"
version = "0.0.0"
"""
PACKAGE_LOCK = {
    "name": "app",
    "version": "0.6.0",
    "lockfileVersion": 3,
    "requires": True,
    "packages": {"": {"name": "app", "version": "0.6.0", "license": "MIT"},
                 "node_modules/dep": {"version": "1.0.0"}},
}


class UpdateVersionTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        (self.root / "src-tauri").mkdir()
        (self.root / "src-tauri/Cargo.toml").write_text(MANIFEST, encoding="utf-8")
        (self.root / "Cargo.lock").write_text(LOCK, encoding="utf-8")
        (self.root / "package-lock.json").write_text(json.dumps(PACKAGE_LOCK, indent=2) + "\n", encoding="utf-8")

    def tearDown(self):
        self.tmp.cleanup()

    def test_the_app_crate_and_its_lock_entry_take_the_version(self):
        update_version.update_cargo(str(self.root), "0.8.0-beta.1")
        manifest = (self.root / "src-tauri/Cargo.toml").read_text(encoding="utf-8")
        self.assertEqual(manifest, MANIFEST.replace('version = "0.0.0"', 'version = "0.8.0-beta.1"'))
        lock = (self.root / "Cargo.lock").read_text(encoding="utf-8")
        # Only the app's entry: the other members keep their own versions.
        self.assertEqual(lock, LOCK.replace('name = "app"\nversion = "0.0.0"', 'name = "app"\nversion = "0.8.0-beta.1"'))

    def test_package_lock_takes_the_version_in_both_places(self):
        update_version.update_package_lock(str(self.root), "0.7.0")
        lock = json.loads((self.root / "package-lock.json").read_text(encoding="utf-8"))
        self.assertEqual(lock["version"], "0.7.0")
        self.assertEqual(lock["packages"][""], {"name": "app", "version": "0.7.0", "license": "MIT"})
        self.assertEqual(lock["packages"]["node_modules/dep"], {"version": "1.0.0"})
        self.assertTrue((self.root / "package-lock.json").read_text(encoding="utf-8").endswith("}\n"))

    def test_files_that_already_hold_the_version_are_not_written(self):
        update_version.update_cargo(str(self.root), "0.7.0")
        update_version.update_package_lock(str(self.root), "0.7.0")
        files = [self.root / "src-tauri/Cargo.toml", self.root / "Cargo.lock", self.root / "package-lock.json"]
        for path in files:
            os.utime(path, ns=(0, 0))
        update_version.update_cargo(str(self.root), "0.7.0")
        update_version.update_package_lock(str(self.root), "0.7.0")
        # An unchanged Cargo.toml keeps its time, so a build after `npm run dev` compiles nothing again.
        self.assertEqual([path.stat().st_mtime_ns for path in files], [0, 0, 0])

    def test_a_lock_without_the_app_entry_stops_the_update_before_any_write(self):
        lock = LOCK.replace('name = "app"\n', 'name = "other"\n')
        (self.root / "Cargo.lock").write_text(lock, encoding="utf-8")
        with self.assertRaises(SystemExit):
            update_version.update_cargo(str(self.root), "0.7.0")
        # Cargo.toml keeps its version too: a run after the lock file is repaired starts from both as they were.
        self.assertEqual((self.root / "src-tauri/Cargo.toml").read_text(encoding="utf-8"), MANIFEST)
        self.assertEqual((self.root / "Cargo.lock").read_text(encoding="utf-8"), lock)

    def test_the_repository_package_lock_keeps_npm_layout(self):
        # A run with the version it already holds must leave npm's file as npm wrote it.
        text = (ROOT / "package-lock.json").read_text(encoding="utf-8")
        self.assertEqual(json.dumps(json.loads(text), indent=2, ensure_ascii=False) + "\n", text)


if __name__ == "__main__":
    unittest.main()
