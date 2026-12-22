"""Actual Type2 runtime -> AppRun -> the app with the backend core acceptance.

The CPUI app's image (from 0.9.0) is checked with ASTAROT_TEST_CPUI_GUI=1; the Tauri app's, through
tauri-driver, with ASTAROT_TEST_NATIVE_GUI=1."""
import contextlib
import os
import json
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import time

import pytest

pytestmark = pytest.mark.skipif(
    sys.platform != 'linux' or not os.environ.get('ASTAROT_TEST_APPIMAGE'),
    reason='opt-in built AppImage',
)
cpui = pytest.mark.skipif(os.environ.get('ASTAROT_TEST_CPUI_GUI') != '1',
                          reason='opt-in CPUI app image and an X display')
tauri = pytest.mark.skipif(os.environ.get('ASTAROT_TEST_NATIVE_GUI') != '1',
                           reason='opt-in Tauri app image and GUI driver/display')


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
    monkeypatch.setenv('ASTAROT_TEST_APP', str(image))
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


@tauri
def test_appimage_gui_renders_and_exits(appimage, tmp_path):
    from test_native_ui import test_model_free_native_app_renders_text_input_without_fatal_warning
    test_model_free_native_app_renders_text_input_without_fatal_warning(tmp_path)


@tauri
@pytest.mark.parametrize('scaling', [100, 150])
def test_appimage_settings_open_save_and_fit_a_small_window(appimage, tmp_path, scaling):
    """Opens settings, changes tabs, unfolds a setup section, saves and returns.

    Needs no audio and no models. CI ran it on the pull requests that touched
    the UI until it built the CPUI app's image instead (#2155). It is now run
    by hand against a 0.8.x image, as the other native tests are
    (tools/native_acceptance.py --legacy-tauri).
    """
    from test_native_tts_settings import test_split_settings_small_window_keyboard_and_long_paths
    test_split_settings_small_window_keyboard_and_long_paths(tmp_path, scaling)


def painted_fraction(image):
    """The part of an X11 capture that is drawn: a pixel the window never drew is black."""
    histogram = image.convert('L').histogram()
    return sum(histogram[8:]) / sum(histogram)


@contextlib.contextmanager
def launched(appimage, env, log_path):
    """The AppImage started in a session of its own; everything it started ends afterwards."""
    import psutil

    with log_path.open('w') as log:
        process = subprocess.Popen([appimage], env=env, stdout=log, stderr=subprocess.STDOUT,
                                   start_new_session=True)
        try:
            yield process
        finally:
            try:
                owned = [psutil.Process(process.pid), *psutil.Process(process.pid).children(recursive=True)]
            except psutil.NoSuchProcess:
                owned = []
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            for child in owned:
                try:
                    child.terminate()
                except (psutil.NoSuchProcess, psutil.AccessDenied):
                    pass
            _, alive = psutil.wait_procs(owned, timeout=3)
            for child in alive:
                try:
                    if child.status() != psutil.STATUS_ZOMBIE:
                        child.kill()
                except (psutil.NoSuchProcess, psutil.AccessDenied):
                    pass
            process.wait(timeout=3)
            _, alive = psutil.wait_procs(alive, timeout=3)
            for child in alive:
                try:
                    assert child.status() == psutil.STATUS_ZOMBIE, 'owned app survived cleanup'
                except psutil.NoSuchProcess:
                    pass  # Its new parent reaped it after the wait.


def pointer_location():
    """Where the X11 pointer is on the screen, as (x, y)."""
    location = dict(re.findall(r'^(X|Y)=(\d+)$', subprocess.check_output(
        ['xdotool', 'getmouselocation', '--shell'], text=True, timeout=3), re.M))
    return int(location['X']), int(location['Y'])


