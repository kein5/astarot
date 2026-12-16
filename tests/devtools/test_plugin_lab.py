"""Use real pipes and only the bundled fixture. No product services or devices."""

import asyncio
import json
import shutil
import sys
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

from tools.plugin_lab.branch import FIXTURE, Branch, Target
from tools.plugin_lab.registry import LIMIT, decode, register


@unittest.skipUnless(sys.platform == "linux", "Linux registration experiment")
class PluginLab(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.store = self.root / "store"
        self.path = self.root / "plugin.json"
        shutil.copyfile(FIXTURE, self.path)
        self.program = self.root / "fixture.py"
        shutil.copyfile(FIXTURE.with_name("fixture.py"), self.program)
        self.entry = register(self.path, self.store)
        self.target = Target(self.entry, "first", "left")

    def branch(self, target=None):
        branch = Branch(target or self.target)
        self.addAsyncCleanup(branch.stop)
        return branch

    def test_registration_does_not_probe_or_trust_names(self):
        self.program.write_text("raise RuntimeError")
        with patch("subprocess.Popen") as spawn:
            other = register(self.path, self.store)
            self.assertNotEqual(other.sha256, self.entry.sha256)
            self.assertEqual(other.verify()["fixture.py"], self.program.read_bytes())
            branch = self.branch(replace(self.target, package=other))
            with self.assertRaisesRegex(ValueError, "display only"):
                branch.approve(branch.preview())
            spawn.assert_not_called()
        self.program.unlink()
        self.assertTrue(self.entry.verify())

    def test_invalid_update_leaves_previous_copy(self):
        obj = json.loads(self.path.read_text())
        for change in (
            {"program": "../fixture.py"},
            {"program": "/bin/true"},
            {"program": "PLUGIN.JSON"},
            {"access": {"network": True}},
            {"node": dict(obj["node"], out="send")},
            {"manifest": True},
            {"settingsVersion": 2},
        ):
            self.path.write_text(json.dumps(obj | change))
            with self.assertRaises(ValueError):
                register(self.path, self.store)
        self.assertEqual(list(self.store.iterdir()), [self.entry.folder])
        self.entry.verify()

    def test_links_and_size(self):
        self.program.unlink()
        self.program.symlink_to(FIXTURE)
        with self.assertRaises(ValueError):
            register(self.path, self.store)
        self.path.write_bytes(b" " * (LIMIT + 1))
        with self.assertRaises(ValueError):
            register(self.path, self.store)
        with self.assertRaises(ValueError):
            decode(b'{"seq":1,"seq":2}')

    async def test_approval_is_local_and_cannot_be_restored_by_rollback(self):
        branch = self.branch()
        shown = branch.preview()
        branch.approve(shown)
        duplicate = self.branch(replace(self.target, node="second"))
        with self.assertRaises(ValueError):
            duplicate.approve(shown)
        with self.assertRaises(ValueError):
            await duplicate.start()
        for changed in (
            replace(self.target, display="right"),
            replace(self.target, mode="identity"),
            replace(self.target, package=replace(self.entry, sha256="changed")),
        ):
            branch.configure(changed)
            branch.configure(self.target)
            with self.assertRaises(ValueError):
                branch.approve(shown)
            with self.assertRaises(ValueError):
                await branch.start()
            shown = branch.preview()
            branch.approve(shown)

    async def test_identity_round_trip_at_input_limit(self):
        branch = self.branch(replace(self.target, mode="identity"))
        branch.approve(branch.preview())
        await branch.start()
        empty = {"type": "input", "run": branch.run, "seq": 1, "text": ""}
        text = "x" * (LIMIT - len(json.dumps(empty).encode()))
        self.assertEqual(await branch.transform(text), text)
        self.assertEqual(await branch.transform("next"), "next")
        with self.assertRaisesRegex(ValueError, "input too large"):
            await branch.transform(text + "x")

    async def test_stop_before_start_revokes_approval_and_preview(self):
        branch = self.branch()
        shown = branch.preview()
        branch.approve(shown)
        await branch.stop()
        self.assertIsNone(branch.grant)
        self.assertNotEqual(branch.preview(), shown)
        with self.assertRaisesRegex(ValueError, "approval required"):
            await branch.start()
        with self.assertRaisesRegex(ValueError, "review the current target"):
            branch.approve(shown)
        branch.approve(branch.preview())
        await branch.start()

    async def test_order_empty_result_and_stop(self):
        branch = self.branch()
        branch.approve(branch.preview())
        await branch.start()
        proc = branch.process
        for text in ("  abc ", "日本語  ", "  ", "", "a\n "):
            self.assertEqual(await branch.transform(text), text.rstrip(" "))
        await branch.stop()
        self.assertEqual(proc.returncode, 0)
        with self.assertRaises(ValueError):
            await branch.transform("late")
        with self.assertRaises(ValueError):
            await branch.start()

    async def test_failure_does_not_stop_sibling_or_retry(self):
        sibling = self.branch(replace(self.target, node="other", mode="identity"))
        sibling.approve(sibling.preview())
        await sibling.start()
        for fault, error in (
            ("version", ValueError),
            ("sequence", ValueError),
            ("oversize", ValueError),
            ("truncate", EOFError),
            ("hang", TimeoutError),
        ):
            with self.subTest(fault=fault):
                branch = self.branch()
                branch.approve(branch.preview())
                with self.assertRaises(error):
                    await branch.start(fault=fault)
                    await branch.transform("x ")
                self.assertIsNone(branch.process)
                self.assertIsNone(branch.grant)
                self.assertEqual(await sibling.transform("x "), "x ")

    async def test_stop_during_input(self):
        branch = self.branch()
        branch.approve(branch.preview())
        await branch.start(fault="hang")
        proc = branch.process
        pending = asyncio.create_task(branch.transform("x "))
        async with asyncio.timeout(2):
            while not branch.seq:
                await asyncio.sleep(0)
            await branch.stop()
        with self.assertRaises((EOFError, OSError)):
            await pending
        self.assertIsNotNone(proc.returncode)
        self.assertIsNone(branch.process)

    async def test_tamper_before_publication_discards_result(self):
        branch = self.branch()
        branch.approve(branch.preview())
        await branch.start()
        exchange = branch.exchange

        async def changed(*args, **kwargs):
            result = await exchange(*args, **kwargs)
            (self.entry.folder / "fixture.py").unlink()
            return result

        with (
            patch.object(branch, "exchange", changed),
            self.assertRaises(FileNotFoundError),
        ):
            await branch.transform("x ")
        self.assertIsNone(branch.process)

    async def test_missing_copy_requires_new_approval_after_repair(self):
        branch = self.branch()
        branch.approve(branch.preview())
        shutil.rmtree(self.entry.folder)
        with self.assertRaises(FileNotFoundError):
            await branch.start()
        self.assertEqual(register(self.path, self.store), self.entry)
        with self.assertRaisesRegex(ValueError, "approval required"):
            await branch.start()

    async def test_busy_branch_rejects_burst(self):
        branch = self.branch()
        branch.approve(branch.preview())
        await branch.start(fault="hang")
        results = await asyncio.gather(
            branch.transform("a"), branch.transform("b"), return_exceptions=True
        )
        self.assertIsInstance(results[0], (EOFError, OSError, ValueError))
        self.assertIsInstance(results[1], ValueError)
        self.assertIsNone(branch.process)

    def test_file_picker_only_registers_and_cancel_does_nothing(self):
        from tools.plugin_lab.__main__ import main

        with (
            patch.object(sys, "argv", ["lab", "--store", str(self.store), "register"]),
            patch("platform.machine", return_value="x86_64"),
            patch("tools.plugin_lab.__main__.choose", side_effect=["", str(self.path)]),
            patch("tools.plugin_lab.__main__.register", wraps=register) as copy,
            patch("tools.plugin_lab.__main__.demo") as demo,
            patch("builtins.print"),
        ):
            main()
            copy.assert_not_called()
            main()
            copy.assert_called_once_with(self.path, self.store)
            demo.assert_not_called()

    async def test_approval_does_not_start_child(self):
        from tools.plugin_lab.__main__ import demo

        with (
            patch("builtins.input", side_effect=["no", "allow", "no"]),
            patch("builtins.print"),
            patch("asyncio.create_subprocess_exec") as spawn,
        ):
            await demo(self.entry, "left", "trim")
            await demo(self.entry, "left", "trim")
            spawn.assert_not_called()
