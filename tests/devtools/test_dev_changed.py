"""`tools/dev.py check --changed` picks the scopes that the changed files can fail."""
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import posixpath
import re
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
LIGHT = ("tooling", "text", "lint")


def load():
    spec = importlib.util.spec_from_file_location("vox_dev_changed", ROOT / "tools/dev.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


class ScopesOfAPath(unittest.TestCase):
    def setUp(self):
        self.dev = load()

    def test_each_kind_of_file_brings_in_its_scopes(self):
        for path, scopes in {
            "native/core/src/lib.rs": {"rust", "rustdoc"},
            "native/ops/data/translation_models.json": {"rust"},
            "native/ui/Cargo.toml": {"rust", "rustdoc", "crates"},
            "native/source-bridge/main.c": set(),
            # The light checks run its tests.
            "tools/text-gates/src/main.rs": {"rustdoc"},
            "Cargo.lock": {"rust", "rustdoc", "crates"},
            "deny.toml": {"crates"},
            "locales/ja.yml": {"rust"},
            "tools/build_linux.py": set(),
            "tools/check_site_links.mjs": {"ui"},
            ".github/workflows/release.yml": {"workflows"},
            ".github/dependabot.yml": {"workflows"},
            "mise.toml": {"ui", "rust", "rustdoc", "workflows", "crates", "hooks"},
            "NOTICE.md": {"rust"},
            "DESIGN.md": {"rust"},
            "native/core/README.md": set(),
            "hk.pkl": {"hooks"},
            "site/ja/index.mdx": set(),
        }.items():
            with self.subTest(path=path):
                self.assertEqual(self.dev.scopes_for(path), scopes)

    def test_a_file_the_rust_sources_name_brings_in_the_rust_scope(self):
        # "../../NOTICE.md" and the like: from the file (include_str!) or from the crate's folder.
        for source in (ROOT / "native").glob("*/**/*.rs"):
            here = source.relative_to(ROOT).as_posix()
            crate = "/".join(here.split("/")[:2])
            for literal in re.findall(r'"(/?(?:\.\./)+[^"\n]+)"', source.read_text(encoding="utf-8")):
                for folder in (crate, posixpath.dirname(here)):
                    path = posixpath.normpath(posixpath.join(folder, literal.lstrip("/")))
                    if path.startswith(("native", "..", ".")) or not (ROOT / path).exists():
                        continue
                    path += "/" if (ROOT / path).is_dir() else ""
                    with self.subTest(source=here, path=path):
                        self.assertIn("rust", self.dev.scopes_for(path), "add it to RUST_READS in tools/dev.py")


class ChangedFiles(unittest.TestCase):
    def setUp(self):
        self.dev = load()
        folder = tempfile.TemporaryDirectory(prefix="vox dev changed ")
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.git("init", "--quiet", "--initial-branch", "main")
        self.write("native/core/src/old.rs", "README.md", "tools/a.py")
        self.commit("base")
        self.git("branch", "base")

    def git(self, *args):
        # The user's Git settings (signing, hooks) stay out of the repository made here.
        env = {**{key: value for key, value in os.environ.items() if key not in self.dev.GIT_LOCATION},
               "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
                       cwd=self.root, env=env, check=True, capture_output=True)

    def write(self, *paths):
        for path in paths:
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_text("x\n", encoding="utf-8")

    def commit(self, message):
        self.git("add", "--all")
        self.git("commit", "--quiet", "-m", message)

    def plan(self, *extra):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            code = self.dev.main(["check", "--changed", "--base", "base", "--dry-run", *extra], root=self.root)
        self.assertEqual(code, 0, output.getvalue())
        return output.getvalue()

    def test_without_a_change_the_light_checks_run(self):
        output = self.plan()
        self.assertIn("0 changed files", output)
        self.assertIn("[Ruff]", output)
        self.assertNotIn("[voice pytest]", output)
        self.assertNotIn("[new commits]", output)

    def test_any_change_runs_the_scopes_that_read_files_all_over_the_repository(self):
        # A page of the guide, which tests/voice (test_support_matrix.py) and the reference check read.
        self.write("site/ja/guide/support.md")
        output = self.plan()
        for step in ("[Ruff]", "[voice pytest]", "[lychee]", "[Document references]"):
            self.assertIn(step, output)
        self.assertNotIn("[Cargo check]", output)

    def test_committed_changed_new_and_deleted_files_count(self):
        self.write("tools/b.py")
        self.commit("feat: b")
        (self.root / "native/core/src/old.rs").unlink()
        (self.root / "README.md").write_text("changed\n", encoding="utf-8")
        self.write("hk.pkl")
        output = self.plan()
        self.assertIn("4 changed files since base", output)
        for line in ("  rust: native/core/src/old.rs", "  hooks: hk.pkl", "  commits: 1 new"):
            self.assertIn(line, output)
        self.assertIn("[new commits] cog check", output)

    def test_changed_takes_the_place_of_a_scope(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            self.dev.parser().parse_args(["check", "--changed", "--scope", "all"])


if __name__ == "__main__":
    unittest.main()