@contextlib.contextmanager
def unwind_on_termination():
    """Let the AppImage and pointer contexts finish when the display guard terminates pytest."""
    terminating = False
    running = False

    def stop(signum, frame):
        nonlocal terminating
        terminating = True
        if running:
            pytest.exit("AppImage test received SIGTERM", returncode=128 + signum)

    @contextlib.contextmanager
    def test_body():
        nonlocal running
        running = True
        try:
            if terminating:
                pytest.exit("AppImage test received SIGTERM", returncode=128 + signal.SIGTERM)
            yield
        finally:
            running = False

    previous = signal.signal(signal.SIGTERM, stop)
    try:
        yield test_body
    finally:
        signal.signal(signal.SIGTERM, previous)
        if terminating:
            pytest.exit("AppImage test received SIGTERM", returncode=128 + signal.SIGTERM)



@contextlib.contextmanager
def borrowed_pointer():
    """Lend the test the real X11 pointer: move(*arguments) runs `xdotool mousemove` with them. On
    leaving, the pointer goes back to where it was, but only from where the test last put it: when
    someone has moved it since, it stays where they put it. When where the test put it cannot be
    read, it goes back. Two such tests on one display would still move it under each other, so
    they run one at a time."""
    before = pointer_location()
    unread = object()
    placed = None

    def move(*arguments):
        nonlocal placed
        placed = unread
        subprocess.run(['xdotool', 'mousemove', *map(str, arguments)], check=True, timeout=3)
        placed = pointer_location()

    try:
        yield move
    finally:
        if placed is not None:
            try:
                left_alone = placed is unread or pointer_location() == placed
            except (subprocess.SubprocessError, KeyError):
                left_alone = True
            if left_alone:
                subprocess.run(['xdotool', 'mousemove', *map(str, before)], check=True, timeout=3)


def isolated_environment(state, tmp_path, **extra):
    """The environment of a launch of its own: its settings, data and caches under tmp_path, and no
    telemetry, whatever the caller set. The app reads an ASTAROT_ name before the old VRCT_ one, so
    both are set."""
    env = dict(os.environ, VRCT_CACHE_DIR=str(tmp_path/'cache'), XDG_DATA_HOME=str(tmp_path/'xdg-data'),
               XDG_CACHE_HOME=str(tmp_path/'xdg-cache'), HF_HUB_OFFLINE='1', TRANSFORMERS_OFFLINE='1', **extra)
    for name, value in (('CONFIG_DIR', str(state)), ('DATA_DIR', str(tmp_path/'data')), ('TELEMETRY', 'off')):
        env[f'ASTAROT_{name}'] = env[f'VRCT_{name}'] = value
    return env


