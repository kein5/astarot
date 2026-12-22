"""No test starts a stand-in program from a copy it wrote (#1073).

A copy is open for writing while it is written. A program that another test of the same process
starts at that moment holds that descriptor until it runs its own code, and on Linux starting the
copy then fails with "Text file busy" (ETXTBSY). So a test links the stand-in on Unix and copies it
only elsewhere, as `place` in native/speech-server/tests/builds.rs does.

This reads every Rust file git tracks that names a program of its own crate (`CARGO_BIN_EXE_`) and
finds each `fs::copy` without `#[cfg(not(unix))]` or `#[cfg(windows)]` right before it. It reads
text, so it does not see a copy in a file that does not name the program, a copy made without
`fs::copy`, or a program that a test writes itself and then starts.
"""
from pathlib import Path
import re
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[2]
PROGRAM = "CARGO_BIN_EXE_"
COMMENT = re.compile(r"//.*")
COPY = re.compile(r"(#\[cfg\((?:not\(unix\)|windows)\)\]\s*)?\b(?:\w+::)*fs::copy\b")
# The copies that cannot fail this way, one entry each: the file, the line as it is written, and why.
ALLOWED = {
    ("native/core/tests/realtime_servers.rs",
     'std::fs::copy(run.models.path().join("asr_gate.gguf"), &model).unwrap();'):
        "it copies a model file, which nothing starts",
    ("native/ops/tests/hardware_probe.rs",
     'std::fs::copy(env!("CARGO_BIN_EXE_fake-speech-devices"), path_of(dir.path(), mode)).unwrap();'):
        "every test of the file waits for all the copies, made once, before it starts a program",
}


def copies_on_unix(text):
    """(line number, line) of each copy that Unix also makes, in a file that names a program."""
    if PROGRAM not in text:
        return []
    code = COMMENT.sub("", text)
    numbers = [code.count("\n", 0, match.start()) for match in COPY.finditer(code) if not match.group(1)]
    lines = text.split("\n")
    return [(number + 1, lines[number].strip()) for number in numbers]


def rust_files():
    output = subprocess.run(["git", "ls-files", "-z", "*.rs"], cwd=ROOT, capture_output=True, check=True).stdout
    return [name for name in output.decode("utf-8").split("\0") if name and (ROOT / name).is_file()]


class CopiedStandInTests(unittest.TestCase):
    def test_no_test_starts_a_copied_stand_in(self):
        found = [(name, number, line) for name in rust_files()
                 for number, line in copies_on_unix((ROOT / name).read_text(encoding="utf-8"))]
        self.assertEqual([f"{name}:{number}: {line}" for name, number, line in found
                          if (name, line) not in ALLOWED], [],
                         "link the stand-in on Unix and put #[cfg(not(unix))] right before the copy (`Folder` "
                         "and `place` in native/speech-server/tests/builds.rs), or add the line to ALLOWED "
                         "with the reason it cannot fail")
        self.assertEqual(sorted((name, line) for name, _, line in found), sorted(ALLOWED),
                         "an entry of ALLOWED is for one copy: take out the entry of a copy that is gone, "
                         "and link a second copy")

    def test_a_copy_that_unix_also_makes_is_found(self):
        text = ('const FAKE: &str = env!("CARGO_BIN_EXE_fake-speech");\n'
                "// std::fs::copy(FAKE, to) in a comment\n"
                "std::fs::copy(FAKE, &binary).unwrap();\n"
                "#[cfg(not(unix))]\n"
                "std::fs::copy(FAKE, to).unwrap();\n"
                "#[cfg(windows)] // why\n"
                "fs::copy(FAKE, to).unwrap();\n"
                "#[cfg(unix)]\n"
                "fs::copy(FAKE, to).unwrap();\n")
        self.assertEqual(copies_on_unix(text), [
            (3, "std::fs::copy(FAKE, &binary).unwrap();"),
            (9, "fs::copy(FAKE, to).unwrap();"),
        ])
        self.assertEqual(copies_on_unix(text.replace(PROGRAM, "OTHER_")), [])


if __name__ == "__main__":
    unittest.main()
