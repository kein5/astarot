"""The tests that the spec's tables name exist.

docs/spec/failure-recovery.md names, for each promise kept when something fails, the tests that
check it, and the ordering assumptions of docs/spec/realtime-path.md name the tests that pin each
order. A reader takes such a name as the test that keeps the promise, but nothing read the names:
a test renamed or deleted left the table pointing at nothing, with no error anywhere.

This reads the column of the tests in each table, in English and in Japanese, and checks each
name written in backticks:

- A name in snake_case with at least three underscores is a test function. It is defined as
  `fn <name>` in a Rust file or `def <name>` in a Python file that git tracks, outside comments
  and strings: a test commented out is gone.
- A path is a file or a folder that git tracks: from the repository's root, or the end of such a
  path (a path inside a crate, such as `config/persistence.rs`, or a file name alone).
- A command (a span with spaces) has each of its paths checked the same way.

Other names (constants, windows, macros) are not read. Whether a named test really checks what
the row says is for review: this only keeps the names pointing at something.
"""
import ast
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# Document: the start of the header of the tests' column, in English and in Japanese. A table
# whose header has neither is not read.
COLUMNS = {
    "docs/spec/failure-recovery.md": ("Tests that check it", "確かめている試験", "What checks it", "確かめているもの"),
    "docs/spec/realtime-path.md": ("Pinned by", "試験"),
    "docs/spec/contracts.md": ("Checked by", "確かめているもの"),
}
# Document: how many tables it has with such a column, in both versions together. Several tables
# share a header, so a header renamed in one of them is found by the count, not by the prefix.
TABLES = {
    "docs/spec/failure-recovery.md": 8,
    "docs/spec/realtime-path.md": 2,
    "docs/spec/contracts.md": 10,
}
TEST_NAME = re.compile(r"^[a-z][a-z0-9]*(?:_[a-z0-9]+){3,}$")
PATH_SUFFIXES = (".rs", ".ts", ".tsx", ".js", ".mjs", ".py", ".json", ".toml", ".md", ".yml")
SPAN = re.compile(r"`([^`]+)`")
CELL_SPLIT = re.compile(r"(?<!\\)\|")
SEPARATOR = re.compile(r"^\|(?:\s*:?-+:?\s*\|)+$")
RUST_FN = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
# Where something that is not Rust code may start: a line comment, a block comment, a raw string
# (r, br or cr with any number of #), a byte or C string, a string, or a quote (a character, or a
# lifetime or label, which is code). A prefix that ends a longer name is part of that name.
RUST_START = re.compile(r"//|/\*|(?<![A-Za-z0-9_])[bc]?r(#*)\"|(?<![A-Za-z0-9_])[bc]\"|\"|'")
RUST_COMMENT_MARK = re.compile(r"/\*|\*/")
RUST_STRING_REST = re.compile(r"(?:\\.|[^\"\\])*\"", re.S)
RUST_CHARACTER = re.compile(r"'(?:\\(?:u\{[0-9A-Fa-f]+\}|x[0-9A-Fa-f]{2}|.)|[^'\\\n])'")


def rust_code(text):
    """A Rust file's text with each comment, string and character made one space. Block comments
    nest, as Rust reads them, and a string ends at its first quote that no backslash escapes."""
    parts, at = [], 0
    while start := RUST_START.search(text, at):
        parts.append(text[at:start.start()])
        lexeme = start.group()
        end = len(text)
        if lexeme == "//":
            newline = text.find("\n", start.end())
            end = newline if newline >= 0 else end
        elif lexeme == "/*":
            depth, end = 1, start.end()
            while depth and (mark := RUST_COMMENT_MARK.search(text, end)):
                depth += 1 if mark.group() == "/*" else -1
                end = mark.end()
            end = end if depth == 0 else len(text)
        elif start.group(1) is not None:
            close = text.find('"' + start.group(1), start.end())
            end = close + 1 + len(start.group(1)) if close >= 0 else end
        elif lexeme.endswith('"'):
            rest = RUST_STRING_REST.match(text, start.end())
            end = rest.end() if rest else end
        elif character := RUST_CHARACTER.match(text, start.start()):
            end = character.end()
        else:
            parts.append(lexeme)
            at = start.end()
            continue
        parts.append(" ")
        at = end
    parts.append(text[at:])
    return "".join(parts)


