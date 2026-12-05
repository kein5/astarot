"""tools/pipeline_latency_real.py, the hand measurement on real models (#738): the checks it makes
before a measurement goes to Bencher, and how `send` hands the key over. No model, GPU or
network is used; the measurement itself and the Bencher CLI are stood in for."""
import hashlib
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import pipeline_latency_real as real  # noqa: E402

DOC = ROOT / "docs/internals/pipeline-latency-tracking.md"


def quiet_summary(counted=40, load=(0.4, 0.6), usage=(None, None)):
    return {
        "summary": True, "clips": 60, "split_utterances": 60 - counted,
        "speech_after_end_ms": {"n": counted, "p50": 900.0, "p95": 1100.0, "max": 1200.0},
        "load_average": {"start": [load[0], 0.5, 0.5] if load[0] is not None else None,
                         "end": [load[1], 0.5, 0.5] if load[1] is not None else None},
        "cpu_usage": {"start": usage[0], "end": usage[1]},
    }


def full_bmf(value=1.0):
    return {name: {measure: {"value": value} for measure in real.MEASURES} for name in real.BENCHMARKS}


def measurement(**changes):
    kept = {"testbed": "cachyos-9950x3d-rtx4080super", "commit": "a" * 40, "clean": True, "on_default_branch": True,
            "platform": "linux", "device": "Vulkan0", "device_description": "GPU", "runs": 10,
            "bencher_version": "0.6.17", "measured_at": "20261203T000000Z", "summary": quiet_summary()}
    kept.update(changes)
    return kept


class TestbedTests(unittest.TestCase):
    def test_the_documented_testbeds_are_accepted(self):
        for name in ("cachyos-9950x3d-rtx4080super", "win11-i7-1255u-rtx3060ti"):
            real.check_testbed(name)

    def test_ci_testbeds_and_other_shapes_are_refused(self):
        # CI's names would mix the values; a GPU alone hides the CPU the translation runs on.
        for name in ("ubuntu-latest", "windows-latest", "rtx4080super", "linux-rtx4080super",
                     "CachyOS-9950X3D-RTX4080S", "my_pc-cpu-gpu", "a b-c-d", ""):
            with self.subTest(name=name), self.assertRaises(real.ToolError):
                real.check_testbed(name)


class SourcesTests(unittest.TestCase):
    """The values the tool keeps equal to other files of the repository."""

    def test_quiet_lines_are_the_ones_of_machine_load(self):
        text = (ROOT / "native/core/tests/machine_load.rs").read_text(encoding="utf-8")
        load = re.search(r"pub const QUIET_LOAD_AVERAGE: f64 = ([\d.]+);", text).group(1)
        usage = re.search(r"pub const QUIET_CPU_USAGE: f64 = ([\d.]+);", text).group(1)
        self.assertEqual((float(load), float(usage)), (real.QUIET_LOAD_AVERAGE, real.QUIET_CPU_USAGE))

    def test_the_document_lists_the_same_inputs_in_both_languages(self):
        # Each version of the document has one block of `<sha256>  <file>` lines.
        blocks = re.findall(r"```\n((?:[0-9a-f]{64}  \S+\n)+)```", DOC.read_text(encoding="utf-8"))
        self.assertEqual(len(blocks), 2, "one list in the English version and one in the Japanese")
        for block in blocks:
            listed = {name: digest for digest, name in (line.split("  ") for line in block.splitlines())}
            self.assertEqual(listed, real.INPUTS)

    def test_the_bencher_version_is_the_one_ci_uses(self):
        self.assertRegex(real.pinned_bencher_version(), r"^\d+\.\d+\.\d+$")
        with tempfile.TemporaryDirectory() as folder:
            workflow = Path(folder) / ".github/workflows/pipeline-latency.yml"
            workflow.parent.mkdir(parents=True)
            workflow.write_text("      - uses: bencherdev/bencher@" + "b" * 40 + " # v1.2.3\n", encoding="utf-8")
            self.assertEqual(real.pinned_bencher_version(Path(folder)), "1.2.3")
            workflow.write_text("      - uses: bencherdev/bencher@v1\n", encoding="utf-8")
            with self.assertRaises(real.ToolError):
                real.pinned_bencher_version(Path(folder))

    def test_the_catalogs_pin_every_model_of_the_measurement(self):
        catalog = real.catalog_models()
        for role, name in real.SPEECH_MODELS.items():
            self.assertEqual(catalog[role]["file"], name)
            self.assertRegex(catalog[role]["sha256"], r"^[0-9a-f]{64}$")
        self.assertIn("manifest.json", catalog["translation"]["files"])
        self.assertEqual(len(catalog["translation"]["files"]), 6)


