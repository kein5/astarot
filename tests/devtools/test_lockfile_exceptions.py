"""What an exception in osv-scanner.toml, or an override in package.json, rests on, checked in the
lock files and manifests.

chrono (RUSTSEC-2026-0543) stays an exception after #879 only because Cargo keeps an unused
optional dependency in a lock file: no crate of this repository uses chrono, and the workspace's
lock file lists it as an optional dependency of serde_with that nothing turns on. These tests fail
when chrono comes back into the build, so that the exception does not hide it.

glob is not an exception: package.json overrides it to 14.0.6, the first release with the fix for
GHSA-qxr8-q827-836c, for the one package that asks for it, the Storybook plugin
@joshwooding/vite-plugin-react-docgen-typescript (development only). The plugin asks for glob ^13,
and no glob 13 release has the fix. npm keeps an override quietly after the package it is for has
gone, so a test fails once the plugin no longer asks for glob 13 (Storybook 11 no longer depends on
it): then the override goes.
"""
import json
from pathlib import Path
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
# The root Cargo workspace's one lock file (#1353).
CARGO_LOCK = ROOT / "Cargo.lock"
NPM_LOCK = ROOT / "package-lock.json"
PACKAGE_JSON = ROOT / "package.json"
DOCGEN_PLUGIN = "@joshwooding/vite-plugin-react-docgen-typescript"
# The first glob release with the fix for GHSA-qxr8-q827-836c.
GLOB_FIXED = (14, 0, 6)


def lock_files():
    return sorted(path for path in [CARGO_LOCK, *ROOT.glob("src-tauri/Cargo.lock"), *ROOT.glob("native/*/Cargo.lock")]
                  if path.is_file())


def manifests():
    return sorted(path for path in [ROOT / "src-tauri/Cargo.toml", *ROOT.glob("native/*/Cargo.toml")] if path.is_file())


def packages(lock):
    return tomllib.loads(lock.read_text(encoding="utf-8")).get("package", [])


def dependents(lock, name):
    """The packages of a lock file that depend on `name`."""
    return {package["name"] for package in packages(lock)
            if any(dependency.split(" ")[0] == name for dependency in package.get("dependencies", []))}


def asked_for(manifest):
    """Every crate a manifest names as a dependency, and every feature it turns on."""
    names = set()

    def tables(node):
        for key, value in node.items():
            if not isinstance(value, dict):
                continue
            if key in ("dependencies", "dev-dependencies", "build-dependencies"):
                yield value
            else:
                yield from tables(value)

    data = tomllib.loads(manifest.read_text(encoding="utf-8"))
    for table in tables(data):
        for crate, spec in table.items():
            names.add(crate)
            if isinstance(spec, dict):
                names.update(spec.get("features", []))
    for features in data.get("features", {}).values():
        names.update(features)
    return names


class ChronoStaysOutTests(unittest.TestCase):
    def test_only_the_workspaces_lock_file_lists_chrono_and_only_for_serde_with(self):
        self.assertEqual(lock_files(), [CARGO_LOCK], "the members keep no lock files of their own (#1353)")
        for lock in lock_files():
            with self.subTest(lock=str(lock.relative_to(ROOT))):
                if lock == CARGO_LOCK:
                    self.assertLessEqual(dependents(lock, "chrono"), {"serde_with"})
                else:
                    self.assertNotIn("chrono", {package["name"] for package in packages(lock)})

    def test_no_manifest_asks_for_chrono(self):
        # Neither as a dependency nor through a feature that turns it on (serde_with's
        # chrono_0_4, for one).
        for manifest in manifests():
            with self.subTest(manifest=str(manifest.relative_to(ROOT))):
                self.assertEqual({name for name in asked_for(manifest) if "chrono" in name}, set())


def version(text):
    """A release's numbers, without a pre-release part: "14.0.6" is (14, 0, 6)."""
    return tuple(int(part) for part in text.split("-")[0].split("."))


class GlobOverrideTests(unittest.TestCase):
    def setUp(self):
        self.packages = json.loads(NPM_LOCK.read_text(encoding="utf-8"))["packages"]
        self.overrides = json.loads(PACKAGE_JSON.read_text(encoding="utf-8")).get("overrides", {})

    def test_the_override_stays_only_while_the_docgen_plugin_asks_for_glob_13(self):
        plugin = self.packages.get(f"node_modules/{DOCGEN_PLUGIN}", {})
        asked = plugin.get("dependencies", {}).get("glob", "")
        self.assertTrue(asked.startswith("^13"), f"{DOCGEN_PLUGIN} no longer asks for glob 13 (it asks for "
                        f"{asked or 'nothing'}): remove its glob override from package.json")
        self.assertGreaterEqual(version(self.overrides[DOCGEN_PLUGIN]["glob"]), GLOB_FIXED)

    def test_every_glob_in_the_lock_file_has_the_fix(self):
        globs = {path: package["version"] for path, package in self.packages.items()
                 if path.rsplit("node_modules/", 1)[-1] == "glob"}
        for path, release in globs.items():
            self.assertGreaterEqual(version(release), GLOB_FIXED, path)


if __name__ == "__main__":
    unittest.main()
