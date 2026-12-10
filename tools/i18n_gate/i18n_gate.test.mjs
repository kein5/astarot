import assert from "node:assert/strict";
import { test } from "vitest";

import { checkLocales, keyIndex, parseLocale } from "./locales.mjs";
import { makeNeedsTranslation, scanSource } from "./source.mjs";
import { scanRustSource, tokenize } from "./rust_source.mjs";
import { compareBaseline, countFindings } from "./baseline.mjs";
import { findKeyLine, loadExceptions } from "./check.mjs";

const locales = (en, ja) => [parseLocale(en, "en"), parseLocale(ja, "ja")];
const messages = (problems) => problems.map((p) => `${p.file} ${p.key}: ${p.message}`);

test("matching locales pass", () => {
    const en =
        'a:\n  title: "Hello {{name}}"\n  items_one: "{{count}} item"\n  items_other: "{{count}} items"\n  see: "$t(a.title)"\n';
    const ja =
        'a:\n  title: "こんにちは{{name}}"\n  items_one: "{{count}}件"\n  items_other: "{{count}}件"\n  see: "$t(a.title)"\n';
    assert.deepEqual(checkLocales(locales(en, ja)), []);
});

// CT-40 (docs/spec/contracts.md): a key missing from one language is reported.
test("a key only one language has is reported on the other", () => {
    const problems = messages(checkLocales(locales('a:\n  b: "B"\n  c: "C"\n', 'a:\n  b: "ビー"\n  d: "ディー"\n')));
    assert.ok(problems.some((m) => m.startsWith("locales/ja.yml a.c: missing")));
    assert.ok(problems.some((m) => m.startsWith("locales/ja.yml a.d: not in locales/en.yml")));
});

// CT-40 (docs/spec/contracts.md): an empty value is reported.
test("empty and non-text values are reported; whitespace separators are allowed", () => {
    const problems = messages(checkLocales(locales('a: ""\nb: ~\nc: "; "\n', 'a: "ア"\nb: "ビー"\nc: "　"\n')));
    assert.ok(problems.some((m) => m === "locales/en.yml a: value is empty"));
    assert.ok(problems.some((m) => m.startsWith("locales/en.yml b: value is empty (null)")));
    assert.ok(!problems.some((m) => / c: /.test(m)));
});

test("interpolation variables must match the reference language", () => {
    const problems = messages(
        checkLocales(locales('a: "{{count}} of {{total, number}}"\n', 'a: "{{count}}／{{totl}}"\n')),
    );
    assert.deepEqual(problems, [
        "locales/ja.yml a: interpolation differs from en: missing {{total}}; unknown {{totl}}",
    ]);
});

test("each language needs its own plural forms", () => {
    // English needs _one and _other; a group without _one fails there but not in Japanese.
    const problems = messages(checkLocales(locales('n_other: "{{count}} files"\n', 'n_other: "{{count}}件"\n')));
    assert.deepEqual(problems, ["locales/en.yml n: plural forms missing: n_one"]);
});

test("$t() nesting must point at a key", () => {
    const problems = messages(checkLocales(locales('a: "$t(b)"\n', 'a: "$t(b)"\n')));
    assert.ok(problems.some((m) => m === "locales/en.yml a: $t(b) points at no key"));
});

const index = keyIndex(
    parseLocale(
        'main:\n  title: "Title"\n  list:\n    - "One"\n  files_one: "{{count}} file"\n  files_other: "{{count}} files"\nvoice:\n  ok: "OK"\n',
        "en",
    ),
);
const scan = (code, { file = "src-ui/A.jsx", terms = ["ASTAROT"] } = {}) =>
    scanSource(file, code, { index, needsTranslation: makeNeedsTranslation(terms) });

test("keys named in the code must exist", () => {
    const { keys } = scan(`
        t("main.title"); t("main.files", { count: 2 }); i18n.t("main.list", { returnObjects: true });
        t("main.missing"); t("main.list"); t(\`main.\${id}\`); t(\`nope.\${id}\`);
        const KEYS = { a: "voice.ok", b: "voice.gone" }; const file = "voice.pth";
        const el = <Trans i18nKey="main.absent" />;
    `);
    assert.deepEqual(
        keys.map((k) => k.message),
        [
            '"main.missing" is not defined in the reference locale',
            '"main.list" names a group of keys, not one text',
            // A template key is checked by its fixed part.
            // biome-ignore lint/suspicious/noTemplateCurlyInString: the gate's message quotes the key as the source writes it, ${...} included.
            '"nope.${...}" starts with "nope", which is not a group in the reference locale',
            '"voice.gone" is not defined in the reference locale',
            '"main.absent" is not defined in the reference locale',
        ],
    );
});

