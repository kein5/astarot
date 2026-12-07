//! Turns the i18next locale files (`locales/*.yml`) into Fluent files and Rust key constants.
//!
//! `build.rs` runs it, and `tests/convert.rs` holds it to made-up locales. It reads the files the
//! way the Tauri UI's i18next and `tools/i18n_gate/locales.mjs` do:
//!
//! - a nested key `a.b.c` becomes the Fluent message `a-b-c` (a Fluent id has no `.`; cpui reads
//!   one as "message.attribute");
//! - `{{name}}` becomes `{ $name }`;
//! - the forms of a plural (`files_one`, `files_other`) become one message `files` that selects
//!   on `$count`. As in the gate, a group is a plural only when one of its forms uses `{{count}}`.
//!   A `files_zero` form is also the variant of the number 0: i18next shows it for the count 0 in
//!   every language, and the plural rules of English and Japanese never choose "zero".
//!
//! Anything it cannot turn into the same text stops the build with the key's name, so a locale
//! change never reaches the CPUI app as different words.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use yaml_rust2::{Yaml, YamlLoader};

/// The CLDR plural categories, in the order the variants are written.
const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// One locale file: its language and every text by its i18next key, in the file's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locale {
    pub language: String,
    pub entries: Vec<(String, String)>,
}

/// One Fluent message, as the reference language has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The i18next key callers name: `a.b.c`, and for a plural its base without `_one`.
    pub key: String,
    /// The Fluent id: `a-b-c`.
    pub id: String,
    /// The variables its text takes, sorted. A plural always takes `count`.
    pub variables: Vec<String>,
    /// The text in the reference language (a plural's `other` form), for the constants' docs.
    pub text: String,
}

/// What the locales turn into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    /// The messages of the reference language (the first locale), sorted by key.
    pub messages: Vec<Message>,
    /// `(language, Fluent file)` for each locale, in the order given.
    pub fluent: Vec<(String, String)>,
}

/// Reads one locale file into its flat list of texts.
pub fn read_locale(language: &str, source: &str) -> Result<Locale, String> {
    let file = format!("locales/{language}.yml");
    let documents = YamlLoader::load_from_str(source)
        .map_err(|error| format!("{file}: YAML error: {error}"))?;
    let [Yaml::Hash(tree)] = documents.as_slice() else {
        return Err(format!("{file}: the top level must be one mapping"));
    };
    let mut entries = Vec::new();
    flatten(&file, tree, "", &mut entries)?;
    // `a: { b: ... }` and `"a.b": ...` are one key here. i18next may show the nested text where
    // the last one written would win here, so the two UIs could differ.
    let mut seen = BTreeSet::new();
    for (key, _) in &entries {
        if !seen.insert(key.as_str()) {
            return Err(format!(
                "{file}: {key} is written twice (as nested keys and as a name with dots); \
                 keep one of them"
            ));
        }
    }
    Ok(Locale {
        language: language.to_owned(),
        entries,
    })
}

fn flatten(
    file: &str,
    tree: &yaml_rust2::yaml::Hash,
    prefix: &str,
    out: &mut Vec<(String, String)>,
) -> Result<(), String> {
    for (name, value) in tree {
        let Yaml::String(name) = name else {
            return Err(format!(
                "{file}: a key under \"{prefix}\" is not text: {name:?}"
            ));
        };
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        match value {
            Yaml::Hash(children) => flatten(file, children, &key, out)?,
            Yaml::String(text) => out.push((key, text.clone())),
            other => {
                return Err(format!(
                    "{file}: {key}: the value must be text, found {other:?}"
                ));
            }
        }
    }
    Ok(())
}

/// Turns the locales into Fluent files and the list of messages. The first locale is the
/// reference language: its keys decide which groups are plurals and what the constants are.
pub fn convert(locales: &[Locale]) -> Result<Catalog, String> {
    let Some(reference) = locales.first() else {
        return Err("no locales".to_owned());
    };
    let plurals = plural_bases(reference);
    let mut messages = Vec::new();
    let mut fluent = Vec::new();
    for (index, locale) in locales.iter().enumerate() {
        let (found, file) = fluent_file(locale, &plurals)?;
        if index == 0 {
            messages = found;
        }
        fluent.push((locale.language.clone(), file));
    }
    Ok(Catalog { messages, fluent })
}