class FilesTests(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(lambda: __import__("shutil").rmtree(self.folder))

    def write(self, relative, data):
        path = self.folder / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        return hashlib.sha256(data).hexdigest()

    def test_inputs_are_checked_one_by_one(self):
        with mock.patch.dict(real.INPUTS, clear=True):
            real.INPUTS["clip0.wav"] = self.write("clips/clip0.wav", b"zero")
            real.INPUTS["texts.txt"] = hashlib.sha256(b"expected").hexdigest()
            self.write("clips/texts.txt", b"changed")
            real.INPUTS["clip1.wav"] = "0" * 64
            problems = real.check_inputs(self.folder / "clips")
        self.assertEqual(len(problems), 2)
        self.assertIn("texts.txt", problems[0])
        self.assertIn("clip1.wav is missing", problems[1])

    def test_another_wave_file_in_the_folder_is_refused(self):
        # pipeline_latency plays every .wav it finds, so an eighth clip would be measured too.
        with mock.patch.dict(real.INPUTS, clear=True):
            real.INPUTS["clip0.wav"] = self.write("clips/clip0.wav", b"zero")
            self.write("clips/clip7.wav", b"seven")
            self.write("clips/notes.md", b"not played")
            problems = real.check_inputs(self.folder / "clips")
        self.assertEqual(problems, [f"clip7.wav in {self.folder / 'clips'} is not one of the shared inputs and would be played too"])

    def test_models_are_found_under_the_folder_by_their_hash(self):
        catalog = {"translation": {"id": real.TRANSLATION_MODEL, "revision": "edfdb3e6", "files": {}}}
        with mock.patch.dict(real.SPEECH_MODELS, {"asr": "asr.gguf", "vad": "vad.gguf", "tts": "tts.gguf"}, clear=True):
            catalog["asr"] = {"file": "asr.gguf", "size": 3, "sha256": self.write("asr-old/1/asr.gguf", b"old")}
            catalog["asr"]["sha256"] = self.write("asr-new/2/asr.gguf", b"new")
            catalog["vad"] = {"file": "vad.gguf", "size": 3, "sha256": "0" * 64}
            self.write("vad/vad.gguf", b"vad")
            catalog["tts"] = {"file": "tts.gguf", "size": 3, "sha256": "0" * 64}
            # The translation: one folder with the right files, one whose decoder differs.
            files = catalog["translation"]["files"]
            files["manifest.json"] = self.write("m2m/good/manifest.json", b"{}")
            files["decoder.onnx"] = self.write("m2m/good/decoder.onnx", b"decoder")
            self.write("m2m/bad/manifest.json", b"{}")
            self.write("m2m/bad/decoder.onnx", b"other")
            paths, problems = real.find_models(self.folder, catalog)
        self.assertEqual(paths["asr"], self.folder / "asr-new/2/asr.gguf")
        self.assertEqual(paths["translation"], self.folder / "m2m/good")
        self.assertNotIn("vad", paths)
        self.assertEqual(problems, [f"vad.gguf under {self.folder} is not the version the catalog pins (SHA-256 differs)",
                                    f"tts.gguf is not under {self.folder}"])

    def test_the_last_summary_of_the_results_is_read(self):
        results = self.folder / "results.jsonl"
        results.write_text("\n".join(json.dumps(row) for row in (
            {"run": 1, "clip": 1}, {"summary": True, "label": "earlier"}, {"summary": True, "label": "this"})) + "\n",
            encoding="utf-8")
        self.assertEqual(real.read_summary(results)["label"], "this")
        results.write_text(json.dumps({"run": 1}) + "\n", encoding="utf-8")
        with self.assertRaises(real.ToolError):
            real.read_summary(results)


class ArgumentTests(unittest.TestCase):
    def test_folders_are_made_absolute(self):
        # On Linux the translation model is linked from another folder: a relative path would
        # leave the link pointing nowhere.
        args = real.parser().parse_args(["measure", "--testbed", "a-b-c", "--device", "Vulkan0",
                                         "--clips", "clips", "--models", "models", "--out", "out"])
        for path in (args.clips, args.models, args.out):
            self.assertTrue(path.is_absolute(), path)
        self.assertEqual(args.models, (Path.cwd() / "models").resolve())


class JudgeTests(unittest.TestCase):
    def test_a_quiet_linux_measurement_with_enough_utterances_passes(self):
        self.assertEqual(real.judge(quiet_summary(), "linux"), [])

    def test_too_few_utterances_are_refused(self):
        # With fewer than 20, p95 is the slowest utterance.
        problems = real.judge(quiet_summary(counted=12), "linux")
        self.assertEqual(len(problems), 1)
        self.assertIn("12 utterances", problems[0])

    def test_a_busy_or_unread_linux_pc_is_refused(self):
        self.assertEqual(len(real.judge(quiet_summary(load=(0.5, 1.4)), "linux")), 1)
        self.assertEqual(len(real.judge(quiet_summary(load=(None, 0.5)), "linux")), 1)
        # Exactly at the line is quiet.
        self.assertEqual(real.judge(quiet_summary(load=(1.0, 1.0)), "linux"), [])

    def test_windows_is_judged_on_the_cpu_usage(self):
        self.assertEqual(real.judge(quiet_summary(load=(None, None), usage=(4.2, 9.9)), "windows"), [])
        self.assertEqual(len(real.judge(quiet_summary(load=(None, None), usage=(4.2, 12.5)), "windows")), 1)
        self.assertEqual(len(real.judge(quiet_summary(load=(None, None), usage=(None, 3.0)), "windows")), 1)

    def test_the_bmf_must_hold_every_benchmark_and_measure(self):
        self.assertEqual(real.check_bmf(full_bmf()), [])
        missing = full_bmf()
        del missing["pipeline: translation"]
        self.assertEqual(len(real.check_bmf(missing)), 1)
        partial = full_bmf()
        del partial["pipeline: end of speech to final"]["latency-p95"]
        self.assertEqual(len(real.check_bmf(partial)), 1)
        empty = full_bmf()
        empty["pipeline: translation"]["latency-p50"] = {"value": None}
        self.assertEqual(len(real.check_bmf(empty)), 1)

    def test_a_changed_or_unmerged_or_sent_measurement_is_refused(self):
        self.assertEqual(real.problems_of(measurement(), full_bmf()), [])
        self.assertEqual(len(real.problems_of(measurement(clean=False), full_bmf())), 1)
        self.assertEqual(len(real.problems_of(measurement(on_default_branch=False), full_bmf())), 1)
        legacy = measurement()
        del legacy["on_default_branch"]
        legacy["on_develop"] = True
        self.assertEqual(real.problems_of(legacy, full_bmf()), [])
        legacy["on_develop"] = False
        self.assertEqual(len(real.problems_of(legacy, full_bmf())), 1)
        self.assertEqual(len(real.problems_of(measurement(sent_at="2026-12-03T00:00:00Z"), full_bmf())), 1)

    def test_on_default_branch_follows_remote_head(self):
        def fake_git(_root, *args):
            if args[0] == "for-each-ref":
                return "refs/remotes/origin/main\n"
            if args[:2] == ("branch", "-r"):
                return "refs/remotes/origin/main\nrefs/remotes/origin/feature\n"
            raise AssertionError(args)

        with mock.patch.object(real, "git", side_effect=fake_git):
            self.assertTrue(real.on_default_branch(ROOT, "a" * 40))

        def fake_git_nested_and_other_remote(_root, *args):
            if args[0] == "for-each-ref":
                return "refs/remotes/origin/main\n"
            if args[:2] == ("branch", "-r"):
                return "refs/remotes/origin/feature/main\nrefs/remotes/other/main\n"
            raise AssertionError(args)

        with mock.patch.object(real, "git", side_effect=fake_git_nested_and_other_remote):
            self.assertFalse(real.on_default_branch(ROOT, "a" * 40))

        def fake_git_missing_head(_root, *args):
            if args[0] == "for-each-ref":
                return ""
            raise AssertionError(args)

        with mock.patch.object(real, "git", side_effect=fake_git_missing_head):
            with self.assertRaises(real.ToolError) as ctx:
                real.on_default_branch(ROOT, "a" * 40)
            self.assertIn("git remote set-head origin -a", str(ctx.exception))


class SendTests(unittest.TestCase):
    SENT = full_bmf(2.0)

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(lambda: __import__("shutil").rmtree(self.folder))
        (self.folder / "pipeline.json").write_text(json.dumps(self.SENT), encoding="utf-8")

    def keep(self, kept):
        (self.folder / real.MEASUREMENT).write_text(json.dumps(kept), encoding="utf-8")

    def kept(self):
        return json.loads((self.folder / real.MEASUREMENT).read_text(encoding="utf-8"))

    def send(self, key="bencher_run_secret", returncode=0, shell=None):
        calls = []

        def fake_run(command, **options):
            if command[1:] == ["--version"]:
                return SimpleNamespace(returncode=0, stdout="bencher 0.6.17\n")
            # What the file holds when bencher reads it.
            sent = json.loads(Path(command[command.index("--file") + 1]).read_text(encoding="utf-8"))
            calls.append((command, options, sent, (self.folder / real.LOCK).exists()))
            # The folder changes after the check: the send must not pick that up.
            (self.folder / "pipeline.json").write_text(json.dumps(full_bmf(99.0)), encoding="utf-8")
            return SimpleNamespace(returncode=0 if "--dry-run" in command else returncode, stdout="")

        environment = {"PATH": "/usr/bin", **(shell or {})}
        with mock.patch.object(real.subprocess, "run", side_effect=fake_run), \
                mock.patch.object(real.shutil, "which", return_value="/usr/bin/bencher"), \
                mock.patch.object(real.getpass, "getpass", return_value=key) as asked, \
                mock.patch.dict(real.os.environ, environment, clear=True), \
                mock.patch("builtins.print"), mock.patch("sys.stderr"):
            code = real.main(["send", str(self.folder)])
        return code, calls, asked

    def test_the_key_goes_in_the_environment_only_and_is_sent_once(self):
        self.keep(measurement())
        # A shell that holds another key, a token and a host: none of them reaches bencher.
        shell = {"BENCHER_API_KEY": "old_key", "BENCHER_API_TOKEN": "user_token", "BENCHER_HOST": "https://elsewhere.test"}
        code, calls, asked = self.send(shell=shell)
        self.assertEqual(code, 0)
        asked.assert_called_once()
        self.assertEqual(len(calls), 2, "a dry run, then the send")
        (dry, dry_options, dry_sent, dry_locked), (sent, sent_options, sent_data, sent_locked) = calls
        self.assertIn("--dry-run", dry)
        self.assertNotIn("--dry-run", sent)
        self.assertFalse(any(name in dry_options["env"] for name in real.BENCHER_VARIABLES))
        self.assertEqual({name: sent_options["env"].get(name) for name in real.BENCHER_VARIABLES},
                         {"BENCHER_API_KEY": "bencher_run_secret", "BENCHER_API_TOKEN": None, "BENCHER_HOST": None})
        for command, _, _, _ in calls:
            self.assertFalse(any("bencher_run_secret" in part or part in ("--key", "--token") for part in command), command)
            self.assertEqual(command[command.index("--host") + 1], real.HOST)
        self.assertEqual(sent[sent.index("--branch") + 1], real.BRANCH)
        self.assertEqual(sent[sent.index("--project") + 1], real.PROJECT)
        self.assertEqual(sent[sent.index("--hash") + 1], "a" * 40)
        # What was checked is what was sent, though the folder changed after the check.
        self.assertEqual((dry_sent, sent_data), (self.SENT, self.SENT))
        self.assertEqual((dry_locked, sent_locked), (False, True))
        kept = self.kept()
        self.assertNotIn("bencher_run_secret", json.dumps(kept))
        self.assertIn("sent_at", kept)
        self.assertFalse((self.folder / real.LOCK).exists())
        # The second send would add the same measurement again.
        code, calls, asked = self.send()
        self.assertEqual(code, 1)
        asked.assert_not_called()

    def test_a_busy_measurement_is_refused_before_the_key_is_asked(self):
        self.keep(measurement(summary=quiet_summary(load=(3.2, 0.5))))
        code, calls, asked = self.send()
        self.assertEqual(code, 1)
        asked.assert_not_called()
        self.assertEqual(calls, [])

    def test_a_different_bencher_cli_is_refused(self):
        self.keep(measurement(bencher_version="0.6.16"))
        code, _, asked = self.send()
        self.assertEqual(code, 1)
        asked.assert_not_called()

    def test_no_key_sends_nothing_and_leaves_no_mark(self):
        self.keep(measurement())
        code, calls, _ = self.send(key="  ")
        self.assertEqual(code, 2)
        self.assertEqual([command for command, _, _, _ in calls if "--dry-run" not in command], [])
        self.assertNotIn("sent_at", self.kept())
        self.assertFalse((self.folder / real.LOCK).exists())

    def test_a_failed_send_is_not_recorded_and_stays_locked(self):
        # Bencher may have taken the report before its answer was lost.
        self.keep(measurement())
        code, calls, _ = self.send(returncode=1)
        self.assertEqual(code, 2)
        self.assertEqual(len(calls), 2)
        self.assertNotIn("sent_at", self.kept())
        self.assertTrue((self.folder / real.LOCK).exists())
        code, calls, asked = self.send()
        self.assertEqual(code, 2)
        asked.assert_not_called()

    def test_a_send_that_finished_meanwhile_is_not_repeated(self):
        # Two sends checked the same unsent folder; the first one finished before the second
        # took the lock.
        self.keep(measurement())
        real_open = open

        def open_after_the_other_send(path, *args, **kwargs):
            if Path(path).name == real.LOCK:
                self.keep(measurement(sent_at="2026-12-03T00:00:00Z"))
            return real_open(path, *args, **kwargs)

        with mock.patch("builtins.open", side_effect=open_after_the_other_send):
            code, calls, asked = self.send()
        self.assertEqual(code, 2)
        asked.assert_not_called()
        self.assertEqual([command for command, _, _, _ in calls if "--dry-run" not in command], [])
        self.assertFalse((self.folder / real.LOCK).exists())

    def test_an_unfinished_send_is_refused_until_it_is_looked_into(self):
        # A send that was interrupted, or whose record could not be written, may have arrived.
        self.keep(measurement())
        (self.folder / real.LOCK).write_text("2026-12-03T00:00:00Z\n", encoding="utf-8")
        code, calls, asked = self.send()
        self.assertEqual(code, 2)
        asked.assert_not_called()
        self.assertEqual(calls, [])


if __name__ == "__main__":
    unittest.main()