// CT-40 (docs/spec/contracts.md): text written into the UI is reported.
test("text written into JSX, user-facing attributes and option labels is found", () => {
    const { hardcoded } = scan(`
        const options = [{ id: "a", label: "First choice" }, { id: "b", label: t("main.title") }];
        export const A = () => <div title="Close window" aria-label={busy ? "Busy" : t("main.title")} className="Some class">
            Hello there
            {"Inline text"}
            {t("main.title")}
            <img alt="ASTAROT" />
            <input placeholder="settings_id" />
        </div>;
    `);
    assert.deepEqual(
        hardcoded.map((h) => `${h.line}:${h.kind}:${h.text}`),
        [
            "2:property:label:First choice",
            "3:attribute:title:Close window",
            "3:attribute:aria-label:Busy",
            "4:jsx-text:Hello there",
            "5:jsx-expression:Inline text",
        ],
    );
});

test("terms of exceptions.yml and i18n-exempt comments with a reason are allowed", () => {
    const { hardcoded, errors } = scan(`
        export const A = () => <div>
            <span>ASTAROT</span>
            {/* i18n-exempt: shown in English on purpose */}
            <span>UI Language</span>
            <span>Still flagged</span>
            <span>Symbol</span>{/* i18n-exempt: covers this line only */}
            <span>Next line</span>
        </div>;
        // i18n-exempt-start: service names
        const names = [{ label: "DeepL API" },
            { label: "Gemini API" }];
        // i18n-exempt-end
        // i18n-exempt
        const x = { label: "No reason" };
    `);
    assert.deepEqual(
        hardcoded.map((h) => h.text),
        ["Still flagged", "Next line", "No reason"],
    );
    assert.equal(errors.length, 1);
    assert.match(errors[0].message, /needs a reason/);
});

test("TypeScript files parse, and a file that does not parse is an error", () => {
    assert.deepEqual(scan("const a: string = t('main.title') as string;", { file: "src-ui/a.ts" }).errors, []);
    assert.match(scan("const = ;").errors[0].message, /cannot parse/);
});

test("the baseline lets known text stay but catches new and removed text", () => {
    const item = (text, line = 1) => ({ file: "src-ui/A.jsx", line, column: 1, kind: "jsx-text", text });
    const baseline = countFindings([item("Old"), item("Gone")]);
    assert.deepEqual(baseline, { "src-ui/A.jsx": { "jsx-text|Gone": 1, "jsx-text|Old": 1 } });
    const { added, fixed } = compareBaseline([item("Old", 9), item("New", 10)], baseline);
    assert.deepEqual(
        added.map((a) => a.text),
        ["New"],
    );
    assert.deepEqual(
        fixed.map((f) => f.text),
        ["Gone"],
    );
    // A second copy of known text is new text.
    assert.deepEqual(compareBaseline([item("Old"), item("Old", 2)], baseline).added.length, 2);
});

test("every exception needs a reason", () => {
    const { terms, problems } = loadExceptions(
        "terms:\n  - text: ASTAROT\n    reason: product name\n  - text: Foo\npaths: []\n",
    );
    assert.deepEqual(terms, ["ASTAROT"]);
    assert.equal(problems.length, 1);
});

test("a locale problem points at the line of its key", () => {
    const lines = [
        "# note",
        "a:",
        '    title: "T"',
        "    search:",
        '        label: "L"',
        '        requires: "R: {{name}}"',
        "b:",
        '    requires: "X"',
    ];
    assert.equal(findKeyLine(lines, "a.search.requires"), 6);
    assert.equal(findKeyLine(lines, "b.requires"), 8);
    // A key that is gone points at its nearest parent.
    assert.equal(findKeyLine(lines, "a.search.gone"), 4);
});

test("allowed terms are whole words", () => {
    const needs = makeNeedsTranslation(["ms", "VRChat"]);
    assert.equal(needs("120 ms"), false);
    assert.equal(needs("VRChat"), false);
    assert.equal(needs("items"), true);
    assert.equal(needs("VRChat settings"), true);
    assert.equal(needs("→ 0.5"), false);
});

