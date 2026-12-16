"""Linux-only, two-file packages. Registration never authorizes execution."""

import hashlib
import json
import os
import re
import stat
import tempfile
from contextlib import ExitStack
from dataclasses import dataclass
from pathlib import Path

LIMIT = 65536
PROGRAM_LIMIT = 8 * 1024 * 1024
NODE = {"kind": "trim", "in": "text.final", "out": "text.final"}
ACCESS = {"input": ["text.final"], "purpose": "local-display"}
PROTOCOL = {"transport": "stdio", "major": 1, "minor": 0}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def decode(data):
    def unique(items):
        obj = dict(items)
        require(len(obj) == len(items), "duplicate field")
        return obj

    def invalid(_):
        raise ValueError("invalid number")

    return json.loads(
        data.decode("utf-8"),
        object_pairs_hook=unique,
        parse_constant=invalid,
        parse_float=invalid,
    )


def manifest(data):
    obj = decode(data)
    require(isinstance(obj, dict), "expected a manifest object")
    fixed = {"manifest": 1, "node": NODE, "access": ACCESS, "protocol": PROTOCOL}
    fields = {"id", "version", "license", "os", "arch", "program"}
    require(obj.keys() == fields | fixed.keys(), "unexpected or missing field")
    for key, value in fixed.items():
        require(
            json.dumps(obj[key], sort_keys=True) == json.dumps(value, sort_keys=True),
            f"unsupported {key}",
        )
    for key in fields:
        require(
            isinstance(obj[key], str)
            and re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.+-]{0,127}", obj[key]),
            f"invalid {key}",
        )
    require(obj["program"].lower() != "plugin.json", "program name collision")
    return obj


def snapshot(selected):
    """Open each component relative to a pinned directory, including the selected folder."""
    require(
        os.name == "posix" and hasattr(os, "O_NOFOLLOW"),
        "requires POSIX no-follow opens",
    )
    require(selected.name == "plugin.json", "select plugin.json")
    with ExitStack() as stack:
        directory = None
        for part in selected.absolute().parent.parts:
            require(part != "..", "parent traversal")
            directory = os.open(
                part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=directory
            )
            stack.callback(os.close, directory)

        def read(name, limit):
            info = os.stat(name, dir_fd=directory, follow_symlinks=False)
            require(
                stat.S_ISREG(info.st_mode) and info.st_nlink == 1,
                "expected a regular file with a single link",
            )
            fd = os.open(
                name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory
            )
            with os.fdopen(fd, "rb") as stream:
                require(os.path.samestat(info, os.fstat(fd)), "file changed")
                data = stream.read(limit + 1)
                require(0 < len(data) <= limit, "empty or oversized file")
                return data

        data = read(selected.name, LIMIT)
        program = manifest(data)["program"]
        return {selected.name: data, program: read(program, PROGRAM_LIMIT)}


def digest(files):
    result = hashlib.sha256()
    for name, data in sorted(files.items()):
        for part in (name.encode(), data):
            result.update(len(part).to_bytes(8, "big"))
            result.update(part)
    return result.hexdigest()


@dataclass(frozen=True)
class Registration:
    folder: Path
    sha256: str

    def verify(self):
        files = snapshot(self.folder / "plugin.json")
        require(digest(files) == self.sha256, "registered files changed")
        return files


def register(selected, store):
    files = snapshot(selected)
    key = digest(files)
    store.mkdir(mode=0o700, parents=True, exist_ok=True)
    target = store / key
    entry = Registration(target, key)
    if not target.exists():
        with tempfile.TemporaryDirectory(dir=store) as tmp:
            for name, data in files.items():
                (Path(tmp) / name).write_bytes(data)
            Path(tmp).rename(target)
    entry.verify()
    return entry
