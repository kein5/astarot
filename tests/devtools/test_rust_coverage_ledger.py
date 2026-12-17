"""tools/rust_coverage_ledger.py: reading tools/rust_coverage_exclusions.toml, checking it against
the sources, and counting its lines the way llvm-cov counts lines."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import rust_coverage_ledger as ledger  # noqa: E402

SOURCE = textwrap.dedent('''\
    // A demo source: braces in comments, strings and characters must not end a function. }
    pub struct Thing;

    impl Thing {
        pub fn method(&self, x: u32) -> u32 {
            let text = "} not the end {";
            let raw = r#"}"#;
            let brace = '}';
            if x == 0 {
                return 7;
            }
            x
        }
    }

    impl<'a> std::fmt::Display for Thing {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "thing")
        }
    }

    pub fn free(values: impl Iterator<Item = u32>) -> u32 {
        /* a { block comment */
        let total: u32 = values.sum();
        if total == 0 {
            return 0;
        }
        total
    }
''')


def entry_text(**fields):
    values = {"crate": "native/demo", "file": "src/lib.rs", "function": "free", "lines": "26",
              "kind": "unreachable", "reason": "Only an empty iterator.", **fields}
    return "[[exclusions]]\n" + "".join(f'{key} = "{value}"\n' for key, value in values.items() if value is not None)


class Tree(unittest.TestCase):
    """A repository with one crate, native/demo, whose src/lib.rs is SOURCE."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.source = self.root / "native/demo/src/lib.rs"
        self.source.parent.mkdir(parents=True)
        self.source.write_text(SOURCE, encoding="utf-8")
        self.ledger = self.root / "tools/rust_coverage_exclusions.toml"
        self.ledger.parent.mkdir()
        patcher = patch.object(ledger, "ROOT", self.root)
        patcher.start()
        self.addCleanup(patcher.stop)

    def fingerprint(self, ranges):
        return ledger.fingerprint(self.source.read_text(encoding="utf-8").splitlines(), ranges)

    def write(self, *entries):
        self.ledger.write_text("# The ledger.\n\n" + "\n".join(entries), encoding="utf-8")

    def problems(self):
        with self.assertRaises(ledger.LedgerError) as raised:
            ledger.load(self.ledger)
        return raised.exception.problems