const scanRust = (code, { file = "native/ui/src/a.rs", terms = ["ASTAROT", "TTS"] } = {}) =>
    scanRustSource(file, code, { index, needsTranslation: makeNeedsTranslation(terms) });
const found = (result) => result.hardcoded.map((h) => `${h.line}:${h.kind}:${h.text}`);

test("Rust: Japanese text is found wherever it is written", () => {
    const result = scanRust(`
        pub const TITLE: &str = "設定";
        fn status(count: usize) -> String {
            let on = if count > 0 { "オン" } else { "オフ" };
            // コメントの "日本語" は読まない
            /* block "コメント" /* nested "入れ子" */ も読まない */
            format!("保存 {count} 回: {on}")
        }
        const RAW: &str = r#"生の "文字列" です"#;
        const JOINED: &str = "一行目\\
            二行目";
        const BYTES: &[u8] = b"\\xE8\\xA8\\xAD";
        const KANA: char = 'あ';
        fn lifetime<'a>(text: &'a str) -> &'a str { text }
    `);
    assert.deepEqual(found(result), [
        "2:rust-text:設定",
        "4:rust-text:オン",
        "4:rust-text:オフ",
        "7:rust-text:保存 {count} 回: {on}",
        '9:rust-text:生の "文字列" です',
        "10:rust-text:一行目二行目",
    ]);
    assert.deepEqual(result.errors, []);
});

test("Rust: text handed to a call that shows it is found, also through format!, Some and branches", () => {
    const result = scanRust(`
        fn view(ui: &mut Ui<'_>, theme: &SegalTheme, busy: bool, name: &str) {
            ui.text("Settings file");
            ui.button(if busy { "Please wait" } else { "Save changes" }).aria_label(format!("Save {name} now"));
            section_header(ui, theme, "Voice routes", Some("Send and receive"));
            ui.text(format_args!("{name}: {}", 3));
            ui.text(config.read("Lookup Name"));
            ui.button("ASTAROT").tooltip("settings_id");
            setting_group(ui, theme, "Group title", |ui| {
                let key = "Not Shown";
                log::warn!("Failed to save");
                ui.switch(&mut on, "Send to chatbox");
            });
            let label = "Plain English";
            assert_eq!(label, "Compared Only");
        }
    `);
    assert.deepEqual(found(result), [
        "3:rust-call:text:Settings file",
        "4:rust-call:button:Please wait",
        "4:rust-call:button:Save changes",
        "4:rust-call:aria_label:Save {name} now",
        "5:rust-call:section_header:Voice routes",
        "5:rust-call:section_header:Send and receive",
        "9:rust-call:setting_group:Group title",
        "12:rust-call:switch:Send to chatbox",
    ]);
});

test("Rust: test-only code is not read", () => {
    const result = scanRust(`
        #[cfg(test)]
        use helper::thing;
        fn shown(ui: &mut Ui<'_>) { ui.text("表示する文言"); }
        #[cfg(test)]
        mod tests {
            #[test]
            fn renders() { assert_eq!(text(), "試験の文言"); let _ = [1; 2]; }
        }
        #[cfg(all(test, windows))]
        fn only_in_tests() -> &'static str { "試験だけ" }
        #[test]
        fn alone() { let _ = "単独の試験"; }
        #[cfg(not(test))]
        fn outside_tests() -> &'static str { "試験の外" }
        #[derive(Debug)]
        struct After { label: &'static str }
        const AFTER: After = After { label: "あとの文言" };
    `);
    assert.deepEqual(found(result), ["4:rust-text:表示する文言", "15:rust-text:試験の外", "18:rust-text:あとの文言"]);
    assert.deepEqual(found(scanRust('#![cfg(test)]\nconst A: &str = "試験のファイル";\n')), []);
});

test("Rust: a cfg that also holds outside tests is read", () => {
    const result = scanRust(`
        #[cfg(any(test, windows))]
        fn on_windows_too() -> &'static str { "試験の外でも出る" }
        #[cfg(any(test, feature = "testing"))]
        const SHARED: &str = "機能でも出る";
        #[cfg(any(test))]
        const ONLY: &str = "試験だけの定数";
        #[cfg(all(unix, any(test, all(test, debug_assertions))))]
        const NESTED: &str = "入れ子でも試験だけ";
        #[cfg(all(test, not(windows)))]
        const NOT_WINDOWS: &str = "ほかのOSの試験";
        #[cfg(all(unix, not(test)))]
        const RELEASED: &str = "製品の文言";
        #[cfg_attr(test, allow(dead_code))]
        const ATTR: &str = "属性だけ";
    `);
    assert.deepEqual(found(result), [
        "3:rust-text:試験の外でも出る",
        "5:rust-text:機能でも出る",
        "13:rust-text:製品の文言",
        "15:rust-text:属性だけ",
    ]);
});

