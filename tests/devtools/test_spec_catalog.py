"""The functional specification's reference tables match the code, in the bilingual form."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock


ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools/spec_catalog.py"
BILINGUAL = ROOT / "tools/bilingual_docs.py"


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def load_catalog():
    return load(SCRIPT, "spec_catalog_under_test")


def write_into(module, out):
    printed = io.StringIO()
    with mock.patch.object(module, "OUT", out), mock.patch.object(sys, "argv", ["spec_catalog.py", "--write"]), \
            contextlib.redirect_stdout(printed):
        code = module.main()
    return code, printed.getvalue()


def versions(text):
    """The English and the Japanese version of a list, split at the divider."""
    english, japanese = text.split("\n---\n", 1)
    return english, japanese


def first_cells(text):
    """The first cell of each table row."""
    return [line.split(" | ", 1)[0] for line in text.splitlines() if line.startswith("| `")]


class SpecCatalogTests(unittest.TestCase):
    def test_reference_tables_are_current(self):
        run = subprocess.run([sys.executable, str(SCRIPT), "--check"], cwd=ROOT,
                             capture_output=True, text=True, timeout=60)
        self.assertEqual(run.returncode, 0, run.stderr or run.stdout)

    def test_both_versions_list_the_same_entries(self):
        reference = ROOT / "docs/spec/reference"
        for name, english_heading, japanese_heading in (
                ("ipc-endpoints.md", "## Requests", "## 要求"),
                ("error-codes.md", "## Codes", "## コード"),
                ("config-keys.md", "## Keys saved in config.json", "## config.jsonに保存するキー")):
            english, japanese = versions((reference / name).read_text(encoding="utf-8"))
            self.assertIn(english_heading, english, name)
            self.assertIn(japanese_heading, japanese, name)
            self.assertGreater(len(first_cells(english)), 10, name)
            self.assertEqual(first_cells(english), first_cells(japanese), name)

    def test_every_list_takes_the_bilingual_form(self):
        # The English version first with a link to the Japanese title, the divider, then the
        # Japanese version with the same headings (tools/bilingual_docs.py).
        module = load_catalog()
        bilingual = load(BILINGUAL, "bilingual_docs_for_spec_catalog")
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for name, render in module.CATALOGS.items():
                path = f"docs/spec/reference/{name}"
                self.assertNotIn(path, bilingual.EXEMPT)
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(render(), encoding="utf-8")
                errors = []
                bilingual.check_file(root, path, errors)
                self.assertEqual(errors, [], name)

    def test_every_key_of_the_core_has_its_check_read(self):
        module = load_catalog()
        checks = module.schema_checks()
        keys = [entry["key"] for entry in module.core_catalog()["config"]]
        self.assertGreater(len(keys), 150)
        self.assertEqual(sorted(set(keys) - set(checks)), [])

    def test_settings_include_field_docs_and_separate_credentials(self):
        module = load_catalog()
        english, japanese = versions(module.render_config())
        for text, heading, runtime in (
                (english, "## Keys in the OS credential store", "## Keys not saved"),
                (japanese, "## OSの資格情報ストアに保存するキー", "## 保存しないキー")):
            saved, rest = text.split(heading)
            credentials, live = rest.split(runtime)
            self.assertIn("| `ENABLE_FOREGROUND` | `bool` |", saved)
            self.assertIn("The main window stays above the others.", saved)
            self.assertIn("whether with the translation.", saved)
            self.assertIn("| `VERSION` | `String` |", live)
            self.assertNotIn("| `AUTH_KEYS` |", saved)
            self.assertIn("| `AUTH_KEYS` | `AuthKeys` |", credentials)

    def test_missing_field_stops_generation(self):
        module = load_catalog()
        fields = module.setting_fields()
        del fields["VERSION"]
        with mock.patch.object(module, "setting_fields", return_value=fields):
            with self.assertRaisesRegex(ValueError, "typed.rs.*VERSION"):
                module.render_config()

    def test_a_wrong_entry_among_the_unsent_requests_stops_generation(self):
        module = load_catalog()
        requests = {entry["endpoint"] for entry in module.core_catalog()["endpoints"]}
        relayed = "/run/vr_panel_tooltip"
        cases = {
            "is no request of the core": ("legacy", ["/run/no_such_request"]),
            "is listed twice": ("legacy", ["/run/export_vocabulary", "/run/export_vocabulary"]),
            f"{relayed}: the class": ("legacy", [relayed]),
            "/run/export_vocabulary: the class": ("relay", ["/run/export_vocabulary"]),
            "/set/data/ui_scaling is named by a CPUI screen": ("planned", ["/set/data/ui_scaling"]),
            "/run/stop_voice is named by a CPUI screen": ("planned", ["/run/stop_voice"]),
        }
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "unsent_endpoints.toml"
            with mock.patch.object(module, "UNSENT", path):
                for message, (name, endpoints) in cases.items():
                    path.write_text(f'[[group]]\nclass = "{name}"\nendpoints = {json.dumps(endpoints)}\n'
                                    'reason = "a"\nreason_ja = "b"\n', encoding="utf-8")
                    with self.assertRaisesRegex(ValueError, message):
                        module.unsent_requests(requests)

    def test_the_checks_of_common_forms_are_put_in_words(self):
        module = load_catalog()
        cases = {
            "": ("", ""),
            "b()": ("bool", "bool"),
            "plain(Ty::Num)": ("number", "number"),
            "int_in(0, 30)": ("int (0 to 30)", "int（0〜30）"),
            'one_of("SELECTABLE_UI_LANGUAGE_LIST")': ("str (one of `SELECTABLE_UI_LANGUAGE_LIST`)",
                                                      "str（`SELECTABLE_UI_LANGUAGE_LIST`のどれか）"),
            'in_populated("SELECTABLE_OPENAI_MODEL_LIST")': (
                "str or null (one of `SELECTABLE_OPENAI_MODEL_LIST`, not checked while the list is empty)",
                "str か null（`SELECTABLE_OPENAI_MODEL_LIST`のどれか。一覧が空なら問わない）"),
            "managed(Ty::Str, false, |v, _| valid_saved_api_url(v))": ("str, validated by `valid_saved_api_url`",
                                                                       "str、検証 `valid_saved_api_url`"),
            "managed(Ty::Str, true, |v, ctx| { ctx.list(x).contains(v) })": ("str or null, custom validation",
                                                                             "str か null、独自の検証"),
            "managed(Ty::Dict, false, ocr_region)": ("dict, validated by `ocr_region`", "dict、検証 `ocr_region`"),
            "validated(|v, _| voice_settings::load_direct(v))": ("validated by `voice_settings::load_direct`",
                                                                  "検証 `voice_settings::load_direct`"),
            'overlay_log("OVERLAY_SMALL_LOG_SETTINGS")': ("validated by `overlay_log`", "検証 `overlay_log`"),
        }
        for expression, (english, japanese) in cases.items():
            self.assertEqual(module.describe_check(expression, "en"), english, expression)
            self.assertEqual(module.describe_check(expression, "ja"), japanese, expression)

    def test_write_uses_lf_and_skips_current_tables(self):
        module = load_catalog()
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "reference"
            code, printed = write_into(module, out)
            self.assertEqual(code, 0)
            self.assertEqual(printed.count("wrote "), len(module.CATALOGS))
            for name in module.CATALOGS:
                self.assertNotIn(b"\r\n", (out / name).read_bytes(), name)

            # A second run with nothing changed leaves the files alone.
            code, printed = write_into(module, out)
            self.assertEqual((code, printed), (0, ""))

            # A stale table is rewritten; the others are not touched.
            stale = out / "config-keys.md"
            stale.write_text("old\n", encoding="utf-8")
            code, printed = write_into(module, out)
            self.assertEqual(code, 0)
            self.assertEqual(printed.strip(), f"wrote {stale}")
            self.assertEqual(stale.read_text(encoding="utf-8"), module.CATALOGS["config-keys.md"]())


if __name__ == "__main__":
    unittest.main()