class LedgerFormTests(Tree):
    def test_a_well_formed_ledger_reads_as_entries(self):
        self.write(entry_text(fingerprint=self.fingerprint([(26, 26)])),
                   entry_text(function="Thing::method", lines="9-11, 12", kind="guard", fingerprint=self.fingerprint([(9, 11), (12, 12)])))
        first, second = ledger.load(self.ledger)
        self.assertEqual((first.number, first.line, first.functions, first.ranges), (1, 3, ("free",), ((26, 26),)))
        self.assertEqual((second.number, second.line, second.ranges, second.lines), (2, 12, ((9, 11), (12, 12)), [9, 10, 11, 12]))
        self.assertEqual(second.path, self.root / "native/demo/src/lib.rs")

    def test_a_ledger_without_entries_is_empty(self):
        self.ledger.write_text("# Nothing yet.\n", encoding="utf-8")
        self.assertEqual(ledger.load(self.ledger), [])

    def test_a_missing_ledger_is_an_error(self):
        self.assertEqual(self.problems(), [(0, "tools/rust_coverage_exclusions.toml is missing")])

    def test_a_ledger_that_is_not_toml_says_where(self):
        self.ledger.write_text('[[exclusions]]\ncrate = "native/demo"\nlines = 26-27\n', encoding="utf-8")
        [(line, message)] = self.problems()
        self.assertEqual(line, 3)
        self.assertIn("not valid TOML", message)

    def test_each_wrong_field_is_named_with_its_entry(self):
        self.write(entry_text(fingerprint="0" * 12),
                   entry_text(kind="flaky", lines="27-26", fingerprint="ABC", file="../other.rs", extra="x", reason=""))
        messages = [message for _, message in self.problems()]
        self.assertEqual(messages, [
            "entry 2: unknown field `extra`",
            "entry 2: `reason` must be a non-empty string",
            "entry 2: `file` must be a relative path inside the crate's folder",
            'entry 2: `lines` must be line numbers and ranges such as "84" or "205-206, 230-252", ascending and apart',
            "entry 2: `kind` must be one of unreachable, guard, model, wrapper, not-found",
            "entry 2: `fingerprint` must be 12 lowercase hex digits",
        ])
        self.assertEqual({line for line, _ in self.problems()}, {12})

    def test_ranges_out_of_order_or_overlapping_are_wrong(self):
        for lines in ("12, 9", "9-12, 12", "0", "9-", "nine", "9" * 5000):
            with self.subTest(lines):
                self.assertIsNone(ledger.parse_ranges(lines))
        self.assertEqual(ledger.parse_ranges(" 9 - 11 ,12,20-21"), ((9, 11), (12, 12), (20, 21)))

    def test_a_missing_fingerprint_gives_the_one_to_write(self):
        self.write(entry_text())
        [(line, message)] = self.problems()
        self.assertEqual(line, 3)
        self.assertEqual(message, f'entry 1: `fingerprint` is missing: for lines 26 as they are now, write fingerprint = "{self.fingerprint([(26, 26)])}"')

    def test_the_same_line_in_two_entries_is_wrong(self):
        self.write(entry_text(lines="25-27", fingerprint=self.fingerprint([(25, 27)])),
                   entry_text(lines="27", kind="guard", fingerprint=self.fingerprint([(27, 27)])))
        self.assertEqual(self.problems(), [(12, "entry 2: line 27 of src/lib.rs is in entry 1 too")])

    def test_huge_ranges_are_compared_without_listing_their_lines(self):
        # A billion lines each: the check must not list them one by one.
        self.write(entry_text(lines="1-1000000000", fingerprint="0" * 12),
                   entry_text(lines="7-8, 999999999-1000000001", kind="guard", fingerprint="0" * 12))
        self.assertEqual(self.problems(), [(12, "entry 2: line 7 of src/lib.rs is in entry 1 too")])

    def test_an_unknown_key_is_quoted_with_its_control_characters_escaped(self):
        self.ledger.write_text('[[exclusions]]\n"x\\n::error::y" = "z"\n' + entry_text().split("\n", 1)[1], encoding="utf-8")
        messages = [message for _, message in self.problems()]
        self.assertIn("entry 1: unknown field `x\\x0a::error::y`", messages)
        self.assertTrue(all("\n" not in message for message in messages))

    def test_two_spellings_of_one_file_are_one_file(self):
        self.write(entry_text(lines="26", kind="not-found", fingerprint=self.fingerprint([(26, 26)])),
                   entry_text(file="./src/lib.rs", lines="26", kind="guard", fingerprint=self.fingerprint([(26, 26)])))
        self.assertEqual(self.problems(), [(12, "entry 2: line 26 of ./src/lib.rs is in entry 1 too")])

    def test_a_path_out_of_the_repository_is_wrong_and_not_read(self):
        outside = self.root.parent / f"{self.root.name}-outside.rs"
        outside.write_text("fn free() {}\n" * 30, encoding="utf-8")
        self.addCleanup(outside.unlink)
        # as_posix: a Windows path's backslashes would be escapes in a TOML string (C:/... is absolute too).
        self.write(entry_text(crate="..", file=outside.name), entry_text(file=outside.as_posix()))
        self.assertEqual([message for _, message in self.problems()], [
            "entry 1: `crate` must be a relative path inside the repository",
            "entry 1: `fingerprint` is missing",
            "entry 2: `file` must be a relative path inside the crate's folder",
            "entry 2: `fingerprint` is missing",
        ])

    def test_a_line_break_in_a_field_is_wrong(self):
        self.write(entry_text(fingerprint=self.fingerprint([(26, 26)]), reason="Two\\n::error::lines"))
        self.assertEqual(self.problems(), [(3, "entry 1: `reason` must not contain control characters such as line breaks, "
                                               "or `#` twice before `[`")])

    def test_the_runners_older_command_form_is_wrong_in_a_field_and_escaped_in_an_error(self):
        self.write(entry_text(fingerprint=self.fingerprint([(26, 26)]), reason="See ##[warning]x"))
        self.assertEqual(self.problems(), [(3, "entry 1: `reason` must not contain control characters such as line breaks, "
                                               "or `#` twice before `[`")])
        self.assertEqual(ledger.escape_controls("a ##[error]b\tc"), "a #\\x23[error]b\\x09c")