test("Rust: a test-only match arm, field or variant ends at its comma", () => {
    const result = scanRust(`
        fn label(kind: Kind) -> &'static str {
            match kind {
                #[cfg(test)]
                Kind::Fake => "試験の腕",
                Kind::Real => "本物の腕",
                #[cfg(test)]
                Kind::Block => { "試験のブロック" }
                Kind::Chosen => if kind.on() { "入" } else { "切" },
                #[cfg(test)]
                Kind::Either => if kind.on() { "試験の入" } else { "試験の切" },
                Kind::Last => "最後の腕",
            }
        }
        const LABELS: Labels = Labels {
            #[cfg(test)]
            fake: "試験の欄",
            real: "本物の欄",
        };
        #[cfg(test)]
        fn generic<A, B>(a: A, b: B) -> &'static str { "試験の関数" }
        const AFTER: &str = "あとの文言";
    `);
    assert.deepEqual(found(result), [
        "6:rust-text:本物の腕",
        "9:rust-text:入",
        "9:rust-text:切",
        "12:rust-text:最後の腕",
        "18:rust-text:本物の欄",
        "22:rust-text:あとの文言",
    ]);
});

test("Rust: a test-only match arm with a struct pattern runs to the end of its value", () => {
    const result = scanRust(`
        fn label(kind: Kind) -> &'static str {
            match kind {
                #[cfg(test)]
                Kind::Named { name: _ } => "試験の腕",
                Kind::Real => "本物の腕",
                #[cfg(test)]
                Kind::Block { .. } => { "試験のブロック" }
                Kind::Chosen { on } => if on { "入" } else { "切" },
                #[cfg(test)]
                Kind::A { .. } | Kind::B { inner: Inner { .. } } if kind.on() => "試験の組",
                Kind::Next => "次の腕",
                #[cfg(test)]
                Kind::Built { .. } => Label { text: "試験の構造体" }.text,
                Kind::After => "あとの腕",
                #[cfg(test)]
                Kind::Last { .. } => "試験の最後"
            }
        }
        enum Kind {
            #[cfg(test)]
            Fake { label: &'static str },
            Real,
        }
        const AFTER: &str = "あとの文言";
    `);
    assert.deepEqual(found(result), [
        "6:rust-text:本物の腕",
        "9:rust-text:入",
        "9:rust-text:切",
        "12:rust-text:次の腕",
        "15:rust-text:あとの腕",
        "25:rust-text:あとの文言",
    ]);
});

test("Rust: #![cfg(test)] inside a module covers that module only", () => {
    const result = scanRust(`
        const BEFORE: &str = "前の文言";
        mod checks {
            #![cfg(test)]
            const INSIDE: &str = "試験のモジュール";
            mod deeper { const DEEPER: &str = "その中"; }
        }
        mod shown {
            #![allow(dead_code)]
            const SHOWN: &str = "出る文言";
        }
        fn view(ui: &mut Ui<'_>) { ui.text("Shown after it"); }
    `);
    assert.deepEqual(found(result), [
        "2:rust-text:前の文言",
        "10:rust-text:出る文言",
        "12:rust-call:text:Shown after it",
    ]);
    // At the top of a file it covers the file.
    assert.deepEqual(
        found(scanRust('#![cfg(test)]\nmod a { const A: &str = "試験"; }\nconst B: &str = "試験";\n')),
        [],
    );
});

test("Rust: i18n-exempt comments with a reason are allowed", () => {
    const result = scanRust(`
        // i18n-exempt: a font's own name
        const MEIRYO: &str = "メイリオ";
        const STILL: &str = "まだ直書き";
        const SAME_LINE: &str = "同じ行"; // i18n-exempt: sample text for measuring glyphs
        const NEXT: &str = "次の行";
        // i18n-exempt-start: font names
        const A: &str = "游ゴシック";
        const B: &str = "ヒラギノ";
        // i18n-exempt-end
        // i18n-exempt
        const NO_REASON: &str = "理由なし";
    `);
    assert.deepEqual(
        result.hardcoded.map((h) => h.text),
        ["まだ直書き", "次の行", "理由なし"],
    );
    assert.equal(result.errors.length, 1);
    assert.match(result.errors[0].message, /needs a reason/);
    assert.match(scanRust("// i18n-exempt-start: open\n").errors[0].message, /without i18n-exempt-end/);
});