/// Splits `files_one` into `("files", "one")`.
fn plural_form(key: &str) -> Option<(&str, &'static str)> {
    let (base, suffix) = key.rsplit_once('_')?;
    let category = CATEGORIES.iter().find(|category| **category == suffix)?;
    Some((base, category))
}

/// The bases of the plural groups: keys that end in a CLDR category, where a form of the group
/// uses `{{count}}` (`pluralGroups` in tools/i18n_gate/locales.mjs). A key such as `jump_other`
/// without one stays a message of its own.
fn plural_bases(locale: &Locale) -> BTreeSet<String> {
    let mut bases = BTreeSet::new();
    for (key, text) in &locale.entries {
        if let Some((base, _)) = plural_form(key)
            && variables_of(text).contains("count")
        {
            bases.insert(base.to_owned());
        }
    }
    bases
}

/// The names in the `{{name}}` interpolations of `text`, as far as they can be read.
fn variables_of(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for piece in pieces(text) {
        if let Piece::Interpolation(inner) = piece
            && let Ok(name) = variable("", inner)
        {
            names.insert(name.to_owned());
        }
    }
    names
}

enum Piece<'a> {
    Text(&'a str),
    /// What stands between `{{` and `}}`.
    Interpolation(&'a str),
}

/// Splits a text at its `{{...}}` interpolations. A `{{` that is never closed is text.
fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(length) = rest[start + 2..].find("}}") else {
            break;
        };
        if start > 0 {
            found.push(Piece::Text(&rest[..start]));
        }
        found.push(Piece::Interpolation(&rest[start + 2..start + 2 + length]));
        rest = &rest[start + 2 + length + 2..];
    }
    if !rest.is_empty() {
        found.push(Piece::Text(rest));
    }
    found
}

/// The variable an interpolation names. `{{- name}}` is i18next's unescaped form of the same
/// value. A format (`{{name, number}}`) or a path (`{{user.name}}`) has no Fluent form here.
fn variable<'a>(key: &str, inner: &'a str) -> Result<&'a str, String> {
    let trimmed = inner.trim();
    let name = trimmed.strip_prefix('-').unwrap_or(trimmed).trim();
    if name.contains(',') {
        return Err(format!(
            "{key}: {{{{{inner}}}}} has a format, which the Fluent conversion does not support"
        ));
    }
    if !is_fluent_identifier(name) {
        return Err(format!(
            "{key}: {{{{{inner}}}}} is not a variable name the Fluent conversion supports \
             (a letter, then letters, digits, _ or -)"
        ));
    }
    Ok(name)
}

fn is_fluent_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The Fluent id of an i18next key: its segments joined with `-`. No segment may hold a `-`, so
/// two keys never get the same id.
pub fn fluent_id(key: &str) -> Result<String, String> {
    let segments: Vec<&str> = key.split('.').collect();
    let plain = |segment: &&str| {
        !segment.is_empty()
            && segment
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if !segments.iter().all(plain) {
        return Err(format!(
            "{key}: every part of a key must be letters, digits and _ only, to become a Fluent id"
        ));
    }
    if !key.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Err(format!(
            "{key}: a key must start with a letter, to become a Fluent id"
        ));
    }
    Ok(segments.join("-"))
}

/// The Fluent pattern that shows `text`, and the variables it takes.
fn pattern(key: &str, text: &str) -> Result<(String, BTreeSet<String>), String> {
    if text.contains("$t(") {
        return Err(format!(
            "{key}: $t() nesting is not supported by the Fluent conversion"
        ));
    }
    if text.is_empty() {
        // The gate refuses an empty text; a message still needs a value to parse.
        return Ok(("{\"\"}".to_owned(), BTreeSet::new()));
    }
    let pieces = pieces(text);
    let last = pieces.len() - 1;
    let mut out = String::new();
    let mut variables = BTreeSet::new();
    for (index, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Interpolation(inner) => {
                let name = variable(key, inner)?;
                variables.insert(name.to_owned());
                let _ = write!(out, "{{ ${name} }}");
            }
            Piece::Text(literal) => {
                let count = literal.chars().count();
                for (at, c) in literal.chars().enumerate() {
                    // Fluent drops blanks around a pattern and reads `.`, `[` and `*` at the
                    // start of a line as syntax, so those are written as string literals.
                    let leading = index == 0 && at == 0 && (c.is_whitespace() || ".[*".contains(c));
                    let trailing = index == last && at + 1 == count && c.is_whitespace();
                    write_char(&mut out, c, leading || trailing);
                }
            }
        }
    }
    Ok((out, variables))
}

