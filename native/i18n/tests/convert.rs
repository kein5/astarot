//! The conversion of `build.rs`, held to made-up locales: the cases the real locale files have
//! few or none of (braces, line breaks, blanks at the ends, what it refuses).

use std::sync::{Mutex, PoisonError};

use cpui::i18n::{Message, Translations};

#[allow(dead_code)]
#[path = "../codegen/convert.rs"]
mod convert;

use convert::{Catalog, Locale, convert, fluent_id, read_locale, rust_index, rust_keys};

/// cpui's translations are one for the process; the tests that install some take turns.
static TURN: Mutex<()> = Mutex::new(());

fn catalog(sources: &[(&str, &str)]) -> Result<Catalog, String> {
    let locales: Vec<Locale> = sources
        .iter()
        .map(|(language, source)| read_locale(language, source))
        .collect::<Result<_, _>>()?;
    convert(&locales)
}

/// Installs the made-up locales, which have no problems, and returns what `show` shows in
/// `language`.
fn shown(sources: &[(&str, &str)], language: &str, show: impl Fn() -> Vec<String>) -> Vec<String> {
    shown_with(sources, language, &[], show)
}

/// The same for locales with the `problems` that cpui's check reports.
fn shown_with(
    sources: &[(&str, &str)],
    language: &str,
    problems: &[&str],
    show: impl Fn() -> Vec<String>,
) -> Vec<String> {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let catalog = catalog(sources).expect("the locales convert");
    let mut translations = Translations::new();
    for (tag, file) in catalog.fluent {
        translations = translations.add(&tag, file);
    }
    assert_eq!(translations.check(), problems);
    translations.install();
    assert!(cpui::i18n::set_language(language));
    show()
}

fn text(id: &str) -> String {
    Message::new(id).to_string()
}

#[test]
fn a_nested_key_becomes_one_message_with_its_variables() {
    let en = "page:\n  title: \"Hello {{name}}\"\n  nested:\n    \"on\": \"On\"\n";
    let ja = "page:\n  title: \"こんにちは{{ name }}\"\n  nested:\n    \"on\": \"オン\"\n";
    let catalog = catalog(&[("en", en), ("ja", ja)]).unwrap();
    let names: Vec<(&str, &str, &[String])> = catalog
        .messages
        .iter()
        .map(|m| (m.key.as_str(), m.id.as_str(), m.variables.as_slice()))
        .collect();
    assert_eq!(
        names,
        [
            ("page.nested.on", "page-nested-on", &[][..]),
            ("page.title", "page-title", &["name".to_owned()][..]),
        ]
    );
    let lines = shown(&[("en", en), ("ja", ja)], "ja", || {
        vec![
            Message::new("page-title")
                .arg("name", "ASTAROT")
                .to_string(),
            text("page-nested-on"),
        ]
    });
    assert_eq!(lines, ["こんにちはASTAROT", "オン"]);
}

#[test]
fn text_that_fluent_would_read_as_syntax_is_shown_as_it_is() {
    let en = concat!(
        "a:\n",
        "  braces: \"Type {name} or {{name}}, then }\"\n",
        "  open: \"{{ never closed\"\n",
        "  lines: \"First line\\nSecond line\\n\\n.dot [bracket] *star\"\n",
        "  separator: \", \"\n",
        "  blanks: \"  two before and one after \"\n",
        "  wide: \"　\"\n",
        "  dot: \".pth files\"\n",
        "  bracket: \"[one] is not a variant\"\n",
        "  star: \"*required\"\n",
        "  quotes: 'She said \"no\" \\ maybe'\n",
        "  tab: \"a\\tb\"\n",
        "  equals: \"= not a message\"\n",
        "  hash: \"# not a comment\"\n",
        "  minus: \"-not-a-term\"\n",
    );
    let lines = shown(&[("en", en)], "en", || {
        vec![
            Message::new("a-braces").arg("name", "N").to_string(),
            text("a-open"),
            text("a-lines"),
            text("a-separator"),
            text("a-blanks"),
            text("a-wide"),
            text("a-dot"),
            text("a-bracket"),
            text("a-star"),
            text("a-quotes"),
            text("a-tab"),
            text("a-equals"),
            text("a-hash"),
            text("a-minus"),
        ]
    });
    assert_eq!(
        lines,
        [
            "Type {name} or N, then }",
            "{{ never closed",
            "First line\nSecond line\n\n.dot [bracket] *star",
            ", ",
            "  two before and one after ",
            "　",
            ".pth files",
            "[one] is not a variant",
            "*required",
            "She said \"no\" \\ maybe",
            "a\tb",
            "= not a message",
            "# not a comment",
            "-not-a-term",
        ]
    );
}