test("Rust: keys named as strings must exist", () => {
    const { keys } = scanRust(`
        fn keys() {
            Key::find("main.title"); Key::find("main.files"); Key::find("main.missing"); Key::find("main");
            let lists = ["main.list", "voice", "voice.gone"];
            let file = "voice.pth"; let other = "config.toml"; let unknown = "nope.title";
            Key::find("nope.title");
        }
    `);
    assert.deepEqual(
        keys.map((k) => `${k.line}: ${k.message}`),
        [
            '3: "main.missing" is not defined in the reference locale',
            // A string that only looks like a key may name a group; Key::find takes one text.
            '3: "main" names a group of keys, not one text',
            '4: "voice.gone" is not defined in the reference locale',
            '6: "nope.title" is not defined in the reference locale',
        ],
    );
    assert.deepEqual(
        scanRust('fn f() { Key::find("main.list"); }').keys.map((k) => k.message),
        ['"main.list" names a group of keys, not one text'],
    );
});

test("Rust: Key::find takes the base of a plural, not one of its forms", () => {
    // The Rust index has a plural under its base only, so a form's name finds nothing there.
    const plurals = keyIndex(
        parseLocale(
            'main:\n  files_one: "{{count}} file"\n  files_other: "{{count}} files"\n  jump_other: "Jump elsewhere"\n  lone_one: "One"\n',
            "en",
        ),
    );
    const options = { index: plurals, needsTranslation: makeNeedsTranslation([]) };
    const { keys } = scanRustSource(
        "native/ui/src/a.rs",
        `
        fn keys(flag: bool) {
            Key::find("main.files"); Key::find("main.jump_other"); Key::find("main.lone_one");
            Key::find("main.files_one"); Key::find("main.files_other");
            Key::find(if flag { "main.files_one" } else { "main.files" });
            Key::find("main.files_few");
        }
    `,
        options,
    );
    assert.deepEqual(
        keys.map((k) => `${k.line}: ${k.message}`),
        [
            '4: "main.files_one" is one form of the plural "main.files"; Key::find takes "main.files"',
            '4: "main.files_other" is one form of the plural "main.files"; Key::find takes "main.files"',
            '5: "main.files_one" is one form of the plural "main.files"; Key::find takes "main.files"',
            '6: "main.files_few" is not defined in the reference locale',
        ],
    );
    // i18next finds a form by its name, so the Tauri UI's check stays as it was.
    const tauri = scanSource(
        "src-ui/A.jsx",
        't("main.files_one"); t("main.files"); t("main.jump_other"); t("main.files_few");',
        options,
    );
    assert.deepEqual(
        tauri.keys.map((k) => k.message),
        ['"main.files_few" is not defined in the reference locale'],
    );
});

test("Rust: the argument of Key::find is a key whatever it looks like", () => {
    const { keys, hardcoded } = scanRust(`
        fn keys() {
            Key::find("missing"); Key::find("main"); Key::find("voice.pth"); Key::find("Not A Key");
            Key::find("main.title"); Key::find("");
            let plain = ["missing", "Not A Key"];
        }
    `);
    assert.deepEqual(
        keys.map((k) => `${k.line}: ${k.message}`),
        [
            '3: "missing" is not defined in the reference locale',
            '3: "main" names a group of keys, not one text',
            '3: "voice.pth" is not defined in the reference locale',
            '3: "Not A Key" is not defined in the reference locale',
            '4: "" is not defined in the reference locale',
        ],
    );
    assert.deepEqual(hardcoded, []);
});

test("Rust: Key::find checks a key behind parentheses and branches", () => {
    const { keys } = scanRust(`
        fn keys(flag: bool, kind: Kind, code: &str) {
            Key::find(if flag { "nope.title" } else { "main.title" });
            Key::find(("gone"));
            Key::find(match kind { Kind::A => "voice.ok", Kind::B => { "voice.gone" } _ => "main.files" });
            Key::find(if code == "nope.code" { "main.title" } else if "nope.other" != code { "voice.ok" } else { "main.absent" });
            Key::find(match code { "nope.pattern" | "nope.second" => "main.title", _ => "voice.ok" });
            Key::find(&format!("nope.{code}"));
            Key::find(code.strip_prefix("nope.prefix").unwrap_or("nope.argument"));
            Key::find(lookup(|name| { "nope.closure" }));
            let later = if flag { "nope.later" } else { "main.title" };
        }
    `);
    assert.deepEqual(
        keys.map((k) => `${k.line}: ${k.message}`),
        [
            '3: "nope.title" is not defined in the reference locale',
            '4: "gone" is not defined in the reference locale',
            '5: "voice.gone" is not defined in the reference locale',
            '6: "main.absent" is not defined in the reference locale',
        ],
    );
});

