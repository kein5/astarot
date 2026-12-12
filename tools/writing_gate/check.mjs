#!/usr/bin/env node
// Writing gate: the rules of docs/writing/ that a pattern can check. Run from the repository
// root:
//
//   node tools/writing_gate/check.mjs                    check; exit 1 on an error, 0 with warnings
//   node tools/writing_gate/check.mjs --inventory        count the findings by rule and area
//   node tools/writing_gate/check.mjs --update-baseline  rewrite the baseline after fixing text
//   node tools/writing_gate/check.mjs --file body.md     check one file outside the documents
//                                                       (a pull request body, a report);
//                                                       --user reads it as user-facing text
//
// It reads the documents git tracks (Markdown, the user guide's .mdx and locales/*.yml), leaves
// out what exceptions.yml names, and reports the findings that baseline.json does not hold.
// The baseline holds the findings that were in the documents when the gate came in, and what
// each rewrite took in since. The judgement calls of the guidelines are not checked here: the
// checklists at the end of each guideline stay with the writer.
//
// Errors and warnings (decision of 2026-12-02):
// - An error fails the check (exit 1): an exemption without its form (an entry of exceptions.yml
//   without a path or a reason, a writing-exempt marker without a reason, a writing-exempt-start
//   without its end), and a finding of the release notes' line breaks beyond the baseline.
// - A warning is shown, as a GitHub annotation in CI, and the exit code stays 0: a finding of any
//   other rule beyond the baseline (orthography, terms and style), and a count that went below
//   the baseline. Fix a warning when you touch that text. A count below the baseline is written
//   back in the pull request that fixed it or in a periodic rewrite (docs/development.md,
//   "Checking prose").
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import yaml from "js-yaml";

import { compareBaseline, countFindings } from "../i18n_gate/baseline.mjs";
import { localeProse, markdownProse } from "./prose.mjs";
import { BREAK_RULE, isReleaseNotes, releaseNotesFindings } from "./release_notes.mjs";
import { EMOJI_RULE, LINE_RULES, ORDER_RULE, languageOf } from "./rules.mjs";