class LedgerStaleTests(Tree):
    def stale(self, *entries, crates=("native/demo",)):
        self.write(*entries)
        return [(item.entry.number, item.message) for item in ledger.stale(ledger.load(self.ledger), crates)]

    def edit(self, old, new):
        self.source.write_text(self.source.read_text(encoding="utf-8").replace(old, new), encoding="utf-8")

    def test_entries_that_match_are_not_stale(self):
        self.assertEqual(self.stale(entry_text(fingerprint=self.fingerprint([(26, 26)])),
                                    entry_text(function="Thing::method", lines="10", fingerprint=self.fingerprint([(10, 10)])),
                                    entry_text(function="Thing::fmt, free", lines="18, 24", fingerprint=self.fingerprint([(18, 18), (24, 24)]))), [])

    def test_lines_that_moved_are_found_again(self):
        given = entry_text(fingerprint=self.fingerprint([(26, 26)]))
        self.edit("pub fn free", "/// Sums.\npub fn free")
        self.assertEqual(self.stale(given), [(1, 'the lines moved: the same text is now at lines = "27"')])

    def test_repeated_closing_braces_do_not_suggest_one_move(self):
        given = entry_text(lines="27", fingerprint=self.fingerprint([(27, 27)]))
        self.edit("pub fn free", "/// Sums.\npub fn free")
        self.assertEqual(self.stale(given), [(1, "the same text matches multiple locations: "
                                                "check which lines the reason applies to")])

    def test_lines_whose_text_changed_give_the_new_fingerprint(self):
        given = entry_text(fingerprint=self.fingerprint([(26, 26)]))
        self.edit("return 0;", "return 1;")
        [(number, message)] = self.stale(given)
        self.assertEqual(number, 1)
        self.assertEqual(message, "the text of the lines changed: check that the reason still holds, then write "
                                  f'fingerprint = "{self.fingerprint([(26, 26)])}"')

    def test_a_renamed_function_is_stale(self):
        given = entry_text(fingerprint=self.fingerprint([(26, 26)]))
        self.edit("pub fn free", "pub fn sum")
        self.assertEqual(self.stale(given), [(1, "no function `free` in src/lib.rs")])

    def test_lines_outside_the_function_are_stale(self):
        self.assertEqual(self.stale(entry_text(lines="10", fingerprint=self.fingerprint([(10, 10)]))),
                         [(1, "lines 10 are not inside `free`")])

    def test_a_method_is_named_with_its_type(self):
        # `Thing::method` is in `impl Thing`, `Thing::fmt` in `impl Display for Thing`; `impl Iterator`
        # in free's signature is not a block.
        spans = ledger.functions(SOURCE)
        self.assertEqual(spans["Thing::method"], [(5, 13)])
        self.assertEqual(spans["Thing::fmt"], [(17, 19)])
        self.assertEqual(spans["free"], [(22, 29)])
        self.assertNotIn("Iterator::free", spans)
        self.assertEqual(self.stale(entry_text(function="Other::method", lines="10", fingerprint=self.fingerprint([(10, 10)]))),
                         [(1, "no function `Other::method` in src/lib.rs")])

    def test_a_missing_file_and_a_crate_outside_the_workspace_are_stale(self):
        found = self.stale(entry_text(file="src/gone.rs", fingerprint="0" * 12),
                           entry_text(crate="native/elsewhere", fingerprint="0" * 12))
        self.assertEqual(found, [(1, "native/demo/src/gone.rs is missing or unreadable"),
                                 (2, "native/elsewhere is not a crate of the workspace (tools/dev.py's CARGO_MEMBERS)")])

    def test_a_file_linked_from_outside_the_crate_is_not_read(self):
        outside = self.root / "elsewhere.rs"
        outside.write_text(SOURCE, encoding="utf-8")
        try:
            (self.source.parent / "linked.rs").symlink_to(outside)
        except OSError:
            self.skipTest("this system cannot make a symbolic link")
        found = self.stale(entry_text(file="src/linked.rs", fingerprint=self.fingerprint([(26, 26)])))
        self.assertEqual(found, [(1, "native/demo/src/linked.rs is outside the crate's folder once links are followed, so it is not read")])

    def test_indentation_does_not_change_the_fingerprint(self):
        before = self.fingerprint([(25, 27)])
        self.edit("        return 0;", "            return 0;")
        self.assertEqual(self.fingerprint([(25, 27)]), before)


class MaskTests(unittest.TestCase):
    def test_comments_strings_and_characters_are_blanked_and_lifetimes_kept(self):
        code = "fn a<'x>(s: &'x str) { let c = '{'; let e = '\\''; let t = \"\\\"{\"; } // {\n/* { /* } */ } */ b\"{\" br##\"}\"## }"
        masked = ledger.mask(code)
        self.assertEqual(len(masked), len(code))
        self.assertEqual(masked.count("{"), 1)
        self.assertEqual(masked.count("}"), 2)
        self.assertIn("'x>", masked)
        self.assertIn("\n", masked)