@tauri
def test_normal_launch_keeps_window_painted_after_idle_and_hover(appimage, tmp_path):
    """WebDriver screenshots missed ordinary-launch corruption; inspect X11 pixels."""
    import psutil
    from PIL import Image, ImageStat
    from native_webdriver import check_displays_on, matches_launched_app
    from test_native_ui import initial_state

    capture = ([shutil.which('magick'), 'import'] if shutil.which('magick')
               else [shutil.which('import')])
    assert capture[0] and shutil.which('xdotool'), 'install ImageMagick and xdotool for real-window acceptance'
    state = initial_state(tmp_path)
    env = isolated_environment(state, tmp_path)
    check_displays_on()
    with unwind_on_termination() as test_body, borrowed_pointer() as move:
        with launched(appimage, env, tmp_path/'normal-launch.log') as process, test_body():
            deadline = time.monotonic() + 30
            window = None
            while time.monotonic() < deadline:
                assert process.poll() is None, 'AppImage exited before drawing'
                leader = psutil.Process(process.pid)
                for child in [leader, *leader.children(recursive=True)]:
                    try:
                        if not matches_launched_app(child.exe(), child.environ(), appimage, appimage=True):
                            continue
                        found = subprocess.run(['xdotool', 'search', '--all', '--onlyvisible',
                                                '--pid', str(child.pid), '--name', '^ASTAROT$'],
                                               capture_output=True, text=True, timeout=3)
                        ids = found.stdout.split()
                        if len(ids) == 1:
                            geometry = subprocess.check_output(['xdotool', 'getwindowgeometry', '--shell', ids[0]], text=True, timeout=3)
                            values = dict(re.findall(r'^(WIDTH|HEIGHT)=(\d+)$', geometry, re.M))
                            if int(values.get('WIDTH', 0)) >= 500 and int(values.get('HEIGHT', 0)) >= 300:
                                window = ids[0]
                    # A helper running with other credentials (such as WebKit's
                    # bubblewrap sandbox) hides its environment; it is not the app.
                    except (psutil.NoSuchProcess, psutil.AccessDenied):
                        continue
                if window:
                    break
                time.sleep(.1)
            assert window, 'main window did not reach its normal geometry'
            # Startup screenshots alone missed this bug. Let the window idle,
            # then move the real pointer without requesting a WebKit screenshot.
            time.sleep(5)
            reports = []
            for index, position in enumerate([None, (100, 15), (90, 150), (350, 200)]):
                if position:
                    move('--window', window, *position)
                    time.sleep(.3)
                check_displays_on()
                image_path = tmp_path/f'normal-window-{index}.png'
                subprocess.run([*capture, '-silent', '-window', window, str(image_path)], check=True, timeout=8)
                with Image.open(image_path) as image:
                    rgb = image.convert('RGB')
                    interior = rgb.crop((8, 8, rgb.width-8, rgb.height-8))
                    painted = painted_fraction(interior)
                    report = {'size': list(rgb.size), 'painted_fraction': painted,
                              'variance': max(ImageStat.Stat(interior).var)}
                reports.append(report)
                (tmp_path/'normal-window-metrics.json').write_text(json.dumps(reports, indent=2))
                # With the deterministic default theme/100% opacity, the entire
                # interior has a nonblack background; the old window was ~0.1%.
                assert painted > .98 and report['variance'] > 10, report


def hexagram_work_area():
    """Read the primary monitor's work area from GTK 3 in physical X11 pixels."""
    # The headless test venv does not include the system's GObject bindings.
    query = """
import gi
gi.require_version('Gdk', '3.0')
from gi.repository import Gdk
display = Gdk.Display.get_default()
monitor = display.get_primary_monitor() or display.get_monitor(0)
area = monitor.get_workarea()
scale = monitor.get_scale_factor()
print(*(n * scale for n in (area.x, area.y, area.width, area.height)))
"""
    result = subprocess.check_output(['/usr/bin/python3', '-c', query], text=True, timeout=5,
                                     env=dict(os.environ, GDK_BACKEND='x11'))
    return tuple(map(int, result.split()))


# The least part of the hexagram's window that is drawn while it is out with its card open, of its
# part in the work area. Drawn whole at the right edge it is 28 to 31%; WebKitGTK 2.54 drawing without
# the GPU left 1.4 to 3.7% on a desktop and 2.4% on Xvfb.
HEXAGRAM_PAINTED_AT_LEAST = .15