/// Writes one character of text. Braces are Fluent's placeables and a line break would end the
/// pattern, so those and the characters asked for (`quoted`) go in as string literals.
fn write_char(out: &mut String, c: char, quoted: bool) {
    match c {
        '{' | '}' => {
            let _ = write!(out, "{{\"{c}\"}}");
        }
        c if c.is_control() => {
            let _ = write!(out, "{{\"\\u{:04X}\"}}", u32::from(c));
        }
        c if quoted => {
            let _ = write!(out, "{{\"{c}\"}}");
        }
        c => out.push(c),
    }
}

/// One locale as a Fluent file, with its messages sorted by key.
fn fluent_file(
    locale: &Locale,
    plurals: &BTreeSet<String>,
) -> Result<(Vec<Message>, String), String> {
    let file = format!("locales/{}.yml", locale.language);
    // Key -> the text of a plain message, or the forms of a plural by category.
    let mut plain: BTreeMap<&str, &str> = BTreeMap::new();
    let mut groups: BTreeMap<&str, BTreeMap<&'static str, &str>> = BTreeMap::new();
    for (key, text) in &locale.entries {
        match plural_form(key) {
            Some((base, category)) if plurals.contains(base) => {
                groups.entry(base).or_default().insert(category, text);
            }
            _ => {
                plain.insert(key, text);
            }
        }
    }

    let mut messages = Vec::new();
    for (key, text) in &plain {
        if groups.contains_key(key) {
            return Err(format!(
                "{file}: {key} is both a text and the base of the plural {key}_other"
            ));
        }
        let (value, variables) = pattern(key, text).map_err(|error| format!("{file}: {error}"))?;
        messages.push((
            Message {
                key: (*key).to_owned(),
                id: fluent_id(key).map_err(|error| format!("{file}: {error}"))?,
                variables: variables.into_iter().collect(),
                text: (*text).to_owned(),
            },
            value,
        ));
    }
    for (base, forms) in &groups {
        let Some(other) = forms.get("other") else {
            return Err(format!(
                "{file}: the plural {base} has no {base}_other form"
            ));
        };
        let mut variables = BTreeSet::from(["count".to_owned()]);
        let mut value = "{ $count ->\n".to_owned();
        for category in CATEGORIES {
            let Some(text) = forms.get(category) else {
                continue;
            };
            let key = format!("{base}_{category}");
            let (form, own) = pattern(&key, text).map_err(|error| format!("{file}: {error}"))?;
            variables.extend(own);
            if category == "zero" {
                // Fluent tries the variants in order, so the number comes before the categories.
                let _ = writeln!(value, "    [0] {form}");
            }
            let mark = if category == "other" { "   *" } else { "    " };
            let _ = writeln!(value, "{mark}[{category}] {form}");
        }
        value.push('}');
        messages.push((
            Message {
                key: (*base).to_owned(),
                id: fluent_id(base).map_err(|error| format!("{file}: {error}"))?,
                variables: variables.into_iter().collect(),
                text: (*other).to_owned(),
            },
            value,
        ));
    }
    messages.sort_by(|a, b| a.0.key.cmp(&b.0.key));

    let mut ids: BTreeMap<&str, &str> = BTreeMap::new();
    let mut out = format!(
        "# Generated from {file} by native/i18n/build.rs. Do not edit: change the locale file.\n"
    );
    for (message, value) in &messages {
        if let Some(first) = ids.insert(&message.id, &message.key) {
            return Err(format!(
                "{file}: {first} and {} get the same Fluent id {}",
                message.key, message.id
            ));
        }
        let _ = writeln!(out, "{} = {value}", message.id);
    }
    Ok((
        messages.into_iter().map(|(message, _)| message).collect(),
        out,
    ))
}

/// Words that cannot name a Rust module as they are.
const KEYWORDS: [&str; 51] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

fn module_name(segment: &str) -> String {
    let name = segment.to_ascii_lowercase();
    if ["self", "super", "crate"].contains(&name.as_str()) {
        // These cannot be raw identifiers.
        format!("{name}_")
    } else if KEYWORDS.contains(&name.as_str()) {
        format!("r#{name}")
    } else if name.chars().all(|c| c == '_') {
        // `_` alone is not an identifier. As in `constant_name`, a letter goes in front.
        format!("k{name}")
    } else if name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{name}")
    } else {
        name
    }
}