def region(start, end, count, kind=ledger.CODE):
    return [*start, *end, count, 0, 0, kind]


def export(*functions):
    return {"functions": [{"filenames": ["/demo/src/lib.rs"], "regions": regions} for regions in functions]}


class LineCountTests(unittest.TestCase):
    """The rules of llvm-cov's line count that the ledger's figures depend on."""

    def count(self, data, left_out=(), not_found=()):
        path = Path("/demo/src/lib.rs")
        return ledger.count_lines(data, {path: (set(left_out), set(not_found))})[path]

    def test_a_line_counts_once_for_each_function_on_it(self):
        # A function over lines 1-3 that ran, and a closure on line 2 that did not: llvm-cov counts
        # line 2 twice (once run), as its per-file summary does.
        data = export([region((1, 1), (3, 2), 5)], [region((2, 5), (2, 10), 0)])
        found = self.count(data, left_out={2})
        self.assertEqual((found.all, found.kept, found.ran), ([4, 3], [2, 2], {1, 2, 3}))

    def test_instantiations_count_once_with_the_most_covered(self):
        data = export([region((1, 1), (3, 2), 0)], [region((1, 1), (3, 2), 4)])
        self.assertEqual(self.count(data).all, [3, 3])

    def test_skipped_lines_do_not_count(self):
        data = export([region((1, 1), (5, 2), 1), region((2, 1), (3, 9), 0, kind=ledger.SKIPPED)])
        self.assertEqual(self.count(data).all, [3, 3])

    def test_a_line_takes_the_count_carried_over_from_the_line_before(self):
        # A branch that did not run, opened at the end of line 1: line 1 ran (its function did),
        # lines 2 and 3 did not, line 4 ran again. A region that starts inside a line that ran
        # does not make the line one that did not.
        data = export([region((1, 1), (4, 2), 1), region((1, 10), (3, 2), 0)])
        self.assertEqual(self.count(data).all, [4, 2])
        data = export([region((1, 1), (3, 2), 1), region((2, 1), (2, 9), 0)])
        self.assertEqual(self.count(data).all, [3, 3])

    def test_not_found_lines_are_left_out_too_and_counted_apart(self):
        # Decision of 2026-12-02: the not-found lines leave the figure, in a count of their own.
        data = export([region((1, 1), (4, 2), 1), region((1, 10), (3, 2), 0)])
        found = self.count(data, left_out={3}, not_found={2})
        self.assertEqual((found.all, found.without_left_out, found.kept), ([4, 2], [3, 2], [2, 2]))
        self.assertEqual((found.left_out, found.not_found), ([1, 0], [1, 0]))

    def test_a_real_file_comes_out_as_llvm_covs_summary(self):
        # chatbox.rs: closures on the lines of the model (map_err), a generic, and each function
        # twice (in the unit tests' binary and in the library the integration tests link).
        fixture = json.loads((ROOT / "tests/devtools/data/rust_coverage_chatbox.json").read_text(encoding="utf-8"))
        data = {"functions": [{**function, "filenames": ["/demo/src/lib.rs"]} for function in fixture["functions"]]}
        left_out = {line for first, last in ((116, 131), (162, 192), (197, 199), (204, 209)) for line in range(first, last + 1)}
        found = self.count(data, left_out=left_out)
        self.assertEqual(found.all, [fixture["summary"]["count"], fixture["summary"]["covered"]])
        # Every line of the file that no test ran is one of the model's, in the ledger.
        self.assertEqual(found.kept, [81, 81])

    def test_a_file_without_functions_in_the_export_is_absent(self):
        self.assertEqual(ledger.count_lines({"functions": []}, {Path("/demo/src/lib.rs"): (set(), set())}), {})


class RepositoryLedgerTests(unittest.TestCase):
    def test_the_repositorys_ledger_passes_the_check(self):
        # An entry of the wrong form fails here; a stale one only warns. The warnings are passed on
        # to the log, where GitHub Actions shows them on the pull request.
        run = subprocess.run([sys.executable, str(ROOT / "tools/rust_coverage.py"), "--check-ledger"], cwd=ROOT,
                             capture_output=True, text=True, encoding="utf-8", timeout=60)
        self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
        if "warning" in run.stdout:
            print(run.stdout, flush=True)


if __name__ == "__main__":
    unittest.main()
