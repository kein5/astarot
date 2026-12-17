"""The ledger of the Rust lines no test runs on purpose (tools/rust_coverage_exclusions.toml), for
tools/rust_coverage.py.

Three parts:

- Reading it (`load`). A ledger that cannot be read, or an entry of the wrong form, is an error:
  the entry's own fields are wrong, whatever the sources say.
- Checking it against the sources (`stale`). Each entry names a function and lines, with the
  fingerprint of those lines' text. An entry whose file, function or text no longer matches is
  stale: its lines count again. The warning names the entry and suggests new line numbers only
  when the same text matches exactly one location in the named functions.
- Counting its lines the way llvm-cov counts lines (`count_lines`). llvm-cov's line figure for a
  file is the sum of its functions' line counts (a generic function's instantiations count once,
  with the most lines and the most covered), so a line with a closure on it counts once for each.
  The figures without the ledger's lines are counted the same way, from the functions' regions
  of `cargo llvm-cov report --json`, and only where the count of the whole file comes out as
  llvm-cov's own.
"""
from __future__ import annotations

import hashlib
import re
import tomllib
from collections import defaultdict
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LEDGER = ROOT / "tools" / "rust_coverage_exclusions.toml"

# Every kind's lines are left out of the figures (decision of 2026-12-02). The not-found ones are
# counted apart, because a search that did not reach a line does not prove that no input does.
LEFT_OUT = ("unreachable", "guard", "model", "wrapper")
NOT_FOUND = "not-found"
ENTRY_KINDS = (*LEFT_OUT, NOT_FOUND)
FIELDS = ("crate", "file", "function", "lines", "fingerprint", "kind", "reason")
FINGERPRINT = re.compile(r"[0-9a-f]{12}")
CONTROL = re.compile(r"[\x00-\x1f\x7f]")
LINES = re.compile(r"\s*\d+(\s*-\s*\d+)?(\s*,\s*\d+(\s*-\s*\d+)?)*\s*")


def escape_controls(text: str) -> str:
    """Control characters shown as \\xNN, and `##[` as `#\\x23[`: a line break in text printed
    to CI's log would start a line of its own, where GitHub reads workflow commands (`::`), and the
    runner also reads the older `##[command]` anywhere in a line."""
    return CONTROL.sub(lambda char: f"\\x{ord(char[0]):02x}", text).replace("##[", "#\\x23[")


class LedgerError(Exception):
    """The ledger cannot be read, or entries have the wrong form. `problems` are (line, message),
    with control characters escaped, since a message may quote the ledger (an unknown key)."""

    def __init__(self, problems: list[tuple[int, str]]):
        self.problems = [(line, escape_controls(message)) for line, message in problems]
        super().__init__("; ".join(message for _, message in self.problems))


@dataclass(frozen=True)
class Entry:
    number: int  # 1-based, in the order of the ledger
    line: int  # the line of its [[exclusions]] header
    crate: str
    file: str
    functions: tuple[str, ...]
    ranges: tuple[tuple[int, int], ...]
    fingerprint: str
    kind: str
    reason: str

    @property
    def lines(self) -> list[int]:
        return [line for first, last in self.ranges for line in range(first, last + 1)]

    @property
    def path(self) -> Path:
        return ROOT / self.crate / self.file

    @property
    def resolved(self) -> Path | None:
        """The file, resolved, or None when it lies outside the crate's folder (through a link)."""
        return contained(self.crate, self.file)

    def where(self) -> str:
        return f"entry {self.number} ({self.crate}/{self.file}, {', '.join(self.functions)}, lines {show_ranges(self.ranges)})"


@dataclass
class Stale:
    entry: Entry
    message: str


def show_ranges(ranges) -> str:
    return ", ".join(str(first) if first == last else f"{first}-{last}" for first, last in ranges)