test("Rust: a test-only const, static or let runs to its semicolon", () => {
    const result = scanRust(`
        #[cfg(test)]
        const TEXT: &str = if true { "試験A" } else { "試験B" };
        #[cfg(test)]
        pub(crate) static TABLE: [&str; 2] = match 1 { 1 => { ["試験C", "試験D"] } _ => ["試験E", "試験F"] };
        fn view(ui: &mut Ui<'_>, kind: Kind) {
            #[cfg(test)]
            let label = if kind.on() { "試験G" } else if kind.off() { "試験H" } else { "試験I" };
            ui.text("本番の文言");
        }
        #[cfg(test)]
        pub const fn helper() -> &'static str { "試験J" }
        const AFTER: &str = "あとの文言";
        #[cfg(test)]
        const unsafe fn other() -> &'static str { "試験K" }
        fn last() -> &'static str { "最後の文言" }
    `);
    assert.deepEqual(found(result), ["9:rust-text:本番の文言", "13:rust-text:あとの文言", "16:rust-text:最後の文言"]);
});

test("Rust: Key::find checks the results of a match, not its patterns", () => {
    const { keys } = scanRust(`
        fn keys(code: &str, enabled: bool, name: Option<&str>) {
            Key::find(match (code, enabled) { ("not a key", true) => "main.title", _ => "voice.ok" });
            Key::find(match (code, enabled) {
                ("still not", _) | (_, true) => "main.gone",
                (other, _) if other == "nor this" || known(other, "nor that") => { "voice.gone" }
                ("last pattern", false) => if enabled { "nope.branch" } else { "voice.ok" },
                _ => "main.absent",
            });
            Key::find(match name { Some("wrapped") => "nope.result", Some(["in", "a list"]) => ("gone"), _ => "voice.ok" });
        }
    `);
    assert.deepEqual(
        keys.map((k) => `${k.line}: ${k.message}`),
        [
            '5: "main.gone" is not defined in the reference locale',
            '6: "voice.gone" is not defined in the reference locale',
            '7: "nope.branch" is not defined in the reference locale',
            '8: "main.absent" is not defined in the reference locale',
            '10: "nope.result" is not defined in the reference locale',
            '10: "gone" is not defined in the reference locale',
        ],
    );
});

test("Rust: a literal that looks like a key is not one where it is only compared or matched", () => {
    const { keys } = scanRust(`
        fn keys(code: &str, kind: Kind, name: Option<&str>) {
            Key::find(match code { "main.absent" => "main.title", _ => "voice.ok" });
            Key::find(match code { "main.first" | "main.second" => "main.gone", _ => "voice.ok" });
            let text = match name { Some("main.wrapped") => "main.nope", Some(["main.in", "main.list"]) => "voice.ok", _ => "voice.none" };
            match kind { Kind::Named { code: "main.field" } => {} Kind::Other(other) if other == "main.guard" || known(other, "main.argument") => {} _ => {} }
            if code == "main.equal" || "main.reversed" != code {}
            while next() != "main.loop" {}
            if let Some("main.letpattern") = name { use_key("main.inlet"); }
            if lookup("main.called").is_some() {}
            const CODES: [&str; 2] = ["main.title", "main.listed"];
            let picked = "main.picked";
            let closure = |_| "main.closure";
            fn tail() -> &'static str { "main.tail" }
            let later = match code { "main.before" => 1, _ => 2 }; let after = "main.after";
        }
    `);
    assert.deepEqual(
        keys.map((k) => `${k.line}: ${k.message}`),
        [
            '4: "main.gone" is not defined in the reference locale',
            '5: "main.nope" is not defined in the reference locale',
            '5: "voice.none" is not defined in the reference locale',
            '6: "main.argument" is not defined in the reference locale',
            '9: "main.inlet" is not defined in the reference locale',
            '10: "main.called" is not defined in the reference locale',
            '11: "main.listed" is not defined in the reference locale',
            '12: "main.picked" is not defined in the reference locale',
            '13: "main.closure" is not defined in the reference locale',
            '14: "main.tail" is not defined in the reference locale',
            '15: "main.after" is not defined in the reference locale',
        ],
    );
});

