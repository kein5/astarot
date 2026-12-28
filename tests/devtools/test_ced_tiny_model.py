"""tools/ced_tiny_model.py: the pinned CED-Tiny ONNX model is checked before it is staged."""
import hashlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import app_resources  # noqa: E402
import ced_tiny_model as cm  # noqa: E402

MODEL = b"fake ced-tiny onnx bytes"
MODEL_SHA = hashlib.sha256(MODEL).hexdigest()


class CedTinyModelTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_pin_uses_fixed_huggingface_revision_and_sha256(self):
        self.assertTrue(cm.url().startswith("https://huggingface.co/mispeech/ced-tiny/resolve/"))
        self.assertIn(cm.REVISION, cm.url())
        self.assertEqual(len(cm.REVISION), 40)
        self.assertEqual(len(cm.MODEL_SHA256), 64)
        self.assertGreater(cm.MODEL_SIZE, 0)
        for notice in cm.NOTICES:
            self.assertTrue((cm.NOTICE_SOURCE / notice).is_file(), notice)

    def test_a_checked_model_is_staged_with_its_apache_notices_and_manifest(self):
        src = self.dir / "model.onnx"
        src.write_bytes(MODEL)
        with mock.patch.object(cm, "MODEL_SIZE", len(MODEL)), mock.patch.object(cm, "MODEL_SHA256", MODEL_SHA):
            record = cm.stage(src, self.dir / "out")
            self.assertEqual(cm.check(self.dir / "out"), [])
        self.assertEqual(record["license"], "Apache-2.0")
        self.assertEqual(record["revision"], cm.REVISION)
        self.assertEqual(
            sorted(p.name for p in (self.dir / "out").iterdir()),
            ["LICENSE-2.0.txt", "NOTICE.md", "model.json", "model.onnx"],
        )
        self.assertEqual(json.loads((self.dir / "out/model.json").read_text())["sha256"], MODEL_SHA)

        # The app's _internal carries the model at this path.
        build = self.dir
        (build / "ced-tiny").mkdir()
        (build / "ced-tiny/model.onnx").write_bytes(MODEL)
        names = {target for _, target in app_resources.pairs("windows", build, ROOT)}
        self.assertIn("build/ced-tiny/model.onnx", names)

    def test_a_model_that_differs_from_the_pin_is_refused(self):
        src = self.dir / "model.onnx"
        src.write_bytes(b"corrupted")
        with mock.patch.object(cm, "MODEL_SIZE", len(MODEL)), mock.patch.object(cm, "MODEL_SHA256", MODEL_SHA):
            with self.assertRaises(SystemExit):
                cm.stage(src, self.dir / "out")
        self.assertFalse((self.dir / "out").exists())

    def test_a_download_that_differs_from_the_pin_is_refused(self):
        def opener(url, timeout):
            self.assertEqual(url, cm.url())
            return io.BytesIO(b"wrong bytes")

        with self.assertRaises(SystemExit):
            cm.download_model(self.dir / "model.onnx", opener=opener)
        self.assertFalse((self.dir / "model.onnx").exists())

    def test_ensure_keeps_verified_folder_and_reuses_cached_archive(self):
        downloads = []

        def opener(url, timeout):
            downloads.append(url)
            return io.BytesIO(MODEL)

        kept = self.dir / "cache" / cm.archive_name()
        with mock.patch.object(cm, "MODEL_SIZE", len(MODEL)), mock.patch.object(cm, "MODEL_SHA256", MODEL_SHA):
            record = cm.ensure(self.dir / "out", archive=kept, opener=opener)
            self.assertEqual(record["sha256"], MODEL_SHA)
            self.assertEqual(downloads, [cm.url()])
            self.assertTrue(kept.is_file())
            # Already verified: nothing downloaded again.
            cm.ensure(self.dir / "out", archive=kept, opener=opener)
            self.assertEqual(downloads, [cm.url()])
            # Damaged output is restored from cache without network.
            (self.dir / "out/model.onnx").write_bytes(b"damaged")
            cm.ensure(self.dir / "out", archive=kept, download=False, opener=opener)
            self.assertEqual(downloads, [cm.url()])
            self.assertEqual(cm.check(self.dir / "out"), [])
            for invalid in (b"{", b"[]", b"\xff"):
                with self.subTest(invalid=invalid):
                    (self.dir / "out/model.json").write_bytes(invalid)
                    self.assertTrue(cm.check(self.dir / "out"))
                    cm.ensure(self.dir / "out", archive=kept, download=False, opener=opener)
                    self.assertEqual(cm.check(self.dir / "out"), [])
                    self.assertEqual(downloads, [cm.url()])
            # Missing cache with download=False fails.
            with self.assertRaises(SystemExit):
                cm.ensure(self.dir / "elsewhere", archive=self.dir / "missing.onnx", download=False)

    def test_build_scripts_stage_ced_tiny(self):
        for name in ("tools/build.bat", "tools/build_linux.py"):
            source = (ROOT / name).read_text(encoding="utf-8")
            self.assertTrue("ced_tiny_model.py fetch" in source or "ensure_ced_tiny" in source, name)

    def test_a_staged_folder_without_its_record_is_incomplete(self):
        self.assertEqual(cm.check(self.dir), ["model.json"])


if __name__ == "__main__":
    unittest.main()