def parse_ranges(text: str) -> tuple[tuple[int, int], ...] | None:
    """"84" or "205-206, 230-252" as ((first, last), ...), ascending and apart; None otherwise."""
    if not LINES.fullmatch(text):
        return None
    ranges = []
    for part in text.split(","):
        first, _, last = part.partition("-")
        try:
            ranges.append((int(first), int(last or first)))
        except ValueError:  # more digits than Python converts (4,300)
            return None
    for index, (first, last) in enumerate(ranges):
        if first < 1 or last < first or (index and first <= ranges[index - 1][1]):
            return None
    return tuple(ranges)


def fingerprint(source_lines: list[str], ranges) -> str:
    """The first 12 hex digits of the SHA-256 of the lines' text, each trimmed, joined by line
    feeds. Indentation does not change it; any other edit of the lines does."""
    text = "\n".join(source_lines[line - 1].strip() for first, last in ranges for line in range(first, last + 1))
    return hashlib.sha256(text.encode("utf-8")).hexdigest()[:12]


def relative_inside(text: str) -> bool:
    path = Path(text)
    return not path.is_absolute() and not path.drive and ".." not in path.parts


def contained(crate: str, file: str) -> Path | None:
    """ROOT/crate/file resolved, if the crate's folder is inside the repository and the file inside
    the crate's folder once links are followed; otherwise None. Nothing outside is read."""
    folder = (ROOT / crate).resolve()
    path = (ROOT / crate / file).resolve()
    if not folder.is_relative_to(ROOT.resolve()) or not path.is_relative_to(folder):
        return None
    return path


def source_lines(path: Path) -> list[str] | None:
    try:
        return path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeDecodeError):
        return None


def load(path: Path = LEDGER) -> list[Entry]:
    """The ledger's entries, or LedgerError listing every problem of its form."""
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        raise LedgerError([(0, f"{relative(path)} is missing")]) from None
    except (OSError, UnicodeDecodeError) as error:
        raise LedgerError([(0, f"{relative(path)} cannot be read: {error}")]) from None
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        found = re.search(r"at line (\d+)", str(error))
        raise LedgerError([(int(found[1]) if found else 0, f"not valid TOML: {error}")]) from None
    problems = [(0, f"unknown key `{key}` (only [[exclusions]] tables belong here)") for key in data if key != "exclusions"]
    tables = data.get("exclusions", [])
    if not isinstance(tables, list) or not all(isinstance(table, dict) for table in tables):
        raise LedgerError([*problems, (0, "`exclusions` must be [[exclusions]] tables")])
    headers = [number for number, line in enumerate(text.splitlines(), 1) if re.match(r"\s*\[\[\s*exclusions\s*\]\]", line)]
    entries = []
    for number, table in enumerate(tables, 1):
        line = headers[number - 1] if number <= len(headers) else 0
        entry, wrong = read_entry(number, line, table)
        problems += [(line, f"entry {number}: {message}") for message in wrong]
        if entry:
            entries.append(entry)
    problems += overlaps(entries)
    if problems:
        raise LedgerError(problems)
    return entries


def read_entry(number: int, line: int, table: dict) -> tuple[Entry | None, list[str]]:
    wrong = [f"unknown field `{key}`" for key in table if key not in FIELDS]
    values = {}
    for key in FIELDS:
        value = table.get(key)
        if isinstance(value, str) and (CONTROL.search(value) or "##[" in value):
            # A line break would start a line of its own in CI's log, where GitHub reads workflow
            # commands, and the runner reads the older `##[command]` anywhere in a line.
            wrong.append(f"`{key}` must not contain control characters such as line breaks, or `#` twice before `[`")
        elif isinstance(value, str) and value.strip():
            values[key] = value.strip()
        elif key != "fingerprint" or key in table:
            wrong.append(f"`{key}` must be a non-empty string")
    for key, where in (("crate", "the repository"), ("file", "the crate's folder")):
        if key in values and not relative_inside(values[key]):
            wrong.append(f"`{key}` must be a relative path inside {where}")
            values.pop(key)
    ranges = parse_ranges(values["lines"]) if "lines" in values else None
    if "lines" in values and ranges is None:
        wrong.append('`lines` must be line numbers and ranges such as "84" or "205-206, 230-252", ascending and apart')
    if "kind" in values and values["kind"] not in ENTRY_KINDS:
        wrong.append(f"`kind` must be one of {', '.join(ENTRY_KINDS)}")
    if "fingerprint" in values and not FINGERPRINT.fullmatch(values["fingerprint"]):
        wrong.append("`fingerprint` must be 12 lowercase hex digits")
    elif "fingerprint" not in table:
        # A new entry: give the fingerprint of the lines as they are now to copy in.
        path = contained(values["crate"], values["file"]) if {"crate", "file"} <= values.keys() else None
        lines = source_lines(path) if path else None
        now = f': for lines {show_ranges(ranges)} as they are now, write fingerprint = "{fingerprint(lines, ranges)}"' \
            if lines and ranges and ranges[-1][1] <= len(lines) else ""
        wrong.append(f"`fingerprint` is missing{now}")
    if wrong:
        return None, wrong
    functions = tuple(name.strip() for name in values["function"].split(",") if name.strip())
    return Entry(number, line, values["crate"], values["file"], functions, ranges, values["fingerprint"],
                 values["kind"], values["reason"]), []


