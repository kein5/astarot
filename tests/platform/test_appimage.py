"""Actual Type2 runtime -> AppRun -> the app with the backend core acceptance (ASTAROT_TEST_CPUI_GUI=1)."""
import os
from pathlib import Path
import shutil
import sys

import pytest

pytestmark = pytest.mark.skipif(
    sys.platform != 'linux' or not os.environ.get('ASTAROT_TEST_APPIMAGE'),
    reason='opt-in built AppImage',
)
cpui = pytest.mark.skipif(os.environ.get('ASTAROT_TEST_CPUI_GUI') != '1',
                          reason='opt-in CPUI app image and an X display')


@pytest.fixture(params=[
    pytest.param('fuse', marks=pytest.mark.skipif(os.environ.get('ASTAROT_TEST_APPIMAGE_FUSE') != '1',
                                                reason='opt-in host FUSE mount')),
    'extract',
])
def appimage(request, tmp_path, monkeypatch):
    root = tmp_path / 'AppImage with spaces'
    root.mkdir()
    image = root / 'VRCT-VOX.AppImage'
    shutil.copyfile(Path(os.environ['ASTAROT_TEST_APPIMAGE']), image)
    image.chmod(0o755)
    if request.param == 'extract':
        monkeypatch.setenv('APPIMAGE_EXTRACT_AND_RUN', '1')
    else:
        monkeypatch.delenv('APPIMAGE_EXTRACT_AND_RUN', raising=False)
    return image


@cpui
def test_appimage_cpui_app_starts_and_draws_its_window(appimage, tmp_path):
    from cpui_start import assert_cpui_starts
    extract = {'APPIMAGE_EXTRACT_AND_RUN': '1'} if os.environ.get('APPIMAGE_EXTRACT_AND_RUN') == '1' else {}
    report = assert_cpui_starts(appimage, tmp_path, env_extra=extract)
    # AppRun gave the app its folders from the image (tools/appimage/AppRun).
    assert any('Storage folders' in line for line in report['startup_log']), report