@tauri
def test_hexagram_stays_painted_while_webkit_draws_without_the_gpu(appimage, tmp_path):
    """The hexagram's window is always transparent. WebKitGTK 2.54, drawing without the GPU as the
    launcher has it on NVIDIA systems (WEBKIT_DISABLE_DMABUF_RENDERER=1), kept only the last
    change of such a window: once the card opened, the disc was gone. The main window is opaque
    there and showed nothing of it. Inspect the hexagram's X11 pixels while it comes out to the
    pointer and opens its card. WebKitGTK 2.52 draws it whole without the workaround too."""
    import psutil
    from PIL import Image
    from test_native_ui import initial_state

    capture = ([shutil.which('magick'), 'import'] if shutil.which('magick')
               else [shutil.which('import')])
    assert capture[0] and shutil.which('xdotool'), 'install ImageMagick and xdotool for real-window acceptance'
    state = initial_state(tmp_path)
    config = json.loads((state/'config.json').read_text())
    config.update(TRAY_COMPANION_HEXAGRAM=True, TRAY_COMPANION_EDGE='right', TRAY_COMPANION_POSITION='center',
                  TRAY_COMPANION_WHEEL_HINT_SHOWN=True)
    (state/'config.json').write_text(json.dumps(config))
    env = isolated_environment(state, tmp_path, WEBKIT_DISABLE_DMABUF_RENDERER='1')
    left, top, width, height = hexagram_work_area()
    right, bottom = left + width, top + height

    def windows(name, visible):
        """This launch's windows only: another ASTAROT on the display has windows of the same names."""
        try:
            leader = psutil.Process(process.pid)
            owned = [leader, *leader.children(recursive=True)]
        except psutil.NoSuchProcess:
            return []
        found = []
        for child in owned:
            result = subprocess.run(['xdotool', 'search', '--all', *(['--onlyvisible'] if visible else []),
                                     '--pid', str(child.pid), '--name', name], capture_output=True, text=True, timeout=3)
            found += result.stdout.split()
        return list(dict.fromkeys(found))

    with unwind_on_termination() as test_body, borrowed_pointer() as move:
        # Away from the edge until the app has started, so that it comes out to the pointer. The
        # pointer goes back however the test ends, even if the app never starts, unless someone
        # has moved it meanwhile.
        move(left + width // 2, top + height // 2)
        with launched(appimage, env, tmp_path/'hexagram.log') as process, test_body():
            # Its windows start hidden in the tray; the hexagram's own may only exist once it shows.
            deadline = time.monotonic() + 30
            while not windows('^ASTAROT', visible=False):
                assert process.poll() is None, 'AppImage exited before making its windows'
                assert time.monotonic() < deadline, 'the app made no window'
                time.sleep(.2)
            # The app reads the settings and watches the pointer once it runs.
            time.sleep(3)
            # Resting on the middle of the right edge brings the hexagram out, and on its middle,
            # opens the common settings' card.
            move(right - 1, top + height // 2)
            deadline = time.monotonic() + 10
            while len(found := windows('^ASTAROT Hexagram$', visible=True)) != 1:
                assert process.poll() is None, 'AppImage exited before the hexagram came out'
                assert time.monotonic() < deadline, 'the hexagram did not come out to the pointer'
                time.sleep(.1)
            window = found[0]
            # Past its slide and the card's opening. Parts of the window then change on their own
            # (on Xvfb, the old build lost all but a strip of the card within a second): look for
            # four seconds.
            time.sleep(1.5)
            reports = []
            for index in range(16):
                geometry = dict(re.findall(r'^(X|Y|WIDTH|HEIGHT)=(-?\d+)$', subprocess.check_output(
                    ['xdotool', 'getwindowgeometry', '--shell', window], text=True, timeout=3), re.M))
                x, y, shown_width, shown_height = (int(geometry[key]) for key in ('X', 'Y', 'WIDTH', 'HEIGHT'))
                image_path = tmp_path/f'hexagram-{index:02}.png'
                subprocess.run([*capture, '-silent', '-window', window, str(image_path)], check=True, timeout=8)
                with Image.open(image_path) as image:
                    # The part in the work area: the window lies on its side of the edge.
                    shown = image.convert('RGB').crop((max(0, left - x), max(0, top - y),
                                                       min(shown_width, right - x), min(shown_height, bottom - y)))
                    reports.append({'at': index * .25, 'size': list(shown.size), 'painted_fraction': painted_fraction(shown)})
                (tmp_path/'hexagram-metrics.json').write_text(json.dumps(reports, indent=2))
                time.sleep(.25)
            least = min(report['painted_fraction'] for report in reports)
            assert least >= HEXAGRAM_PAINTED_AT_LEAST, reports
