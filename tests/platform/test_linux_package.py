"""Opt-in real relocated/read-only Linux package acceptance, no model download."""
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tarfile

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from tools.linux_package import check_tree, inspect_tar, inventory  # noqa: E402

pytestmark = pytest.mark.skipif(
    sys.platform != 'linux' or not os.environ.get('ASTAROT_TEST_LINUX_ARCHIVE'),
    reason='requires built Linux candidate archive',
)


@pytest.fixture
def installation(tmp_path):
    archive = Path(os.environ['ASTAROT_TEST_LINUX_ARCHIVE']).resolve()
    inspect_tar(archive)
    location = tmp_path / 'relocated install with spaces'
    location.mkdir()
    with tarfile.open(archive) as src:
        src.extractall(location, filter='data')
    roots = list(location.iterdir())
    assert len(roots) == 1
    root = roots[0]
    # A CPUI candidate carries its bundled font when it was built with --include-cpui-fonts.
    manifest = json.loads((root / 'build-manifest.json').read_text(encoding='utf-8'))
    check_tree(root, require_runtime=True, include_cpui_fonts=manifest.get('include_cpui_fonts', False))
    from tools.speechcpp_bundle import verify_bundle
    from tools.irodori_cpu_bundle import verify_bundle as verify_irodori_cpu_bundle
    # Both engine builds: the Vulkan build and the CPU build, each pinned, plus irodori-cpu.
    assert verify_bundle(root / '_internal/build/speechcpp')['variant'] == 'linux-x64-vulkan'
    assert verify_bundle(root / '_internal/build/speechcpp-cpu')['variant'] == 'linux-x64-cpu'
    assert verify_irodori_cpu_bundle(root / '_internal/build/irodori-cpu')['variant'] == 'linux-x64'
    paths = [root, *root.rglob('*')]
    for path in paths:
        if not path.is_symlink():
            path.chmod(path.stat().st_mode & ~0o222)
    assert not os.access(root, os.W_OK), 'run package acceptance as an unprivileged user'
    before = inventory(root)
    try:
        yield root
        assert inventory(root) == before, 'installation mutated during acceptance'
    finally:
        for path in paths:
            if not path.is_symlink():
                path.chmod(path.stat().st_mode | stat.S_IWUSR)


def test_no_python_backend_and_the_bundled_engines_start(installation, tmp_path):
    # The app runs the backend core in its own process (#285); nothing frozen ships beside it.
    assert not (installation / 'vrct-vox-sidecar').exists()
    assert not (installation / '_internal/base_library.zip').exists()
    assert not list(installation.rglob('libpython*'))
    for folder in ('speechcpp', 'speechcpp-cpu'):
        result = subprocess.run([str(installation / '_internal/build' / folder / 'speech'), '--help'],
                                capture_output=True, timeout=10, cwd=tmp_path)
        assert result.returncode == 0, (folder, result.stderr)
    irodori = subprocess.run([str(installation / '_internal/build/irodori-cpu/irodori-cpu'), '--version'],
                             capture_output=True, timeout=10, cwd=tmp_path)
    assert irodori.returncode == 0, ('irodori-cpu', irodori.stderr)


@pytest.mark.skipif(os.environ.get('ASTAROT_TEST_CPUI_GUI') != '1', reason='requires an X display, xdotool and ImageMagick')
def test_relocated_cpui_app_starts_and_draws_its_window(installation, tmp_path):
    # The packages carry the CPUI app from 0.9.0 (tools/build_linux.py --app cpui).
    from cpui_start import assert_cpui_starts
    assert_cpui_starts(installation / 'astarot', tmp_path)