def overlaps(entries: list[Entry]) -> list[tuple[int, str]]:
    """Each entry with a line an earlier entry has too, by the resolved file ("src/lib.rs" and
    "./src/lib.rs" are one file, and the figures merge them). The ranges are compared as ranges,
    never expanded: a range of a billion lines costs no more than one of a single line."""
    seen: dict[Path, list[tuple[int, int, int]]] = defaultdict(list)
    problems = []
    for entry in entries:
        earlier = seen[entry.path.resolve()]
        shared = [(max(first, other_first), other) for first, last in entry.ranges
                  for other_first, other_last, other in earlier if first <= other_last and other_first <= last]
        if shared:
            line, other = min(shared)
            problems.append((entry.line, f"entry {entry.number}: line {line} of {entry.file} is in entry {other} too"))
        earlier += [(first, last, entry.number) for first, last in entry.ranges]
    return problems


def relative(path: Path) -> str:
    try:
        # Both resolved: a short or linked name of the same folder (Windows' RUNNER~1, macOS'
        # /private/var) must not make it look outside.
        return path.resolve().relative_to(ROOT.resolve()).as_posix()
    except ValueError:
        return str(path)


# ---- Rust functions in a source file --------------------------------------------------------------

CHAR = re.compile(r"'(?:[^'\\\n]|\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]{1,6}\}|.))'")
RAW_STRING = re.compile(r'(?:b|c)?r(#*)"')


def mask(text: str) -> str:
    """The source with its comments and the insides of its string and character literals blanked,
    line breaks kept, so that the braces and names left are the code's."""
    out = list(text)
    n = len(text)

    def blank(start: int, end: int) -> None:
        for k in range(start, end):
            if out[k] != "\n":
                out[k] = " "

    i = 0
    while i < n:
        if text.startswith("//", i):
            end = text.find("\n", i)
            end = n if end < 0 else end
        elif text.startswith("/*", i):
            depth, end = 1, i + 2
            while end < n and depth:
                if text.startswith("/*", end):
                    depth, end = depth + 1, end + 2
                elif text.startswith("*/", end):
                    depth, end = depth - 1, end + 2
                else:
                    end += 1
        elif (raw := RAW_STRING.match(text, i)) and not (i and (text[i - 1].isalnum() or text[i - 1] == "_")):
            close = text.find('"' + raw[1], raw.end())
            end = n if close < 0 else close + 1 + len(raw[1])
        elif text[i] == '"':
            end = i + 1
            while end < n and text[end] != '"':
                end += 2 if text[end] == "\\" else 1
            end = min(end + 1, n)
        elif text[i] == "'" and (char := CHAR.match(text, i)):
            end = char.end()
        else:
            i += 1
            continue
        blank(i, end)
        i = end
    return "".join(out)


