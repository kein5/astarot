"""Exercise the real CPUI Plugins settings page on a private Xvfb display."""
import json
import os
from pathlib import Path
import time

import pytest

from cpui_start import running_cpui
from test_cpui_settings import close_settings, find_label, xdo

pytestmark = pytest.mark.skipif(
    os.environ.get('ASTAROT_TEST_CPUI_GUI') != '1' or not os.environ.get('ASTAROT_TEST_APP')
    or os.environ.get('ASTAROT_TEST_XVFB') != '1', reason='requires native_acceptance on private Xvfb',
)


def _registry_path(tmp_path):
    return tmp_path / 'home with spaces/.config/astarot/plugins/registry.json'


def test_plugins_page_registers_and_removes_bundled_example(tmp_path):
    app = Path(os.environ['ASTAROT_TEST_APP'])
    registry = _registry_path(tmp_path)
    env = {'DBUS_SESSION_BUS_ADDRESS': 'unix:path=/nonexistent', 'WINIT_X11_SCALE_FACTOR': '1'}
    size = (960, 760)

    with running_cpui(app, tmp_path, env_extra=env) as (process, window, capture, _):
        def label(name, stage, row=None):
            return find_label(window, capture, tmp_path / f'{name}-{stage}.png', name, size=size, row=row)

        def click(point):
            xdo('mousemove', '--window', window, *point, 'click', '1')

        xdo('windowfocus', window, 'windowsize', window, *size)
        click(label('Later', 'setup'))
        click(label('Settings', 'workflow'))
        # At this width the current page name opens the list of settings pages.
        click(label('Appearance', 'selector'))
        click(label('Plugins', 'menu'))
        def assert_no_installation():
            assert not registry.exists()
            assert not list(registry.parent.rglob('plugin.exe'))
            assert not list(registry.parent.rglob('allowed'))

        assert_no_installation()
        click(label('Register', 'example'))

        # Nothing is copied before the user checks all four consent boxes and clicks Allow.
        assert_no_installation()

        # Check all four consent statements in the dialog, then click Allow.
        for marker, tag in (
            ('final', 'c1'),
            ('network.', 'c2'),
            ('VRChat', 'c3'),
            ('once.', 'c4'),
        ):
            _, y = label(marker, tag)
            # Click inside the row's left checkbox region.
            click((size[0] // 2 - 190, y))
            time.sleep(0.1)
            assert_no_installation()

        # The dialog title also says Allow. Tab from the last checkbox past Don't allow to Allow.
        assert not registry.exists()
        xdo('key', 'Tab', 'Tab', 'Return')

        deadline = time.monotonic() + 10
        while not registry.is_file():
            if time.monotonic() >= deadline:
                pytest.fail('plugins/registry.json was not written after Allow')
            time.sleep(0.15)

        data = json.loads(registry.read_text(encoding='utf-8'))
        assert 'org.astarot.prefix' in data
        install_dir = registry.parent / data['org.astarot.prefix']['installation']
        assert (install_dir / 'plugin.exe').is_file()
        assert (install_dir / 'allowed').is_file()

        # Two-step removal deletes the registered copy cleanly.
        click(label('Remove', 'remove'))
        click(label('copy', 'confirm-remove'))

        deadline = time.monotonic() + 10
        while True:
            data = json.loads(registry.read_text(encoding='utf-8'))
            if 'org.astarot.prefix' not in data:
                break
            if time.monotonic() >= deadline:
                pytest.fail(f'org.astarot.prefix remained in registry: {data}')
            time.sleep(0.15)

        assert not install_dir.exists()
        close_settings(process, window)