test("Rust: Key::find checks what a block gives, not what it sets on the way", () => {
    const { keys } = scanRust(`
        fn keys(flag: bool) {
            Key::find({ let _note = "not a key"; "main.title" });
            Key::find({ let _note = ("not a key"); if flag { "nope.block" } else { "voice.ok" } });
            Key::find({
                let picked = if flag { "not a result" } else { "nor this" };
                let list = ["nor", "these"];
                note(picked);
                match flag { true => { let inner = "not this either"; "main.gone" } false => "voice.ok" }
            });
            Key::find({ "nope.only" });
        }
    `);
    assert.deepEqual(
        keys.map((k) => `${k.line}: ${k.message}`),
        [
            '4: "nope.block" is not defined in the reference locale',
            '9: "main.gone" is not defined in the reference locale',
            '11: "nope.only" is not defined in the reference locale',
        ],
    );
});

test("Rust: a literal a condition or a pattern compares with is not text of the call", () => {
    const result = scanRust(`
        fn view(ui: &mut Ui<'_>, status: &str, kind: Kind) {
            ui.text(if status == "not ready" { "Still waiting" } else { "Now ready" });
            ui.label(if "not done" != status { "Still working" } else { "All done" });
            ui.text(match status {
                "not ready" | "not set" => "Please wait",
                other if other == "not known" => "Not known",
                _ => "Now ready",
            });
            ui.text(match kind { Kind::Named { name: "exact name" } => "Has a name", Kind::Other(Some("exact other")) => "Other one", _ => "No name" });
            if ui.button("Click here").clicked() { ui.text("Was clicked"); }
            while ui.checkbox(&mut on, "Keep going") { ui.label(format!("Round {n}")); }
            match ui.button("Press here") { Pressed if ui.confirm("Really press") => ui.text("Was pressed"), _ => {} }
            ui.text({ let note = "Not shown"; ui.label("Shown inside"); "Shown last" });
            ui.tooltip(|| "From a closure");
            ui.text(if let Kind::Named { name: "exact name" } = kind { "Named so" } else { "Named other" });
            if status == "状態の比較" {}
        }
    `);
    assert.deepEqual(found(result), [
        "3:rust-call:text:Still waiting",
        "3:rust-call:text:Now ready",
        "4:rust-call:label:Still working",
        "4:rust-call:label:All done",
        "6:rust-call:text:Please wait",
        "7:rust-call:text:Not known",
        "8:rust-call:text:Now ready",
        "10:rust-call:text:Has a name",
        "10:rust-call:text:Other one",
        "10:rust-call:text:No name",
        "11:rust-call:button:Click here",
        "11:rust-call:text:Was clicked",
        "12:rust-call:checkbox:Keep going",
        "12:rust-call:label:Round {n}",
        "13:rust-call:button:Press here",
        "13:rust-call:confirm:Really press",
        "13:rust-call:text:Was pressed",
        "14:rust-call:label:Shown inside",
        "14:rust-call:text:Shown last",
        "15:rust-call:tooltip:From a closure",
        "16:rust-call:text:Named so",
        "16:rust-call:text:Named other",
        // Japanese is text wherever it stands, also in a comparison.
        "17:rust-text:状態の比較",
    ]);
});