def braces(code: str) -> dict[int, int]:
    """Each `{` of masked code -> its `}` (the end of the code when it is not closed)."""
    pairs, stack = {}, []
    for index, char in enumerate(code):
        if char == "{":
            stack.append(index)
        elif char == "}" and stack:
            pairs[stack.pop()] = index
    for index in stack:
        pairs[index] = len(code) - 1
    return pairs


def body_start(code: str, start: int) -> int | None:
    """Where the body of the item whose header starts at `start` opens: its first `{` outside
    parentheses and brackets, or None when a `;` comes first (a declaration without a body)."""
    depth = 0
    for index in range(start, len(code)):
        char = code[index]
        if char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
        elif depth <= 0 and char == "{":
            return index
        elif depth <= 0 and char == ";":
            return None
    return None


def self_type(header: str) -> str | None:
    """The name of the type an `impl` header is for (`impl<T> Trait for a::Type<T> where ...`)."""
    header = header.strip()
    if header.startswith("<"):
        depth = 0
        for index, char in enumerate(header):
            depth += {"<": 1, ">": -1}.get(char, 0)
            if depth == 0:
                header = header[index + 1:]
                break
    header = re.split(r"\bwhere\b", header)[0]
    parts = re.split(r"\bfor\b(?!\s*<)", header)
    found = re.match(r"[\s&]*(?:'\w+\s+)?(?:mut\s+)?(?:dyn\s+)?((?:\w+\s*::\s*)*\w+)", parts[-1])
    return re.split(r"\s*::\s*", found[1])[-1] if found else None


def functions(text: str) -> dict[str, list[tuple[int, int]]]:
    """The first and last line of each function with a body, under its name and, inside an `impl`
    or `trait`, under `Type::name` too."""
    code = mask(text)
    pairs = braces(code)
    line_of = [0] * (len(code) + 1)
    line = 1
    for index, char in enumerate(code):
        line_of[index] = line
        if char == "\n":
            line += 1
    line_of[len(code)] = line
    owners = []  # (open, close, type name)
    # Only an item at the start of a line: `impl Trait` in a signature is a type, not a block.
    for found in re.finditer(r"^[ \t]*(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?(impl|trait)\b", code, re.M):
        start = body_start(code, found.end())
        if start is None:
            continue
        header = code[found.end():start]
        if found[1] == "impl":
            name = self_type(header)
        else:
            named = re.match(r"\s*(\w+)", header)
            name = named[1] if named else None
        if name:
            owners.append((start, pairs[start], name))
    spans: dict[str, list[tuple[int, int]]] = defaultdict(list)
    for found in re.finditer(r"\bfn\s+(?:r#)?(\w+)", code):
        start = body_start(code, found.end())
        if start is None:
            continue
        span = (line_of[found.start()], line_of[pairs[start]])
        spans[found[1]].append(span)
        inside = [owner for owner in owners if owner[0] < found.start() < owner[1]]
        if inside:
            spans[f"{max(inside)[2]}::{found[1]}"].append(span)
    return dict(spans)


# ---- The ledger against the sources ----------------------------------------------------------------

def stale(entries: list[Entry], crates) -> list[Stale]:
    """The entries that no longer match the sources, each with what does not match."""
    found = []
    cache: dict[Path, tuple[list[str] | None, dict]] = {}
    for entry in entries:
        if entry.crate not in crates:
            found.append(Stale(entry, f"{entry.crate} is not a crate of the workspace (tools/dev.py's CARGO_MEMBERS)"))
            continue
        path = entry.resolved
        if path is None:
            found.append(Stale(entry, f"{entry.crate}/{entry.file} is outside the crate's folder once links are followed, so it is not read"))
            continue
        if path not in cache:
            lines = source_lines(path)
            cache[path] = (lines, functions("\n".join(lines)) if lines is not None else {})
        lines, spans = cache[path]
        if lines is None:
            found.append(Stale(entry, f"{entry.crate}/{entry.file} is missing or unreadable"))
            continue
        message = mismatch(entry, lines, spans)
        if message:
            found.append(Stale(entry, message))
    return found