#[test]
fn a_text_with_many_braces_is_shown_to_its_end() {
    // Fluent stops showing a message at its 101st placeable. Each run of text that needs a string
    // literal is one placeable, however many braces it holds.
    let braces = "{item}".repeat(51);
    let lines = "line\\n".repeat(120);
    let en = format!(
        concat!(
            "a:\n",
            "  braces: \"{braces}END\"\n",
            "  lines: \"{lines}END\"\n",
            "  mixed: \"{{{{name}}}}{braces}{{{{name}}}} {{ \\\"q\\\" \\\\ }} END \"\n",
            "  n_one: \"{{{{count}}}} of {braces}END\"\n",
            "  n_other: \"{{{{count}}}} of {braces}ENDS\"\n",
        ),
        braces = braces,
        lines = lines,
    );
    let sources = [("en", en.as_str())];
    let shown = shown(&sources, "en", || {
        vec![
            text("a-braces"),
            text("a-lines"),
            Message::new("a-mixed").arg("name", "N").to_string(),
            Message::new("a-n").arg("count", 1).to_string(),
            Message::new("a-n").arg("count", 2).to_string(),
        ]
    });
    assert_eq!(
        shown,
        [
            format!("{braces}END"),
            format!("{}END", "line\n".repeat(120)),
            format!("N{braces}N {{ \"q\" \\ }} END "),
            format!("1 of {braces}END"),
            format!("2 of {braces}ENDS"),
        ]
    );
    // One literal for the whole run, with Fluent's escapes for `"` and `\`.
    let catalog = catalog(&sources).unwrap();
    let file = &catalog.fluent[0].1;
    assert!(
        file.contains(&format!("a-braces = {{\"{braces}\"}}END\n")),
        "{file}"
    );
    assert!(
        file.contains("{ $name } {\"{ \\\"q\\\" \\\\ } END \"}\n"),
        "{file}"
    );
}

#[test]
fn a_text_with_more_placeables_than_fluent_shows_stops_the_build_with_the_key() {
    let refused = |source: &str| catalog(&[("en", source)]).unwrap_err();
    let values = |count: usize| "{{v}}".repeat(count);
    let all = |id: &'static str, count: i32| {
        move || {
            vec![
                Message::new(id)
                    .arg("v", "x")
                    .arg("count", count)
                    .to_string(),
            ]
        }
    };

    // 100 placeables are shown in full.
    let most = format!("a: \"{}END\"\n", values(100));
    assert_eq!(
        shown(&[("en", &most)], "en", all("a", 0)),
        [format!("{}END", "x".repeat(100))]
    );
    // One more, as a variable or as text that needs a literal, is not.
    let error = refused(&format!("a:\n  b: \"{}END\"\n", values(101)));
    assert_eq!(
        error,
        "locales/en.yml: a.b: the text needs 101 Fluent placeables (its {{variables}} and the \
         runs of text around braces and line breaks); Fluent shows a message up to its 100th \
         and drops the rest. Split the text or use fewer of them"
    );
    assert!(
        refused(&format!("a: \"}}{}END\"\n", values(100)))
            .starts_with("locales/en.yml: a: the text needs 101 Fluent placeables")
    );

    // The select of a plural is a placeable too, so a form has one less.
    let plural = |count: usize| {
        format!(
            "n_one: \"{{{{count}}}}\"\nn_other: \"{{{{count}}}}{}END\"\n",
            values(count)
        )
    };
    assert_eq!(
        shown(&[("en", &plural(98))], "en", all("n", 2)),
        [format!("2{}END", "x".repeat(98))]
    );
    assert!(
        refused(&plural(99))
            .starts_with("locales/en.yml: n_other: the text needs 101 Fluent placeables")
    );
}

