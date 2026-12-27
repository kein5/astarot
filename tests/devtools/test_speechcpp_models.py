"""tools/speechcpp_models.py keeps the revision the snapshot pins for a name whose files are
unchanged (#556): speech.cpp 0.11.4 moved six recognizers to revisions that change only their
model cards, and the app publishes a download in <root>/<id>/<revision>/."""
import copy
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import speechcpp_models  # noqa: E402

OLD, NEW = "a" * 40, "b" * 40


def model(name, revision, sha256="c" * 64, size=10, repository="owner/repo"):
    return {"name": name, "repository": repository, "revision": revision, "task": "recognition",
            "languages": ["ja"], "start": [], "type": "q8_0",
            "files": [{"type": "q8_0", "file": "model.gguf", "size": size, "sha256": sha256}]}


def snapshot(*models):
    return {"version": "0.11.4", "models": list(models)}


class KeepRevisions(unittest.TestCase):
    def kept(self, new, old):
        return speechcpp_models.keep_revisions(snapshot(new), snapshot(old))["models"][0]["revision"]

    def test_the_same_files_keep_the_pinned_revision(self):
        self.assertEqual(self.kept(model("m", NEW), model("m", OLD)), OLD)

    def test_a_changed_file_takes_the_new_revision(self):
        self.assertEqual(self.kept(model("m", NEW, sha256="d" * 64), model("m", OLD)), NEW)
        self.assertEqual(self.kept(model("m", NEW, size=11), model("m", OLD)), NEW)

    def test_the_same_files_in_another_order_keep_the_pinned_revision(self):
        old, new = model("m", OLD), model("m", NEW)
        f16 = {"type": "f16", "file": "model-f16.gguf", "size": 20, "sha256": "e" * 64}
        old["files"].append(dict(f16))
        new["files"].insert(0, dict(f16))
        self.assertEqual(self.kept(new, old), OLD)

    def test_another_file_type_takes_the_new_revision(self):
        new = model("m", NEW)
        new["files"].append({"type": "f16", "file": "model-f16.gguf", "size": 20, "sha256": "e" * 64})
        self.assertEqual(self.kept(new, model("m", OLD)), NEW)

    def test_another_repository_takes_the_new_revision(self):
        self.assertEqual(self.kept(model("m", NEW, repository="owner/other"), model("m", OLD)), NEW)

    def test_a_new_name_takes_speech_cpps_revision(self):
        self.assertEqual(self.kept(model("new", NEW), model("m", OLD)), NEW)
        result = speechcpp_models.keep_revisions(snapshot(model("m", NEW)), None)
        self.assertEqual(result["models"][0]["revision"], NEW)

    def test_a_snapshot_that_is_not_well_formed_is_not_overwritten(self):
        data = json.dumps(snapshot(model("m", NEW)))
        for broken in ("{}", '{"version": "0.11.2", "models": []}', "[]", "null"):
            with tempfile.TemporaryDirectory() as folder:
                out, given = Path(folder) / "speechcpp_models.json", Path(folder) / "speech.json"
                out.write_text(broken, encoding="utf-8")
                given.write_text(data, encoding="utf-8")
                with mock.patch.object(speechcpp_models, "OUTPUT", out), \
                        mock.patch.object(speechcpp_models, "bundled_version", return_value="0.11.4"):
                    with self.assertRaises(ValueError):
                        speechcpp_models.main(["--json", str(given)])
                self.assertEqual(out.read_text(encoding="utf-8"), broken)

    def test_each_offered_recognizer_is_pinned_at_its_reviewed_revision(self):
        # The license review (licenses/speechcpp-models/NOTICE.md) names the repository and revision
        # it was made against; a pin the tool kept or took must be the one reviewed.
        ledger = {}
        for line in (ROOT / "licenses/speechcpp-models/NOTICE.md").read_text(encoding="utf-8").splitlines():
            cells = [cell.strip() for cell in line.split("|")]
            if len(cells) > 4 and cells[1].startswith("`") and " @ `" in cells[3]:
                repository = cells[3].split("](https://huggingface.co/", 1)[1].split("/tree/", 1)[0]
                ledger[cells[1].strip("`")] = (repository, cells[3].rsplit(" @ `", 1)[1].rstrip("`"))
        offered = json.loads((ROOT / "native/ops/data/speechcpp_asr.json").read_text(encoding="utf-8"))["offers"]
        pinned = {m["name"]: (m["repository"], m["revision"]) for m in speechcpp_models.current()["models"]}
        self.assertTrue(offered)
        for offer in offered:
            self.assertEqual(pinned[offer["name"]], ledger.get(offer["name"]), offer["name"])

    def test_a_refresh_keeps_both_haas_versions_and_only_reviewed_recognizers_are_offered(self):
        data = snapshot(model("haas-ja-v1.0", OLD), model("haas-ja-v1.5", NEW))
        result = speechcpp_models.normalize(data, data["version"])
        self.assertEqual(result, data)
        names = {m["name"] for m in speechcpp_models.current()["models"] if m["task"] == "recognition"}
        offers = json.loads((ROOT / "native/ops/data/speechcpp_asr.json").read_text(encoding="utf-8"))["offers"]
        offered = {row["name"] for row in offers}
        self.assertTrue({"haas-ja-v1.0", "haas-ja-v1.5"} <= offered)
        self.assertEqual(names - offered, {
            "klab-asr-v1.0", "haas-ja-v1.0-dialogue",
            "nemotron-3.5-asr-streaming-0.6b", "nemotron-3.5-asr-streaming-0.6b-ja-dialogue",
        })

    def test_a_refresh_leaves_turn_taking_out_of_the_snapshot(self):
        recognizer = model("haas-ja-v1.5", OLD)
        vap = dict(model("vap-large-jp-kyoto", NEW), task="turn_taking")
        data = snapshot(recognizer, vap)
        self.assertEqual(speechcpp_models.normalize(data, data["version"]), snapshot(recognizer))

    def test_a_refresh_omits_both_zonos3_small_files_pending_review(self):
        recognizer = model("haas-ja-v1.5", OLD)
        voice = dict(model("irodori-tts", OLD), task="synthesis")
        data = snapshot(recognizer, model("zonos3-small-asr", NEW), voice,
                        dict(model("zonos3-small-tts", NEW), task="synthesis"))
        self.assertEqual(speechcpp_models.normalize(data, data["version"]), snapshot(recognizer, voice))

    def test_the_snapshot_is_the_one_of_the_bundled_release(self):
        # A new speech.cpp release needs its own `speech models --json` (tools/speechcpp_models.py).
        self.assertEqual(speechcpp_models.current()["version"], speechcpp_models.bundled_version())

    def test_the_written_snapshot_is_what_the_check_accepts(self):
        current = speechcpp_models.current()
        normalized = speechcpp_models.normalize(copy.deepcopy(current), current["version"])
        kept = speechcpp_models.keep_revisions(normalized, current)
        self.assertEqual(speechcpp_models.render(kept), speechcpp_models.OUTPUT.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