def inside(ranges, entry: Entry, spans: dict, length: int) -> bool:
    """Whether every range is in the file and inside one of the entry's functions."""
    named = [span for name in entry.functions for span in spans.get(name, [])]
    return all(last <= length and any(start <= first and last <= end for start, end in named) for first, last in ranges)


def mismatch(entry: Entry, lines: list[str], spans: dict) -> str | None:
    missing = [name for name in entry.functions if name not in spans]
    if missing:
        return f"no function {', '.join(f'`{name}`' for name in missing)} in {entry.file}"
    if inside(entry.ranges, entry, spans, len(lines)) and fingerprint(lines, entry.ranges) == entry.fingerprint:
        return None
    # Only the shifts that bring the first line into one of the named functions: the search costs
    # the size of those functions, not of the file.
    first = entry.ranges[0][0]
    named = [span for name in entry.functions for span in spans[name]]
    shifts = {line - first for start, end in named for line in range(start, end + 1)}
    match = None
    for shift in shifts:
        moved = tuple((first + shift, last + shift) for first, last in entry.ranges)
        if shift and inside(moved, entry, spans, len(lines)) and fingerprint(lines, moved) == entry.fingerprint:
            if match is not None:
                return "the same text matches multiple locations: check which lines the reason applies to"
            match = moved
    if match is not None:
        return f'the lines moved: the same text is now at lines = "{show_ranges(match)}"'
    if not inside(entry.ranges, entry, spans, len(lines)):
        return f"lines {show_ranges(entry.ranges)} are not inside {' or '.join(f'`{name}`' for name in entry.functions)}"
    return (f'the text of the lines changed: check that the reason still holds, then write '
            f'fingerprint = "{fingerprint(lines, entry.ranges)}"')


# ---- Lines as llvm-cov counts them --------------------------------------------------------------------

CODE, SKIPPED, GAP = 0, 2, 3


@dataclass
class Segment:
    line: int
    col: int
    count: int
    has_count: bool
    entry: bool
    gap: bool


def segments(regions: list[dict]) -> list[Segment]:
    """llvm-cov's segments of one function's regions (SegmentBuilder in llvm/lib/ProfileData/
    Coverage/CoverageMapping.cpp): sorted, regions of the same span combined, then cut where a
    region starts or ends."""
    regions = sorted(regions, key=lambda r: (r["start"], tuple(-x for x in r["end"]), r["kind"]))
    combined: list[dict] = []
    for region in regions:
        if combined and combined[-1]["start"] == region["start"] and combined[-1]["end"] == region["end"]:
            if region["kind"] == combined[-1]["kind"]:
                combined[-1]["count"] += region["count"]
            continue
        combined.append(dict(region))
    out: list[Segment] = []
    active: list[dict] = []

    def start(region: dict, at: tuple[int, int], entry: bool, skipped: bool = False) -> None:
        has_count = not skipped and region["kind"] != SKIPPED
        if out and not entry and not skipped:
            last = out[-1]
            if last.has_count == has_count and last.count == region["count"] and not last.entry:
                return
        count = region["count"] if has_count else 0
        out.append(Segment(at[0], at[1], count, has_count, entry, has_count and region["kind"] == GAP))

    def complete(at: tuple[int, int] | None, first: int) -> None:
        nonlocal active
        active = active[:first] + sorted(active[first:], key=lambda r: r["end"])
        for index in range(first + 1, len(active)):
            completed = active[index]
            where = active[index - 1]["end"]
            if at is not None and where == at:
                break
            if where == completed["end"]:
                continue
            for later in active[index + 1:]:
                if completed["end"] == later["end"]:
                    completed = later
            start(completed, where, False)
        last = active[-1]
        if first and last["end"] != at:
            start(active[first - 1], last["end"], False)
        elif not first and (at is None or at != last["end"]):
            start(last, last["end"], False, True)
        active = active[:first]

    for index, region in enumerate(combined):
        at = region["start"]
        done = [r for r in active if r["end"] <= at]
        if done:
            active = [r for r in active if not r["end"] <= at] + done
            complete(at, len(active) - len(done))
        gap = region["kind"] == GAP
        if at == region["end"]:
            skipped = index + 1 == len(combined) or region["kind"] == SKIPPED
            start(active[-1] if active else region, at, not gap, skipped)
            if skipped and active:
                start(active[-1], at, False)
            continue
        if index + 1 == len(combined) or at != combined[index + 1]["start"]:
            start(region, at, not gap)
        active.append(region)
    if active:
        complete(None, 0)
    return out


