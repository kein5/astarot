"""No package carries a model file, whatever its format, name or folder (tools/distribution_policy.py).

The app downloads every model with the user's consent into its data folder. A model that was
copied into a package by mistake (an RVC voice's .pth, a translation .gguf) must stop the build,
not only the OCR weights the policy began with."""

import pathlib
import subprocess

import pytest

from tools import distribution_policy
from tools.distribution_policy import violation
from tools.linux_package import check_tree

ROOT = pathlib.Path(__file__).resolve().parents[2]
# The licenses that let a model file ship in a package. An entry of ALLOWED_MODELS starts with one
# of them, then `;` and why the model ships (`MIT; shipped for #000`). Adding a license here is a
# licensing decision, for a code owner as the entries are.
REDISTRIBUTABLE = frozenset({"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "CC0-1.0", "CC BY 4.0"})


# CT-33 (docs/spec/contracts.md): a model file is refused in a package whatever its format, name or folder.
@pytest.mark.parametrize("name", [
    "_internal/rvc/voice.pth", "_internal/rvc/voice.index", "_internal/llm/translategemma-4b.gguf",
    "models/encoder.safetensors", "_internal/build/speechcpp/ggml-model-q8.bin", "VRCT-VOX/x/silero_vad.onnx",
    "_internal/x.ort", "a/weights.npy", "a/weights.npz", "a/model.pkl", "a/model.tflite", "a/model.h5",
    "a/frozen_graph.pb", "a/model.ckpt", "a/model.pt",
    # Compressed or left half downloaded.
    "data/encoder.onnx.zst", "data/model.gguf.part", "DATA/MODEL.GGUF",
    # VOICEVOX's voice models (ADR-019).
    "_internal/voicevox/0.vvm", "0.VVM",
])
def test_a_model_file_is_refused_wherever_it_is(name):
    assert violation(name) == "Model file"


@pytest.mark.parametrize("name", [
    # What the 0.6.0 packages hold beside the app: notices, the readings' dictionary, ONNX Runtime.
    "_internal/build/speechcpp/notices/ggml-LICENSE", "_internal/build/sudachi/system.dic",
    "_internal/build/speechcpp/bundle.json", "_internal/libonnxruntime.so.1.24.4", "_internal/onnxruntime.dll",
    "_internal/licenses/rust/crates.json", "README.md", "astarot-rvc-worker.exe",
    "_internal/build/astarot-voicevox-worker.exe", "_internal/build/astarot-voicevox-worker",
])
def test_the_files_a_package_holds_today_are_allowed(name):
    assert violation(name) is None


@pytest.mark.parametrize("name", [
    "_internal/build/voicevox_core.dll", "_internal/libvoicevox_core.so",
    "_internal/voicevox_onnxruntime.dll", "lib/libvoicevox_onnxruntime.so.1.17.3",
])
def test_only_the_voicevox_worker_ships_and_its_libraries_are_downloaded(name):
    assert violation(name) == "VOICEVOX runtime library"


def test_an_allowed_model_is_named_by_its_exact_path(monkeypatch):
    monkeypatch.setattr(distribution_policy, "ALLOWED_MODELS", {"_internal/vad/silero.onnx": "MIT; shipped for #000"})
    assert violation("_internal/vad/silero.onnx") is None
    assert violation("_internal/vad/other.onnx") == "Model file"
    assert violation("_internal/other/silero.onnx") == "Model file"


# CT-33 (docs/spec/contracts.md): only the reviewed CED-Tiny paths are allowed in packages today.
def test_only_reviewed_ced_tiny_paths_are_allowed_today():
    expected = {
        "build/ced-tiny/model.onnx",
        "_internal/build/ced-tiny/model.onnx",
        "astarot/_internal/build/ced-tiny/model.onnx",
        "usr/lib/astarot/_internal/build/ced-tiny/model.onnx",
    }
    assert set(distribution_policy.ALLOWED_MODELS) == expected
    for path in expected:
        assert violation(path) is None
    # Outer package ZIP prefix is allowed, but nested ZIPs or stray folders are still refused.
    assert violation("ASTAROT.zip/_internal/build/ced-tiny/model.onnx") is None
    assert violation("tmp1234.zip/_internal/build/ced-tiny/model.onnx") is None
    assert violation("ASTAROT.zip/nested.zip/_internal/build/ced-tiny/model.onnx") == "Model file"
    assert violation("_internal/build/ced-tiny/other.onnx") == "Model file"
    assert violation("_internal/other/model.onnx") == "Model file"


# CT-33 (docs/spec/contracts.md): a Linux package tree with a stray model fails its check.
def test_a_linux_tree_with_a_stray_model_fails(tmp_path):
    (tmp_path / "_internal/build").mkdir(parents=True)
    (tmp_path / "_internal/build/astarot-rvc-worker").write_text("x")
    check_tree(tmp_path)
    (tmp_path / "_internal/rvc").mkdir()
    (tmp_path / "_internal/rvc/voice.pth").write_bytes(b"weights")
    with pytest.raises(ValueError, match="Model file"):
        check_tree(tmp_path)


def allowed_model_problems(allowed):
    """What is wrong with each entry of an ALLOWED_MODELS: its license and its reason."""
    problems = []
    for path, entry in allowed.items():
        license_, _, why = (part.strip() for part in str(entry).partition(";"))
        if path != path.lower().replace("\\", "/"):
            problems.append(f"{path}: not written as violation() compares it (lower case, with /)")
        if license_ not in REDISTRIBUTABLE:
            problems.append(f"{path}: {license_!r} is not a license that lets it ship")
        if not why:
            problems.append(f"{path}: says no reason after the license")
    return problems


# CT-33 (docs/spec/contracts.md): a model a package may carry names a license that lets it ship.
def test_every_allowed_model_names_a_license_that_lets_it_ship():
    assert allowed_model_problems(distribution_policy.ALLOWED_MODELS) == []
    assert allowed_model_problems({"_internal/vad/silero.onnx": "MIT; shipped for #000"}) == []
    assert allowed_model_problems({
        "_internal/a.onnx": "CC-BY-NC-4.0; a non-commercial model",
        "_internal/b.onnx": "MIT",
        "_internal/C.onnx": "Apache-2.0; ships",
    }) == [
        "_internal/a.onnx: 'CC-BY-NC-4.0' is not a license that lets it ship",
        "_internal/b.onnx: says no reason after the license",
        "_internal/C.onnx: not written as violation() compares it (lower case, with /)",
    ]


# CT-33 (docs/spec/contracts.md): no entry of ALLOWED_MODELS lets OCR weights or Mia2026's voice in.
def test_an_allowed_entry_cannot_let_ocr_weights_or_the_private_voice_in(monkeypatch):
    refused = {
        "_internal/ocr/ppocrv6_det.onnx": "Restricted OCR model",
        "_internal/chatbox_yolox_tiny.onnx": "Restricted OCR model",
        "_internal/vrct_vox_chatbox_yolox_tiny.onnx": "Restricted OCR model",
        "_internal/voice/mia2026.pth": "Private voice asset",
    }
    monkeypatch.setattr(distribution_policy, "ALLOWED_MODELS", {name: "MIT; a test" for name in refused})
    assert {name: violation(name) for name in refused} == refused


def test_source_archive_allows_hk_config_and_rvc_test_fixtures_only():
    # Binary packages still refuse them.
    assert violation("hk.pkl") == "Model file"
    assert violation("native/rvc-runtime/tests/data/tiny_v2_f0_40k.pth") == "Model file"

    # Source archives allow those explicit repo paths, bare or inside the archive prefix.
    assert violation("hk.pkl", source_archive=True) is None
    assert violation("ASTAROT-source.zip/hk.pkl", source_archive=True) is None
    assert violation("ASTAROT-source.zip/native/rvc-runtime/tests/data/tiny_v2_f0_40k.pth", source_archive=True) is None
    assert violation("ASTAROT-source.zip/native/rvc-runtime/tests/data/tiny_hubert/pytorch_model.bin", source_archive=True) is None

    # Stray models, OCR weights, and private voice assets remain refused even in source archives.
    assert violation("ASTAROT-source.zip/src-tauri/model.pkl", source_archive=True) == "Model file"
    assert violation("ASTAROT-source.zip/native/rvc-runtime/voice.pth", source_archive=True) == "Model file"
    assert violation("ASTAROT-source.zip/native/rvc-runtime/tests/data/chatbox_yolo.onnx", source_archive=True) == "Restricted OCR model"
    assert violation("ASTAROT-source.zip/native/rvc-runtime/tests/data/mia2026.pth", source_archive=True) == "Private voice asset"


def test_tracked_repository_files_pass_source_archive_inspection():
    tracked = subprocess.check_output(["git", "ls-files"], cwd=ROOT, text=True).splitlines()
    failures = [
        (path, reason)
        for path in tracked
        if (reason := violation(f"ASTAROT-source.zip/{path}", source_archive=True)) is not None
    ]
    assert failures == []