#[test]
fn the_forms_of_a_plural_become_one_message_that_selects_on_count() {
    let en = concat!(
        "files_one: \"{{count}} file in {{folder}}\"\n",
        "files_other: \"{{count}} files in {{folder}}\"\n",
        "single_one: \"One item\"\n",
        "single_other: \"{{count}} items\"\n",
        // No form uses {{count}}: two texts of their own, as in the gate.
        "jump_other: \"Jump to another\"\n",
        "jump_one: \"Jump to one\"\n",
    );
    let ja = concat!(
        "files_one: \"{{folder}}に{{count}}件\"\n",
        "files_other: \"{{folder}}に{{count}}件\"\n",
        "single_one: \"{{count}}件\"\n",
        "single_other: \"{{count}}件\"\n",
        "jump_other: \"ほかへ移動\"\n",
        "jump_one: \"1つへ移動\"\n",
    );
    let catalog = catalog(&[("en", en), ("ja", ja)]).unwrap();
    let keys: Vec<(&str, &[String])> = catalog
        .messages
        .iter()
        .map(|m| (m.key.as_str(), m.variables.as_slice()))
        .collect();
    let count = ["count".to_owned()];
    let both = ["count".to_owned(), "folder".to_owned()];
    assert_eq!(
        keys,
        [
            ("files", &both[..]),
            ("jump_one", &[][..]),
            ("jump_other", &[][..]),
            ("single", &count[..]),
        ]
    );
    let show = || {
        vec![
            Message::new("files")
                .arg("count", 1)
                .arg("folder", "A")
                .to_string(),
            Message::new("files")
                .arg("count", 2)
                .arg("folder", "A")
                .to_string(),
            Message::new("single").arg("count", 1).to_string(),
            Message::new("single").arg("count", 0).to_string(),
            text("jump_other"),
        ]
    };
    assert_eq!(
        shown(&[("en", en), ("ja", ja)], "en", show),
        [
            "1 file in A",
            "2 files in A",
            "One item",
            "0 items",
            "Jump to another"
        ]
    );
    assert_eq!(
        shown(&[("en", en), ("ja", ja)], "ja", show),
        ["Aに1件", "Aに2件", "1件", "0件", "ほかへ移動"]
    );
}

#[test]
fn a_zero_form_is_shown_for_the_count_zero_in_every_language() {
    // i18next looks for `_zero` first when the count is 0, also in a language whose plural rules
    // have no "zero" category (English, Japanese).
    let en = concat!(
        "items_zero: \"No items\"\n",
        "items_one: \"{{count}} item\"\n",
        "items_other: \"{{count}} items\"\n",
    );
    let ja = concat!(
        "items_zero: \"なし\"\n",
        "items_one: \"{{count}}件\"\n",
        "items_other: \"{{count}}件\"\n",
    );
    let catalog = catalog(&[("en", en), ("ja", ja)]).unwrap();
    let keys: Vec<(&str, &[String])> = catalog
        .messages
        .iter()
        .map(|m| (m.key.as_str(), m.variables.as_slice()))
        .collect();
    assert_eq!(keys, [("items", &["count".to_owned()][..])]);
    let show = || {
        vec![
            Message::new("items").arg("count", 0).to_string(),
            Message::new("items").arg("count", 0_usize).to_string(),
            Message::new("items").arg("count", 0.0).to_string(),
            Message::new("items").arg("count", 1).to_string(),
            Message::new("items").arg("count", 2).to_string(),
            Message::new("items").arg("count", 10).to_string(),
        ]
    };
    assert_eq!(
        shown(&[("en", en), ("ja", ja)], "en", show),
        [
            "No items", "No items", "No items", "1 item", "2 items", "10 items"
        ]
    );
    assert_eq!(
        shown(&[("en", en), ("ja", ja)], "ja", show),
        ["なし", "なし", "なし", "1件", "2件", "10件"]
    );
}

#[test]
fn a_text_missing_from_a_language_is_shown_in_the_first_one() {
    let sources = [("en", "a: \"A\"\nb: \"B\"\n"), ("ja", "a: \"エー\"\n")];
    let lines = shown_with(&sources, "ja", &["ja: b is missing"], || {
        vec![text("a"), text("b")]
    });
    assert_eq!(lines, ["エー", "B"]);
}

#[test]
fn what_cannot_become_the_same_text_stops_the_build_with_the_key() {
    let refused = |source: &str| catalog(&[("en", source)]).unwrap_err();
    assert!(refused("a: \"$t(b)\"\nb: \"B\"\n").starts_with("locales/en.yml: a: $t() nesting"));
    assert!(
        refused("a: \"{{total, number}}\"\n")
            .starts_with("locales/en.yml: a: {{total, number}} has a format")
    );
    assert!(refused("a: \"{{user.name}}\"\n").contains("a: {{user.name}} is not a variable name"));
    assert!(refused("a: \"{{}}\"\n").contains("a: {{}} is not a variable name"));
    assert!(
        refused("a-b: \"A\"\n")
            .contains("a-b: every part of a key must be letters, digits and _ only")
    );
    assert!(refused("1st: \"A\"\n").contains("1st: a key must start with a letter"));
    assert!(refused("a: 3\n").contains("a: the value must be text"));
    assert!(
        refused("404: \"Not found\"\n").contains("is not text"),
        "a key that YAML reads as a number"
    );
    assert!(refused("a:\n  - \"A\"\n").contains("a: the value must be text"));
    assert!(refused("- \"A\"\n").contains("the top level must be one mapping"));
    assert!(refused("a: \"unclosed\n").starts_with("locales/en.yml: YAML error"));
    assert!(
        refused("n_one: \"{{count}} one\"\n").contains("the plural n has no n_other form"),
        "a plural needs the form Fluent falls back to"
    );
    assert!(
        refused("n: \"N\"\nn_one: \"{{count}}\"\nn_other: \"{{count}}\"\n")
            .contains("n is both a text and the base of the plural")
    );
}