fn constant_name(segment: &str) -> String {
    let name = segment.to_ascii_uppercase();
    if name.starts_with(|c: char| c.is_ascii_digit()) || name.chars().all(|c| c == '_') {
        format!("K{name}")
    } else {
        name
    }
}

#[derive(Default)]
struct Group<'a> {
    /// The part of the key the module is named after, and the first key that has it.
    source: Option<(&'a str, &'a str)>,
    groups: BTreeMap<String, Group<'a>>,
    /// Constant name -> its message.
    texts: BTreeMap<String, &'a Message>,
}

/// The Rust source of the key constants: a module for each group of keys (`keys::studio`) and a
/// constant for each message (`keys::studio::MINIMIZE`). Nothing else is in it, so no key can
/// meet a name the crate needs ([`rust_index`] is a file of its own for that reason).
pub fn rust_keys(messages: &[Message]) -> Result<String, String> {
    let mut root = Group::default();
    for message in messages {
        let mut segments: Vec<&str> = message.key.split('.').collect();
        let leaf = segments.pop().unwrap_or_default();
        let mut group = &mut root;
        for segment in segments {
            let name = module_name(segment);
            group = group.groups.entry(name.clone()).or_default();
            // Two parts may turn into one name (`Type` and `type`, `1` and `_1`). Their keys
            // would be mixed in one module, so that stops the build as two constants do.
            let (first, key) = *group.source.get_or_insert((segment, &message.key));
            if first != segment {
                return Err(format!(
                    "{key} and {} get the same Rust module {name}; rename one of them",
                    message.key
                ));
            }
        }
        if let Some(first) = group.texts.insert(constant_name(leaf), message) {
            return Err(format!(
                "{} and {} get the same Rust constant; rename one of them",
                first.key, message.key
            ));
        }
    }
    let mut out =
        "// Generated from locales/en.yml by native/i18n/build.rs. Do not edit.\n".to_owned();
    write_group(&mut out, &root, 0);
    Ok(out)
}

/// The Rust source of `INDEX`: every key, sorted by its i18next key for the lookup by name. The
/// crate includes it outside the module of the constants, where a key named `index` or `all`
/// cannot redefine it.
pub fn rust_index(messages: &[Message]) -> String {
    let mut sorted: Vec<&Message> = messages.iter().collect();
    sorted.sort_by(|a, b| a.key.as_bytes().cmp(b.key.as_bytes()));
    let mut out =
        "// Generated from locales/en.yml by native/i18n/build.rs. Do not edit.\n".to_owned();
    let _ = writeln!(out, "static INDEX: [crate::Key; {}] = [", sorted.len());
    for message in sorted {
        let _ = writeln!(out, "    {},", constructor(message));
    }
    out.push_str("];\n");
    out
}

/// The Rust source of `REFERENCE_TEXTS`: the text every key has in the reference language, as the
/// locale file writes it (with its `{{name}}` variables, a plural by its `other` form), in the
/// order of [`rust_index`]. A search over the settings also finds a setting by these words
/// while another language is shown.
pub fn rust_reference_texts(messages: &[Message]) -> String {
    let mut sorted: Vec<&Message> = messages.iter().collect();
    sorted.sort_by(|a, b| a.key.as_bytes().cmp(b.key.as_bytes()));
    let mut out =
        "// Generated from locales/en.yml by native/i18n/build.rs. Do not edit.\n".to_owned();
    let _ = writeln!(out, "static REFERENCE_TEXTS: [&str; {}] = [", sorted.len());
    for message in sorted {
        let _ = writeln!(out, "    {:?},", message.text);
    }
    out.push_str("];\n");
    out
}

fn constructor(message: &Message) -> String {
    format!(
        "crate::Key::new({:?}, {:?}, &{:?})",
        message.id, message.key, message.variables
    )
}

fn write_group(out: &mut String, group: &Group<'_>, depth: usize) {
    let indent = "    ".repeat(depth);
    for (name, message) in &group.texts {
        let doc = format!("`{}`: {}", message.key, message.text);
        let _ = writeln!(out, "{indent}#[doc = {doc:?}]");
        let _ = writeln!(
            out,
            "{indent}pub const {name}: crate::Key = {};",
            constructor(message)
        );
    }
    for (name, child) in &group.groups {
        let _ = writeln!(out, "{indent}pub mod {name} {{");
        write_group(out, child, depth + 1);
        let _ = writeln!(out, "{indent}}}");
    }
}
