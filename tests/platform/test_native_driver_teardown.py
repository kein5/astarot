"""Real disposable process trees; no desktop, driver or audio service required."""
import os
import signal
import subprocess
import sys
import time

import psutil
import pytest

from native_webdriver import NativeWebDriver


pytestmark = pytest.mark.skipif(sys.platform != "linux", reason="Unix native-driver process ownership")


def has_ended(process):
    """Whether a process is gone, or is a zombie that its parent has yet to reap."""
    try:
        return not process.is_running() or process.status() == psutil.STATUS_ZOMBIE
    except psutil.NoSuchProcess:
        # The new parent of an orphan reaps it at any moment, also between the two calls (#1073).
        return True


class ReapedWhenAsked(psutil.Process):
    """A process its parent reaps right after is_running() has answered."""

    def is_running(self):
        running = super().is_running()
        os.waitpid(self.pid, 0)
        return running


def test_a_process_reaped_while_it_is_asked_about_has_ended():
    with subprocess.Popen([sys.executable, "-c", "import sys; sys.stdin.read()"], stdin=subprocess.PIPE) as process:
        child = psutil.Process(process.pid)
        assert not has_ended(child)
        process.stdin.close()
        # Waits for its end without reaping it, so it stays a zombie.
        os.waitid(os.P_PID, process.pid, os.WEXITED | os.WNOWAIT)
        assert child.status() == psutil.STATUS_ZOMBIE
        assert has_ended(child)
        assert has_ended(ReapedWhenAsked(process.pid))
        assert not child.is_running()
        assert has_ended(child)


@pytest.mark.parametrize("resistant,detached", [(False, False), (True, False), (True, True)])
def test_teardown_stops_owned_child_even_when_driver_exits_first(tmp_path, resistant, detached):
    ready = tmp_path / "child.pid"
    # write_text makes the file before it writes the PID, and the test reads the PID as soon as
    # the file is there: the child writes it under another name and renames it, so the file
    # appears with the PID in it (#1073).
    child_code = (
        "import os,signal,sys,time; from pathlib import Path; "
        + ("signal.signal(signal.SIGTERM,signal.SIG_IGN); " if resistant else "")
        + "ready=Path(sys.argv[1]); part=ready.with_name(ready.name+'.part'); "
        + "part.write_text(str(os.getpid())); os.replace(part,ready); time.sleep(60)"
    )
    parent_code = (
        "import subprocess,sys,time; "
        f"subprocess.Popen([sys.executable,'-c',sys.argv[1],sys.argv[2]],start_new_session={detached}); "
        "time.sleep(60)"
    )
    driver = NativeWebDriver(tmp_path / "ui")
    driver.log = (tmp_path / "driver.log").open("w")
    driver.process = subprocess.Popen(
        [sys.executable, "-c", parent_code, child_code, str(ready)], start_new_session=True,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    child = None
    try:
        deadline = time.monotonic() + 5
        while not ready.exists() and time.monotonic() < deadline:
            time.sleep(.01)
        assert ready.exists(), "disposable child did not initialize"
        child = psutil.Process(int(ready.read_text()))
        driver.__exit__(None, None, None)
        assert driver.process.poll() is not None
        assert has_ended(child), "owned child survived teardown"
    finally:
        # Also clean the intentional RED run; never leave a 60-second orphan.
        if child is not None:
            try:
                child.kill()
            except psutil.NoSuchProcess:
                pass
        try:
            os.killpg(driver.process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        driver.process.wait(timeout=3)
        driver.log.close()