#[test]
fn a_key_written_twice_stops_the_build_with_the_file_and_the_key() {
    let refused = |source: &str| catalog(&[("en", source)]).unwrap_err();
    // i18next may show the nested text where the last one written would win here.
    assert_eq!(
        refused("a:\n  b: \"Nested\"\n\"a.b\": \"Dotted\"\n"),
        "locales/en.yml: a.b is written twice (as nested keys and as a name with dots); \
         keep one of them"
    );
    assert!(
        refused("\"a.b\": \"Dotted\"\na:\n  b: \"Nested\"\n")
            .starts_with("locales/en.yml: a.b is written twice")
    );
    assert!(
        refused("a:\n  b:\n    c: \"Nested\"\n  \"b.c\": \"Dotted\"\n")
            .starts_with("locales/en.yml: a.b.c is written twice")
    );
    // The forms of a plural are keys as any other.
    let plural = concat!(
        "a:\n",
        "  n_one: \"{{count}} thing\"\n",
        "  n_other: \"{{count}} things\"\n",
        "\"a.n_one\": \"{{count}} item\"\n",
    );
    assert!(refused(plural).starts_with("locales/en.yml: a.n_one is written twice"));
    // The other languages are held to it too, by their own file's name.
    let ja = catalog(&[
        ("en", "a:\n  b: \"B\"\n"),
        ("ja", "a:\n  b: \"ビー\"\n\"a.b\": \"ビー\"\n"),
    ])
    .unwrap_err();
    assert!(ja.starts_with("locales/ja.yml: a.b is written twice"));
    // A name with dots alone is the same key as the nested one, and is fine.
    let dotted = catalog(&[("en", "\"a.b\": \"Dotted\"\na:\n  c: \"Nested\"\n")]).unwrap();
    let keys: Vec<&str> = dotted.messages.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, ["a.b", "a.c"]);
}

#[test]
fn a_fluent_id_is_the_key_with_its_parts_joined() {
    assert_eq!(fluent_id("studio.minimize").unwrap(), "studio-minimize");
    assert_eq!(
        fluent_id("backend_errors.ASR_ERROR").unwrap(),
        "backend_errors-ASR_ERROR"
    );
    assert_eq!(fluent_id("a.404").unwrap(), "a-404");
    assert!(fluent_id("a..b").is_err());
    assert!(
        fluent_id("a.b-c").is_err(),
        "a - inside a part could meet another key's id"
    );
    assert!(fluent_id("_a").is_err());
}