def line_counts(segs: list[Segment]) -> dict[int, int]:
    """Each line llvm-cov counts -> its execution count (LineCoverageIterator and
    LineCoverageStats in the same file)."""
    counts: dict[int, int] = {}
    if not segs:
        return counts
    index, line, wrapped, current = 0, segs[0].line, None, []
    while index < len(segs):
        if current:
            wrapped = current[-1]
        current = []
        while index < len(segs) and segs[index].line == line:
            current.append(segs[index])
            index += 1
        starts = [s for s in current if not s.gap and s.has_count and s.entry]
        skipped = bool(current) and not current[0].has_count and current[0].entry
        mapped = not skipped and ((wrapped is not None and wrapped.has_count) or bool(starts))
        mapped = mapped or any(s.entry and s.has_count for s in current)
        if mapped:
            count = wrapped.count if wrapped is not None else 0
            for s in starts:
                count = max(count, s.count)
            counts[line] = count
        line += 1
    return counts


@dataclass
class FileLines:
    """A file's lines as llvm-cov counts them, each [count, covered]: all of them, without the
    lines of the kinds in LEFT_OUT, and without any of the ledger's lines (the not-found ones too).
    The differences are what each part leaves out. `ran` is each line any function ran."""
    all: list[int] = field(default_factory=lambda: [0, 0])
    without_left_out: list[int] = field(default_factory=lambda: [0, 0])
    kept: list[int] = field(default_factory=lambda: [0, 0])
    ran: set[int] = field(default_factory=set)

    @property
    def left_out(self) -> list[int]:
        return [whole - part for whole, part in zip(self.all, self.without_left_out)]

    @property
    def not_found(self) -> list[int]:
        return [whole - part for whole, part in zip(self.without_left_out, self.kept)]


def count_lines(export: dict, wanted: dict[Path, tuple[set[int], set[int]]]) -> dict[Path, FileLines]:
    """For each file of `wanted` (path -> (left-out lines, not-found lines)) that the export has,
    its lines counted as llvm-cov counts them."""
    resolved = {path.resolve(): path for path in wanted}
    groups: dict[Path, dict[tuple[int, int], list[list[dict]]]] = defaultdict(lambda: defaultdict(list))
    for function in export.get("functions", []):
        names = function.get("filenames") or []
        regions = [r for r in function.get("regions", []) if r[5] == 0]
        if not names or not regions:
            continue
        path = resolved.get(Path(names[0]).resolve())
        if path is None:
            continue
        groups[path][(regions[0][0], regions[0][1])].append(
            [{"start": (r[0], r[1]), "end": (r[2], r[3]), "count": r[4], "kind": r[7]} for r in regions])
    out = {}
    for path, instantiations in groups.items():
        left_out, not_found = wanted[path]
        lines = FileLines()
        for group in instantiations.values():
            best = {"all": [0, 0], "without_left_out": [0, 0], "kept": [0, 0]}
            for regions in group:
                counts = line_counts(segments(regions))
                lines.ran.update(line for line, count in counts.items() if count)
                for key, keep in (("all", lambda _: True), ("without_left_out", lambda line: line not in left_out),
                                  ("kept", lambda line: line not in left_out and line not in not_found)):
                    chosen = [count for line, count in counts.items() if keep(line)]
                    best[key][0] = max(best[key][0], len(chosen))
                    best[key][1] = max(best[key][1], sum(1 for count in chosen if count))
            for key in best:
                total = getattr(lines, key)
                total[0] += best[key][0]
                total[1] += best[key][1]
        out[path] = lines
    return out
