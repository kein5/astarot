"""One synthetic source, one in-flight request, one local display per branch."""

import asyncio
import json
import secrets
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

from .registry import LIMIT, Registration, decode, digest, require, snapshot

FIXTURE = Path(__file__).resolve().with_name("plugin.json")
# The bundled child echoes or shortens the text. Only the type name grows.
RESULT_LIMIT = LIMIT + len(b"result") - len(b"input")


@dataclass(frozen=True)
class Target:
    package: Registration
    node: str
    display: str
    mode: str = "trim"

    def check(self):
        require(
            self.display in ("left", "right") and self.mode in ("trim", "identity"),
            "unsupported display or mode",
        )
        require(self.package.sha256 == digest(snapshot(FIXTURE)), "display only")
        self.package.verify()


class Branch:
    def __init__(self, target):
        self.process = None
        self.lock = asyncio.Lock()
        self.configure(target)

    def configure(self, target):
        self.revoke()
        self.target = target

    def revoke(self):
        self.grant = None
        self.generation = secrets.token_hex(16)
        if self.process and self.process.returncode is None:
            try:
                self.process.kill()
            except ProcessLookupError:
                pass  # The child exited before its status reached the event loop.

    def preview(self):
        return self.generation, self.target

    def approve(self, shown):
        require(
            not self.lock.locked() and not self.process and shown == self.preview(),
            "review the current target",
        )
        self.target.check()
        self.grant = shown

    def check(self):
        require(self.grant == self.preview(), "approval required")
        self.target.check()

    async def exchange(self, kind, expected, **fields):
        proc = self.process
        data = json.dumps(
            dict(type=kind, run=self.run, **fields), ensure_ascii=False
        ).encode()
        require(len(data) <= LIMIT, "input too large")
        proc.stdin.write(len(data).to_bytes(4, "big") + data)
        await proc.stdin.drain()
        size = int.from_bytes(await proc.stdout.readexactly(4), "big")
        reply_limit = RESULT_LIMIT if expected == "result" else LIMIT
        require(0 < size <= reply_limit, "bad frame length")
        reply = decode(await proc.stdout.readexactly(size))
        require(
            isinstance(reply, dict)
            and reply.get("run") == self.run
            and reply.get("type") == expected,
            "unexpected reply",
        )
        return reply

    async def start(self, *, fault=""):
        require(not self.lock.locked(), "branch busy")
        async with self.lock:
            await self._start(fault)

    async def _start(self, fault):
        require(self.process is None, "stop the previous run first")
        try:
            self.check()
        except Exception:
            self.revoke()
            raise
        self.run = secrets.token_hex(16)
        self.seq = 0
        self.cwd = tempfile.TemporaryDirectory()
        try:
            async with asyncio.timeout(2):
                # No path, code, arguments or environment from the registered package.
                self.process = await asyncio.create_subprocess_exec(
                    sys.executable,
                    "-I",
                    "-S",
                    str(FIXTURE.with_name("fixture.py")),
                    fault,
                    stdin=asyncio.subprocess.PIPE,
                    stdout=asyncio.subprocess.PIPE,
                    stderr=asyncio.subprocess.DEVNULL,
                    cwd=self.cwd.name,
                    env={},
                    limit=LIMIT,
                )
                self.check()
                ready = await self.exchange("hello", "ready", major=1, minor=0)
                require(
                    type(ready.get("major")) is int
                    and ready["major"] == 1
                    and type(ready.get("minor")) is int
                    and ready["minor"] == 0,
                    "incompatible version",
                )
                self.check()
                await self.exchange("start", "started", mode=self.target.mode)
                self.check()
        except BaseException:
            await self.abort()
            raise

    async def transform(self, text):
        if self.lock.locked():
            self.revoke()
            raise ValueError("branch busy")
        async with self.lock:
            return await self._transform(text)

    async def _transform(self, text):
        require(self.process is not None, "branch stopped")
        try:
            async with asyncio.timeout(0.25):
                self.check()
                require(isinstance(text, str), "expected final text")
                self.seq += 1
                reply = await self.exchange("input", "result", seq=self.seq, text=text)
                self.check()
                require(
                    set(reply) == {"type", "run", "seq", "text"}
                    and type(reply["seq"]) is int
                    and reply["seq"] == self.seq
                    and isinstance(reply["text"], str),
                    "invalid result",
                )
                return reply["text"]
        except BaseException:
            await self.abort()
            raise

    async def abort(self):
        self.revoke()
        if self.process:
            await self.process.wait()
            self.process = None
        self.cwd.cleanup()

    async def stop(self):
        if self.lock.locked():
            self.revoke()
        async with self.lock:
            await self._stop()

    async def _stop(self):
        if self.process is None:
            self.revoke()
            return
        try:
            if self.grant:
                self.grant = None
                async with asyncio.timeout(0.5):
                    await self.exchange("stop", "stopped")
                    require(await self.process.wait() == 0, "child failed")
        finally:
            await self.abort()
