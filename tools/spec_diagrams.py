#!/usr/bin/env python3
"""Generate the diagram pages of the specification's reference (docs/spec/reference/).

Each diagram in DIAGRAMS is a page of its own, made from sources in the repository and committed
next to the other generated reference pages (decision 1 of docs/design/reference-diagrams/README.md).
A page holds Mermaid diagrams and tables that give the same content as text, the English version
first and the Japanese version after it (decision 5): the labels inside the diagrams are English
in both versions, and the headings, the text, the tables and each diagram's accessible title and
description are in the version's language.

    python tools/spec_diagrams.py --write                  # regenerate every page
    python tools/spec_diagrams.py --check                  # exit 1 when a source has a problem or a page is out of date
    python tools/spec_diagrams.py --check --only <name>    # one diagram (repeat --only for more)

The helpers below keep every page to the rules tools/component_map.py set for Mermaid 11 and 12:
a note at the top that names the tool, the sources and the command; quoted labels with the
characters that would end or mark them up escaped (#amp; #quot; #lt; #gt;); node ids that are not
Mermaid keywords; subgraph titles on one line (Mermaid 11 hides a second line behind the nodes);
the ELK setting that keeps dashed lines dashed in Mermaid 12 on a flowchart with one; accTitle
and accDescr in every diagram; and output that is the same on every system, in a fixed order with
LF line endings. A page is checked against tools/bilingual_docs.py before it is written.

Only the standard library is used (tomllib needs Python 3.11), so that `check --scope tooling`
runs it on Windows, where CI has no Rust. Messages are ASCII apart from quoted values, and stdout
replaces what a Windows console cannot print.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from collections.abc import Callable, Iterable
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import bilingual_docs  # noqa: E402

TOOL = PurePosixPath("tools/spec_diagrams.py")
COMMAND = "python tools/spec_diagrams.py --write"
LANGS = ("en", "ja")

# The words Mermaid's flowchart and state diagram grammars read as keywords, in lower case: a node
# or state with one of them as its id ends the diagram or changes its meaning.
RESERVED_IDS = frozenset({
    # flowchart
    "end", "graph", "flowchart", "subgraph", "direction", "style", "class", "classdef", "click",
    "linkstyle", "default", "acctitle", "accdescr", "call", "href",
    # stateDiagram-v2
    "state", "note", "as", "fork", "join", "choice", "hide", "scale", "concurrent",
})
NODE_ID = re.compile(r"[A-Za-z][A-Za-z0-9_]*")
KINDS = ("flowchart TB", "flowchart LR", "stateDiagram-v2")
# A flowchart's dashed link, with or without an arrow head and a label.
DASHED = re.compile(r"\s-\.+-?>?(?:\|.*?\|)?\s")


class Text(NamedTuple):
    """A text in both languages."""

    en: str
    ja: str

    def __call__(self, lang: str) -> str:
        return self.en if lang == "en" else self.ja


@dataclass
class Report:
    """What a diagram's build found. A page with an error is not written."""

    errors: list[str] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)

    def error(self, message: str) -> None:
        self.errors.append(message)

    def warning(self, message: str) -> None:
        self.warnings.append(f"warning: {message}")


@dataclass(frozen=True)
class Diagram:
    """A generated page: its name for --only, where it goes, what it is made from and how."""

    name: str
    page: PurePosixPath
    # The sources, as the note at the top of the page names them.
    sources: str
    # The page's text from the repository at the root given, or None when the sources have a problem
    # (each one reported).
    build: Callable[[Path, Report], str | None]


# The pages this tool makes, in the order it makes them. Each diagram is added by its own module of
# code below.
DIAGRAMS: tuple[Diagram, ...] = ()


# --- text for Mermaid and for Markdown ----------------------------------------------------------------

def mermaid_text(value: str) -> str:
    """Text for a quoted Mermaid label, with the characters that would end or mark up the label escaped."""
    return value.replace("&", "#amp;").replace('"', "#quot;").replace("<", "#lt;").replace(">", "#gt;")


def one_line(value: str, what: str, report: Report) -> str:
    """`value` when it is one line of text without spaces at either end; otherwise an error."""
    if not value or value != value.strip() or "\n" in value or "\r" in value:
        report.error(f"{what} must be one line of text without spaces at either end: {value!r}")
    return value


def node_id(value: str, what: str, report: Report) -> str:
    """`value` when Mermaid can take it as a node or state id; otherwise an error."""
    if not NODE_ID.fullmatch(value):
        report.error(f"{what}: id {value!r} must be letters, digits and '_', starting with a letter")
    elif value.lower() in RESERVED_IDS:
        report.error(f"{what}: id {value!r} is a Mermaid keyword")
    return value


def subgraph(identifier: str, title: str, what: str, report: Report) -> str:
    """The line that opens a flowchart's subgraph, with its title kept on one line."""
    node_id(identifier, what, report)
    one_line(title, f"{what}: the subgraph's title", report)
    if re.search(r"<br\s*/?>", title, re.IGNORECASE):
        report.error(f"{what}: the subgraph's title must stay on one line (Mermaid 11 hides a second line)")
    return f'subgraph {identifier}["{mermaid_text(title)}"]'