const HERE = fileURLToPath(new URL(".", import.meta.url));
const DOCUMENT = /\.(md|mdx)$/;
const LOCALE = /^locales\/[a-z]+\.yml$/;
// User-facing text (the "user" rules apply): the user guide, the README files for users,
// the release notes and the UI strings.
const USER_FACING = [/^site\//, /^docs\/readmes\//, /^docs\/release-notes\/(?!README\.md$)/, LOCALE];

export const loadExceptions = (text) => {
    const data = yaml.load(text) ?? {};
    const problems = [];
    const paths = [];
    for (const entry of data.paths ?? []) {
        if (!entry?.path || !entry?.reason)
            problems.push(
                `Incomplete exclusion in exceptions.yml (${JSON.stringify(entry)}). ` +
                    "Reviewers need to know which text the check skips and why. " +
                    "Set both path and reason, for example {path: CHANGELOG.md, reason: generated from commits} " +
                    "(docs/development.md#checking-prose-docswriting).",
            );
        else paths.push(String(entry.path));
    }
    return { paths, problems };
};

const isExceptedPath = (file, paths) =>
    paths.some((path) => (path.endsWith("/") ? file.startsWith(path) : file === path));

export const audienceOf = (file) => (USER_FACING.some((pattern) => pattern.test(file)) ? "user" : "dev");

export const listDocuments = (root, paths) =>
    execFileSync("git", ["ls-files", "-z"], { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 })
        .split("\0")
        .filter((file) => file && (DOCUMENT.test(file) || LOCALE.test(file)) && !isExceptedPath(file, paths))
        .sort();

// The findings of one document: { file, line, column, kind (the rule), text, message }.
export const scanDocument = (file, source, { audience = audienceOf(file) } = {}) => {
    const { prose, problems } = LOCALE.test(file)
        ? localeProse(source)
        : markdownProse(source, { mdx: file.endsWith(".mdx") });
    const findings = [];
    const errors = problems.map((problem) => ({ file, line: problem.line, column: 1, message: problem.message }));
    const add = (rule, line, match) =>
        findings.push({
            file,
            line: line.line,
            column: match.index + 1,
            kind: rule.id,
            text: match[0].trim(),
            message: rule.message,
        });
    const releaseNotes = /^docs\/release-notes\//.test(file);
    for (const line of prose) {
        const language = languageOf(line.text);
        for (const rule of LINE_RULES) {
            if (rule.lang !== language) continue;
            if (rule.audience === "user" && audience !== "user") continue;
            if (rule.audience === "documents" && LOCALE.test(file)) continue;
            for (const match of line.text.matchAll(rule.pattern)) add(rule, line, match);
        }
        if (line.heading) for (const match of line.text.matchAll(ORDER_RULE.pattern)) add(ORDER_RULE, line, match);
        if (!releaseNotes) for (const match of line.text.matchAll(EMOJI_RULE.pattern)) add(EMOJI_RULE, line, match);
    }
    // Commas and line breaks, in the release notes only (PR #1157, release_notes.mjs).
    if (isReleaseNotes(file)) findings.push(...releaseNotesFindings(file, source, prose));
    return { findings, errors };
};

export const runGate = (root) => {
    const exceptions = loadExceptions(readFileSync(join(HERE, "exceptions.yml"), "utf8"));
    const errors = exceptions.problems.map((message) => ({
        file: "tools/writing_gate/exceptions.yml",
        line: 1,
        column: 1,
        message,
    }));
    const findings = [];
    const files = listDocuments(root, exceptions.paths);
    for (const file of files) {
        const result = scanDocument(file, readFileSync(join(root, file), "utf8"));
        errors.push(...result.errors);
        findings.push(...result.findings);
    }
    return { errors, findings, files };
};

// The rules whose new findings fail the check (decision of 2026-12-02). A broken line in the
// release notes can show where the notes are pasted (a break inside a paragraph, spaces at the
// end of a line), and the rule reads the release notes only, so it stops no other pull request.
// The other rules check orthography, terms and style: a document that breaks them still works,
// so their findings are warnings.
export const BLOCKING_RULES = new Set([BREAK_RULE.id]);

export const levelOf = (kind) => (BLOCKING_RULES.has(kind) ? "error" : "warning");

// What the check reports, each with its level. errors: the form of the exemptions (no baseline
// holds them); added: findings beyond the baseline; fixed: counts below it (compareBaseline).
export const problemsOf = ({ errors = [], added = [], fixed = [] }) => [
    ...errors.map((item) => ({ ...item, level: "error" })),
    ...added.map((item) => ({ ...item, level: levelOf(item.kind) })),
    ...fixed.map((item) => ({
        file: item.file,
        line: 1,
        column: 1,
        kind: item.kind,
        level: "warning",
        message: `fixed ${item.count} × ${item.kind} [${item.text}]: below the baseline; write it back with --update-baseline, in the pull request that fixed it or in the next periodic rewrite`,
    })),
];

// The line of the summary, and the exit code: only an error fails.
export const verdict = (problems, subject) => {
    const errors = problems.filter((item) => item.level === "error").length;
    const warnings = problems.length - errors;
    const summary = errors
        ? `writing gate: ${errors} error(s) and ${warnings} warning(s) in ${subject}`
        : warnings
          ? `writing gate: ${subject} passed with ${warnings} warning(s)`
          : `writing gate: ${subject} passed`;
    return { summary, code: errors ? 1 : 0 };
};

const annotate = (item) => {
    console.log(
        `${item.file}:${item.line}:${item.column}: ${item.level}: ${item.message}${item.text ? ` [${item.text}]` : ""}`,
    );
    if (process.env.GITHUB_ACTIONS === "true") {
        const message = item.message.replace(/%/g, "%25").replace(/\r/g, "%0D").replace(/\n/g, "%0A");
        console.log(`::${item.level} file=${item.file},line=${item.line},col=${item.column}::${message}`);
    }
};

const report = (problems, subject) => {
    for (const item of problems) annotate(item);
    const { summary, code } = verdict(problems, subject);
    console.log(summary);
    return code;
};

// Counts by rule and by area (the first one or two folders), for the inventory.
export const inventory = (findings) => {
    const byRule = {};
    const byArea = {};
    for (const item of findings) {
        byRule[item.kind] = (byRule[item.kind] ?? 0) + 1;
        const parts = item.file.split("/");
        const area =
            parts.length > 2 && ["docs", "site"].includes(parts[0])
                ? `${parts[0]}/${parts[1]}`
                : parts.length > 1
                  ? parts[0]
                  : item.file;
        byArea[area] = (byArea[area] ?? 0) + 1;
    }
    return { byRule, byArea };
};

// The baseline a rewrite replaces, read only to list what the rewrite takes in. A missing file
// is an empty baseline; a broken one (an interrupted write, a bad merge, a hand edit) must not
// stop the rewrite that repairs it, so it gives a problem to show instead of an exception. Only
// the shape countFindings writes passes: { file: { "rule|text": a whole number } }.
const isObject = (value) => Boolean(value) && typeof value === "object" && !Array.isArray(value);

export const readOldBaseline = (path) => {
    if (!existsSync(path)) return { baseline: {} };
    let baseline;
    try {
        baseline = JSON.parse(readFileSync(path, "utf8"));
    } catch (error) {
        return { baseline: null, problem: `the old baseline cannot be read (${error.message})` };
    }
    const counts = (entries) => isObject(entries) && Object.values(entries).every(Number.isInteger);
    if (isObject(baseline) && Object.values(baseline).every(counts)) return { baseline };
    return { baseline: null, problem: "the old baseline does not hold counts per file" };
};

// The entries a rewrite of the baseline raises: { file, kind, text, count (how many more) }.
export const takenIn = (findings, baseline) => {
    const raised = [];
    for (const [file, entries] of Object.entries(countFindings(findings))) {
        for (const [entry, count] of Object.entries(entries)) {
            const allowed = baseline[file]?.[entry] ?? 0;
            if (count <= allowed) continue;
            const cut = entry.indexOf("|");
            raised.push({ file, kind: entry.slice(0, cut), text: entry.slice(cut + 1), count: count - allowed });
        }
    }
    return raised;
};

const main = (argv) => {
    const root = process.cwd();
    const fileAt = argv.indexOf("--file");
    if (fileAt >= 0) {
        const path = argv[fileAt + 1];
        if (!path || !existsSync(path)) {
            console.error("--file needs a file to read");
            return 2;
        }
        const { findings, errors } = scanDocument(path, readFileSync(path, "utf8"), {
            audience: argv.includes("--user") ? "user" : "dev",
        });
        // No baseline here: every finding counts as beyond it.
        return report(problemsOf({ errors, added: findings }), path);
    }
    const baselinePath = join(HERE, "baseline.json");
    const { errors, findings, files } = runGate(root);
    if (argv.includes("--inventory")) {
        const { byRule, byArea } = inventory(findings);
        const sorted = (counts) => Object.entries(counts).sort((a, b) => b[1] - a[1]);
        console.log(`${files.length} documents, ${findings.length} findings`);
        console.log("by rule:");
        for (const [rule, count] of sorted(byRule)) console.log(`  ${String(count).padStart(5)}  ${rule}`);
        console.log("by area:");
        for (const [area, count] of sorted(byArea)) console.log(`  ${String(count).padStart(5)}  ${area}`);
        return 0;
    }
    if (argv.includes("--update-baseline")) {
        // The rewrite takes in every finding, the warnings beyond the old baseline as well: list
        // those, so whoever rewrites it sees what goes in.
        const old = readOldBaseline(baselinePath);
        if (old.problem) console.log(`writing gate: ${old.problem}; rewriting it without the list of what it takes in`);
        else
            for (const entry of takenIn(findings, old.baseline))
                console.log(`taken in: ${entry.file}: +${entry.count} × ${entry.kind} [${entry.text}]`);
        writeFileSync(baselinePath, `${JSON.stringify(countFindings(findings), null, 2)}\n`);
        console.log(`writing gate: baseline rewritten with ${findings.length} findings in ${files.length} documents`);
        for (const item of errors) annotate({ ...item, level: "error" });
        return errors.length ? 1 : 0;
    }
    const baseline = existsSync(baselinePath) ? JSON.parse(readFileSync(baselinePath, "utf8")) : {};
    return report(problemsOf({ errors, ...compareBaseline(findings, baseline) }), `${files.length} documents`);
};

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1])
    process.exitCode = main(process.argv.slice(2));