def rust_functions(text):
    """The names of the functions a Rust file defines, outside its comments and strings."""
    return set(RUST_FN.findall(rust_code(text)))


def python_functions(text):
    """The names of the functions a Python file defines; a file that does not parse defines none."""
    try:
        tree = ast.parse(text)
    except SyntaxError:
        return set()
    return {node.name for node in ast.walk(tree) if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))}


def tracked_files():
    output = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True).stdout
    return [name for name in output.decode("utf-8").split("\0") if name]


def cells(line):
    return [cell.strip() for cell in CELL_SPLIT.split(line.strip()[1:-1])]


def _tests_columns(text, headers):
    """(line number, cell) for the header and each row of every table whose column header starts
    with one of `headers`, in that column."""
    found = []
    lines = text.splitlines()
    index = 0
    while index < len(lines):
        line = lines[index]
        if not (line.startswith("|") and index + 1 < len(lines) and SEPARATOR.match(lines[index + 1].strip())):
            index += 1
            continue
        head = cells(line)
        column = next((i for i, name in enumerate(head) if name.startswith(headers)), None)
        if column is not None:
            found.append((index + 1, head[column]))
        index += 2
        while index < len(lines) and lines[index].startswith("|"):
            if column is not None:
                row = cells(lines[index])
                if len(row) != len(head):
                    raise AssertionError(f"line {index + 1}: {len(row)} cells under a header of {len(head)}")
                found.append((index + 1, row[column]))
            index += 1
    return found


def looks_like_path(word):
    return "/" in word or word.endswith(PATH_SUFFIXES)


class Repository:
    def __init__(self):
        self.files = tracked_files()
        self.folders = {str(Path(name).parent.as_posix()) for name in self.files}
        for name in list(self.folders):
            parts = name.split("/")
            self.folders.update("/".join(parts[:end]) for end in range(1, len(parts)))
        self.functions = set()
        for name in self.files:
            if name.endswith((".rs", ".py")):
                text = (ROOT / name).read_text(encoding="utf-8", errors="replace")
                self.functions.update(rust_functions(text) if name.endswith(".rs") else python_functions(text))

    def has_path(self, path):
        path = path.rstrip("/")
        if path in self.folders or path in self.files:
            return True
        tail = "/" + path
        return any(name.endswith(tail) for name in self.files) or any(name.endswith(tail) for name in self.folders)

    def problems(self, span):
        if " " in span.strip():
            return [f"`{word}` in `{span}`" for word in span.split() if looks_like_path(word) and not self.has_path(word)]
        if TEST_NAME.match(span):
            return [] if span in self.functions else [f"no fn or def `{span}`"]
        if looks_like_path(span):
            return [] if self.has_path(span) else [f"no file or folder `{span}`"]
        return []


class SpecNamedTestsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.repository = Repository()

    def test_the_tables_name_tests_and_files_that_exist(self):
        for document, headers in COLUMNS.items():
            text = (ROOT / document).read_text(encoding="utf-8")
            columns = _tests_columns(text, headers)
            with self.subTest(document=document):
                # Each header names a table, and every table that names tests is read: a header
                # renamed would leave its table unread. A table added with such a column changes TABLES.
                for header in headers:
                    self.assertTrue(_tests_columns(text, (header,)), f"{document}: no column starting with {header}")
                tables = sum(1 for _, cell in columns if cell.startswith(headers))
                self.assertEqual(tables, TABLES[document], f"{document}: tables read with a column starting with {headers}")
                missing = [f"{document}:{line}: {problem}" for line, cell in columns
                           for span in SPAN.findall(cell) for problem in self.repository.problems(span)]
                self.assertEqual(missing, [], "rename the test in the table, or name the one that checks the row now")

    def test_the_rules_tell_names_paths_and_commands_apart(self):
        repository = self.repository
        self.assertEqual(repository.problems("test_the_rules_tell_names_paths_and_commands_apart"), [])
        self.assertEqual(repository.problems("a_test_that_was_never_written"), ["no fn or def `a_test_that_was_never_written`"])
        self.assertEqual(repository.problems("tests/devtools/test_spec_named_tests.py"), [])
        self.assertEqual(repository.problems("devtools/test_spec_named_tests.py"), [], "the end of a tracked path")
        self.assertEqual(repository.problems("test_spec_named_tests.py"), [], "a file name alone")
        self.assertEqual(repository.problems("tests/devtools/"), [], "a folder")
        self.assertEqual(repository.problems("tests/devtools/test_gone.py"), ["no file or folder `tests/devtools/test_gone.py`"])
        self.assertEqual(repository.problems("python tools/gone.py --check"), ["`tools/gone.py` in `python tools/gone.py --check`"])
        for other in ("RUN_MAPPING", "quick_chat", "format!", "cargo metadata"):
            self.assertEqual(repository.problems(other), [], other)

    def test_a_function_in_a_comment_or_a_string_is_not_defined(self):
        rust = "\n".join((
            "fn a_test_that_is_written() {}",
            "// fn a_test_commented_out_by_line() {}",
            "/* fn a_test_commented_out_by_block() {} */",
            "/// fn a_test_named_in_a_doc_comment() {}",
            'const S: &str = "fn a_test_named_in_a_string() {} \\" fn a_test_after_an_escaped_quote() {}";',
            'const R: &str = r#"fn a_test_named_in_a_raw_string() {} " fn a_test_after_a_quote() {}"#;',
            "fn takes<'a>(x: &'a str) -> char { '\"' }",
            "fn a_test_after_a_quote_character() {}",
            # Block comments nest: the inner */ does not end the outer one.
            '/* /* nested */ fn a_test_in_a_nested_comment() {} " */',
            'fn a_test_after_a_nested_comment() { let s = "value"; }',
            # C strings, plain and raw, are strings too.
            'fn before() { let _ = c"hello!"; let _ = cr#"fn a_test_named_in_a_raw_c_string() {}"#; }',
            'fn a_test_after_a_c_string() { let s = "y"; }',
        ))
        self.assertEqual(rust_functions(rust), {"a_test_that_is_written", "takes", "a_test_after_a_quote_character",
                                                "a_test_after_a_nested_comment", "before", "a_test_after_a_c_string"})
        # An unclosed comment or string runs to the end of the file, as it would for rustc.
        self.assertEqual(rust_functions("fn kept() {}\n/* fn not_kept() {}"), {"kept"})
        self.assertEqual(rust_functions('fn kept() {}\nlet s = "fn not_kept() {}'), {"kept"})
        python = "\n".join((
            "def a_test_that_is_written():",
            "    '''def a_test_named_in_a_docstring(): pass'''",
            "    # def a_test_commented_out(): pass",
            "    return 'def a_test_named_in_a_string(): pass'",
            "async def an_async_test_that_is_written(): pass",
        ))
        self.assertEqual(python_functions(python), {"a_test_that_is_written", "an_async_test_that_is_written"})
        self.assertEqual(python_functions("def broken(:"), set())

    def test_only_the_tests_column_is_read(self):
        text = "\n".join((
            "| ID | Where | Pinned by |",
            "|---|---|---|",
            "| one | `gone/elsewhere.rs` | `a_test_that_was_never_written` (`dispatch.rs`) |",
            "",
            "| ID | Statement |",
            "|---|---|",
            "| two | `a_test_that_was_never_written` |",
        ))
        self.assertEqual(_tests_columns(text, ("Pinned by",)),
                         [(1, "Pinned by"), (3, "`a_test_that_was_never_written` (`dispatch.rs`)")])
        with self.assertRaises(AssertionError):
            _tests_columns("| A | Pinned by |\n|---|---|\n| one | `x` | extra |", ("Pinned by",))


if __name__ == "__main__":
    unittest.main()