test("Rust: a lower-case word is text where a call takes its label", () => {
    const result = scanRust(
        `
        fn view(ui: &mut Ui<'_>, theme: &SegalTheme, on: &mut bool, kind: Kind) {
            ui.button("start"); ui.button("Start");
            ui.text("ready").tooltip("stop"); ui.heading(format!("saved"));
            ui.switch(on, "mute"); ui.checkbox(on, "send"); ui.radio(&mut kind, Kind::A, "fast");
            ui.tooltip(&response, "copy"); ui.toast("sent").action("undo", Undo);
            setting_row(ui, theme, "volume", Some("loudness"), |ui, extra| {});
            section_header(ui, theme, if *on { "routes" } else { "voice" }, None);
            status_readout(ui, theme, ReadoutTone::Ok, "running"); toast(ui, ToastTone::Info, "done");
            group.item("left", "west"); accordion.item("general"); ui.field("name");
            ui.alert_dialog("delete-voice", "delete"); rich.link("docs", "docs-link");
            painter.text(font, (0.0, 0.0), "drawn", color); ui.text(["first", "second"][n]);
            ui.button("ASTAROT"); ui.button("ms"); ui.button("{count} ms"); ui.button("save_id"); ui.button("sign-in"); ui.text("docs/a.md");
            f.debug_struct("View").field("bytes", &self.len()).field("offset", &self.offset);
            ui.text(&config["preset"]); ui.text(&config["Preset Name"][0]); ui.text(names()["shown"]);
            ui.text(config.read("lookup")); ui.button(icon("play"));
            ui.error("code"); ui.label("plain"); ui.title("one", "two"); setting_row("volume");
            ui.toast("saved_id", extra); ui.checkbox("checkbox-id", on);
        }
    `,
        { terms: ["ASTAROT", "ms"] },
    );
    assert.deepEqual(found(result), [
        "3:rust-call:button:start",
        "3:rust-call:button:Start",
        "4:rust-call:text:ready",
        "4:rust-call:tooltip:stop",
        "4:rust-call:heading:saved",
        "5:rust-call:switch:mute",
        "5:rust-call:checkbox:send",
        "5:rust-call:radio:fast",
        "6:rust-call:tooltip:copy",
        "6:rust-call:toast:sent",
        "6:rust-call:action:undo",
        "7:rust-call:setting_row:volume",
        "7:rust-call:setting_row:loudness",
        "8:rust-call:section_header:routes",
        "8:rust-call:section_header:voice",
        "9:rust-call:status_readout:running",
        "9:rust-call:toast:done",
        // The value of an item, the key of a dialog or of a link are names; the text is the label.
        "10:rust-call:item:west",
        "10:rust-call:item:general",
        "10:rust-call:field:name",
        "11:rust-call:alert_dialog:delete",
        "11:rust-call:link:docs",
        "12:rust-call:text:drawn",
        "12:rust-call:text:first",
        "12:rust-call:text:second",
        // Line 13: the allowed terms stay allowed, and a literal with more than letters in it is a
        // name, not a word. Line 14: the field of a Debug output has two
        // arguments. Line 15: what stands in an index names an entry. Lines 16 to 18: the argument
        // of another call, a call whose label has no known place, and a place that is not the
        // label's.
    ]);
});

test("Rust: the tokens keep strings, comments and lifetimes apart", () => {
    const { tokens, comments } = tokenize(
        'fn f<\'a>(x: &\'a str) { g("a\\"b", r"c\\d", r##"e"#f"##, \'"\', \'\\\'\', b\'"\', b\'\\\'\', "\\u{3042}\\n"); } // "g"\n',
    );
    assert.deepEqual(
        tokens.filter((t) => t.type === "string").map((t) => t.value),
        ['a"b', "c\\d", 'e"#f', "あ\n"],
    );
    assert.deepEqual(
        comments.map((c) => c.text),
        [' "g"'],
    );
});

test("Rust: a Unicode escape that is not closed is an error, and the scan goes on", () => {
    // A file being edited: no "}" up to its end. The scan must still come to an end.
    const open = scanRust('const A: &str = "\\u{3042');
    assert.deepEqual(
        open.errors.map((e) => `${e.file}:${e.line}:${e.column}: ${e.message}`),
        ['native/ui/src/a.rs:1:18: \\u{ is not a Unicode escape: it needs 1 to 6 hex digits and a "}"'],
    );
    // The "}" of something else does not close it, and the text after it is still read.
    const result = scanRust(`
        const A: &str = "\\u{3042";
        const B: &str = "あとの文言";
        fn f() { g("\\u{110000}", "\\u{}", "\\u{zz}", "\\u"); }
        const C: &str = "\\u{30_42}\\u{1F600}の文言";
    `);
    assert.deepEqual(
        result.errors.map((e) => `${e.line}:${e.column}`),
        ["2:26", "4:21", "4:35", "4:43", "4:53"],
    );
    assert.deepEqual(found(result), ["3:rust-text:あとの文言", "5:rust-text:あ\u{1F600}の文言"]);
    // The other literals that are cut off by the end of the file end with it too.
    for (const cut of [
        '"abc',
        '"abc\\',
        '"\\x4',
        'r#"abc',
        'b"abc',
        "b'a",
        "b'\\",
        "'\\",
        "'a",
        "/* a /* b */",
        "// a",
    ]) {
        assert.deepEqual(scanRust(`const A: u8 = ${cut}`).hardcoded, [], cut);
    }
});