#[test]
fn the_constants_follow_the_groups_of_the_keys() {
    let en = concat!(
        "page:\n",
        "  title: \"Title {{name}}\"\n",
        "  use: \"Use\"\n",
        "  type:\n",
        "    self:\n",
        "      ok: \"OK\"\n",
        "  \"404\":\n",
        "    \"404\": \"Not found\"\n",
        "errors:\n",
        "  ASR_ERROR: \"Failed\"\n",
        "  ASR_ERROR_mic: \"Mic failed\"\n",
        "  files_one: \"{{count}} file\"\n",
        "  files_other: \"{{count}} files\"\n",
    );
    let source = rust_keys(&catalog(&[("en", en)]).unwrap().messages).unwrap();
    for expected in [
        "pub mod page {",
        "    #[doc = \"`page.title`: Title {{name}}\"]",
        "    pub const TITLE: crate::Key = crate::Key::new(\"page-title\", \"page.title\", &[\"name\"]);",
        "    pub const USE: crate::Key = crate::Key::new(\"page-use\", \"page.use\", &[]);",
        "    pub mod r#type {",
        "        pub mod self_ {",
        "            pub const OK: crate::Key",
        "    pub mod _404 {",
        "        pub const K404: crate::Key",
        "    pub const ASR_ERROR: crate::Key",
        "    pub const ASR_ERROR_MIC: crate::Key",
        "    pub const FILES: crate::Key = crate::Key::new(\"errors-files\", \"errors.files\", &[\"count\"]);",
    ] {
        assert!(source.contains(expected), "{expected}\nis not in\n{source}");
    }
    // The index is sorted by key, as the lookup by name needs: upper case before lower case.
    let index = rust_index(&catalog(&[("en", en)]).unwrap().messages);
    assert!(
        index.contains("static INDEX: [crate::Key; 7] = ["),
        "{index}"
    );
    let order: Vec<usize> = [
        "\"errors.ASR_ERROR\"",
        "\"errors.ASR_ERROR_mic\"",
        "\"errors.files\"",
        "\"page.404.404\"",
    ]
    .iter()
    .map(|name| index.find(name).unwrap())
    .collect();
    assert!(order.is_sorted(), "{order:?}");

    // A key at the top may have any name: the constants' file declares nothing but the constants
    // and their modules, so `all` or `index` meets no name of the crate.
    let top = catalog(&[(
        "en",
        "all: \"All\"\nindex: \"Index\"\nkeys:\n  all: \"All\"\n",
    )]);
    let top = rust_keys(&top.unwrap().messages).unwrap();
    let items: Vec<&str> = top
        .lines()
        .filter(|line| !line.starts_with([' ', '/', '#', '}']))
        .collect();
    assert_eq!(
        items,
        [
            "pub const ALL: crate::Key = crate::Key::new(\"all\", \"all\", &[]);",
            "pub const INDEX: crate::Key = crate::Key::new(\"index\", \"index\", &[]);",
            "pub mod keys {",
        ]
    );

    let clash = catalog(&[("en", "a:\n  save: \"Save\"\n  SAVE: \"SAVE\"\n")]).unwrap();
    let error = rust_keys(&clash.messages).unwrap_err();
    assert!(
        error.contains("a.SAVE")
            && error.contains("a.save")
            && error.contains("same Rust constant"),
        "{error}"
    );
}

#[test]
fn a_part_of_underscores_only_gets_a_module_of_its_own() {
    // `_` alone is not a Rust identifier, so `pub mod _` would stop the build.
    let en = concat!(
        "page:\n",
        "  _:\n",
        "    title: \"Title\"\n",
        "    _: \"Blank\"\n",
        "  __:\n",
        "    title: \"Other\"\n",
        "  _a:\n",
        "    title: \"A\"\n",
        "  k: \"Text\"\n",
        "  K:\n",
        "    title: \"Group\"\n",
    );
    let sources = [("en", en)];
    let source = rust_keys(&catalog(&sources).unwrap().messages).unwrap();
    for expected in [
        "    pub mod k_ {",
        "        pub const TITLE: crate::Key = crate::Key::new(\"page-_-title\", \"page._.title\", &[]);",
        "        pub const K_: crate::Key = crate::Key::new(\"page-_-_\", \"page._._\", &[]);",
        "    pub mod k__ {",
        "    pub mod _a {",
        // A text and a group of the same name: a constant and a module do not meet.
        "    pub const K: crate::Key = crate::Key::new(\"page-k\", \"page.k\", &[]);",
        "    pub mod k {",
    ] {
        assert!(source.contains(expected), "{expected}\nis not in\n{source}");
    }
    let modules: Vec<&str> = source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub mod "))
        .filter_map(|rest| rest.strip_suffix(" {"))
        .collect();
    assert_eq!(modules, ["page", "_a", "k", "k_", "k__"]);
    assert_eq!(
        shown(&sources, "en", || vec![
            text("page-_-title"),
            text("page-_-_")
        ]),
        ["Title", "Blank"]
    );

    // Two parts that would share a module stop the build with both keys.
    for (first, second) in [
        ("_", "k_"),
        ("\"1\"", "_1"),
        ("self", "self_"),
        ("type", "Type"),
    ] {
        let en = format!("a:\n  {first}:\n    x: \"X\"\n  {second}:\n    y: \"Y\"\n");
        let clash = catalog(&[("en", &en)]).unwrap();
        let error = rust_keys(&clash.messages).unwrap_err();
        let (first, second) = (first.trim_matches('"'), second.trim_matches('"'));
        assert!(
            error.contains(&format!("a.{first}.x"))
                && error.contains(&format!("a.{second}.y"))
                && error.contains("same Rust module"),
            "{error}"
        );
    }
    // The same part written the same way is one module.
    let same = catalog(&[("en", "a:\n  b:\n    x: \"X\"\n    y: \"Y\"\n")]).unwrap();
    assert!(rust_keys(&same.messages).is_ok());
}