def mermaid(kind: str, title: str, description: str, body: Iterable[str], report: Report) -> list[str]:
    """A Mermaid block of `kind` with its accessible title and description and the lines of `body`
    (indented by the caller). A flowchart with a dashed link gets the setting that keeps it dashed."""
    if kind not in KINDS:
        report.error(f"diagram kind {kind!r} is not one of {', '.join(KINDS)}")
    one_line(title, "accTitle", report)
    one_line(description, "accDescr", report)
    body = list(body)
    lines = ["```mermaid"]
    # Mermaid 12 lays a flowchart out with ELK, which draws a hop where two lines cross and then
    # redraws the dashed line of a hop as a solid one; the front matter turns the hops off. Mermaid
    # 11 ignores the setting.
    if kind.startswith("flowchart") and any(DASHED.search(f" {line} ") for line in body):
        lines += ["---", "config:", "  elk:", "    lineHops: false", "---"]
    lines += [kind, f"  accTitle: {title}", f"  accDescr: {description}", *body, "```"]
    return lines


def cell(value: str) -> str:
    """Text for a Markdown table cell: on one line, with '|' escaped and no HTML tags."""
    return re.sub(r"\s+", " ", value).replace("|", "\\|").replace("<", "&lt;").replace(">", "&gt;").strip()


def code(value: str) -> str:
    """Inline code for a table cell."""
    return f"`{value}`"


def table(head: Iterable[str], rows: Iterable[Iterable[str]]) -> list[str]:
    """A Markdown table. The cells are given as they are to be written (see `cell`)."""
    head = list(head)
    return ["| " + " | ".join(head) + " |", "|" + "|".join("---" for _ in head) + "|",
            *("| " + " | ".join(row) + " |" for row in rows)]


# --- the page ---------------------------------------------------------------------------------------

def note(diagram: Diagram) -> str:
    return (f"<!-- Generated by {TOOL} from {diagram.sources}. Do not edit by hand; "
            f"run `{COMMAND}`. -->")


def page(diagram: Diagram, title: Text, version: Callable[[str], list[str]], report: Report) -> str:
    """The page: the note, the English version under `title.en` with the link to the Japanese one,
    the divider, then the Japanese version under `title.ja` and the suffix bilingual_docs reads.
    `version(lang)` gives the lines of a version below its title."""
    japanese_title = title.ja + bilingual_docs.JA_SUFFIX
    lines = [note(diagram), "", f"# {title.en}", "",
             f"[日本語版](#{bilingual_docs.anchor(japanese_title)})", "", *version("en")]
    while lines[-1] == "":
        lines.pop()
    lines += ["", bilingual_docs.DIVIDER, "", f"# {japanese_title}", "", *version("ja")]
    text = "\n".join(line.rstrip() for line in lines).rstrip("\n") + "\n"
    for problem in bilingual_problems(diagram.page, text):
        report.error(f"{diagram.page} would not pass {PurePosixPath('tools/bilingual_docs.py')}: {problem}")
    return text


def bilingual_problems(path: PurePosixPath, text: str) -> list[str]:
    """What tools/bilingual_docs.py would report on `text` at `path`."""
    with tempfile.TemporaryDirectory() as folder:
        file = Path(folder, path)
        file.parent.mkdir(parents=True)
        file.write_text(text, encoding="utf-8", newline="\n")
        errors: list[str] = []
        bilingual_docs.check_file(Path(folder), path.as_posix(), errors)
    return errors


# --- command line -----------------------------------------------------------------------------------

def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def main(argv: list[str] | None = None, root: Path = ROOT, diagrams: tuple[Diagram, ...] | None = None) -> int:
    diagrams = DIAGRAMS if diagrams is None else diagrams
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--write", action="store_true", help="regenerate the pages")
    mode.add_argument("--check", action="store_true",
                      help="exit 1 when a source has a problem or a page is out of date")
    parser.add_argument("--only", action="append", metavar="NAME", choices=[d.name for d in diagrams],
                        help="only this diagram: " + (", ".join(d.name for d in diagrams) or "none yet"))
    args = parser.parse_args(argv)
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(errors="backslashreplace")

    failed = False
    for diagram in diagrams:
        if args.only and diagram.name not in args.only:
            continue
        report = Report()
        expected = diagram.build(root, report)
        if expected is not None and not report.errors:
            path = root / diagram.page
            try:
                current = path.read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError):
                current = None
            if args.write and current != expected:
                write(path, expected)
                print(f"wrote {diagram.page}")
            elif args.check and current != expected:
                report.error(f"{diagram.page} is out of date with {diagram.sources}; run {COMMAND}")
        elif not report.errors:
            report.error(f"{diagram.name}: the page could not be made")
        for message in (*report.warnings, *report.errors):
            print(message)
        failed |= bool(report.errors)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
