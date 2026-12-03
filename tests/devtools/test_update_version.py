"""tools/update_version.py: the app's version reaches tauri.conf.json, Cargo.toml, Cargo.lock,
package-lock.json and pyproject.toml, all of them or none."""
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
PYPROJECT = '[project]\nname = "app"\nversion = "0.6.0"\n'


class UpdateVersionTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        (self.root / "src-tauri").mkdir()
        (self.root / "src-tauri/tauri.conf.json").write_text(json.dumps({"version": "0.6.0"}, indent=4) + "\n",
                                                             encoding="utf-8")
        (self.root / "src-tauri/Cargo.toml").write_text(MANIFEST, encoding="utf-8")
        (self.root / "Cargo.lock").write_text(LOCK, encoding="utf-8")
        (self.root / "package-lock.json").write_text(json.dumps(PACKAGE_LOCK, indent=2) + "\n", encoding="utf-8")
        (self.root / "pyproject.toml").write_text(PYPROJECT, encoding="utf-8")
        self.files = [self.root / name for name in ("src-tauri/tauri.conf.json", "src-tauri/Cargo.toml", "Cargo.lock",
                                                    "package-lock.json", "pyproject.toml")]

    def tearDown(self):
        self.tmp.cleanup()

    def update(self, version):
        return update_version.write_files(update_version.version_files(str(self.root), version))

    def texts(self):
        return [path.read_text(encoding="utf-8") for path in self.files]

    def test_the_app_crate_and_its_lock_entry_take_the_version(self):
        self.update("0.8.0-beta.1")
        manifest = (self.root / "src-tauri/Cargo.toml").read_text(encoding="utf-8")
        self.assertEqual(manifest, MANIFEST.replace('version = "0.0.0"', 'version = "0.8.0-beta.1"'))
        lock = (self.root / "Cargo.lock").read_text(encoding="utf-8")
        # Only the app's entry: the other members keep their own versions.
        self.assertEqual(lock, LOCK.replace('name = "app"\nversion = "0.0.0"', 'name = "app"\nversion = "0.8.0-beta.1"'))
        conf = json.loads((self.root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        self.assertEqual(conf, {"version": "0.8.0-beta.1"})
        self.assertIn('version = "0.8.0-beta.1"', (self.root / "pyproject.toml").read_text(encoding="utf-8"))

    def test_package_lock_takes_the_version_in_both_places(self):
        self.update("0.7.0")
        lock = json.loads((self.root / "package-lock.json").read_text(encoding="utf-8"))
        self.assertEqual(lock["version"], "0.7.0")
        self.assertEqual(lock["packages"][""], {"name": "app", "version": "0.7.0", "license": "MIT"})
        self.assertEqual(lock["packages"]["node_modules/dep"], {"version": "1.0.0"})
        self.assertTrue((self.root / "package-lock.json").read_text(encoding="utf-8").endswith("}\n"))

    def test_files_that_already_hold_the_version_are_not_written(self):
        self.assertEqual(len(self.update("0.7.0")), 5)
        for path in self.files:
            os.utime(path, ns=(0, 0))
        # An unchanged Cargo.toml keeps its time, so a build after `npm run dev` compiles nothing again.
        self.assertEqual(self.update("0.7.0"), [])
        self.assertEqual([path.stat().st_mtime_ns for path in self.files], [0] * 5)

    def test_a_lock_without_the_app_entry_stops_the_update_before_any_write(self):
        (self.root / "Cargo.lock").write_text(LOCK.replace('name = "app"\n', 'name = "other"\n'), encoding="utf-8")
        before = self.texts()
        with self.assertRaises(SystemExit):
            self.update("0.7.0")
        # tauri.conf.json, read first, keeps its version too: a run after the repair starts from all as they were.
        self.assertEqual(self.texts(), before)

    def test_an_unreadable_package_lock_stops_the_update_before_any_write(self):
        (self.root / "package-lock.json").write_text('{"version": ', encoding="utf-8")
        before = self.texts()
        with self.assertRaises(ValueError):
            self.update("0.7.0")
        # The Cargo pair, worked out before package-lock.json, is not written either.
        self.assertEqual(self.texts(), before)

    def test_the_repository_json_files_keep_their_layout(self):
        # A run with the version they already hold must leave them byte for byte: package-lock.json
        # as npm writes it, tauri.conf.json as this tool always has.
        for name, indent in (("package-lock.json", 2), ("src-tauri/tauri.conf.json", 4)):
            with self.subTest(name=name):
                text = (ROOT / name).read_text(encoding="utf-8")
                self.assertEqual(json.dumps(json.loads(text), indent=indent, ensure_ascii=False) + "\n", text)


if __name__ == "__main__":
    unittest.main()
