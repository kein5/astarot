//! The UI text of the CPUI ASTAROT app, in the language the user chose.
//!
//! `locales/en.yml` and `locales/ja.yml` are the source of truth for the text. `build.rs` turns
//! them into Fluent files, which cpui's translations ([`cpui::i18n`]) show, and into one constant
//! for each text ([`keys`]), so that a key that does not exist does not build. The files keep
//! the i18next form that the Tauri UI of 0.8.x read.
//!
//! ```
//! use astarot_i18n::{keys, tr};
//!
//! // At startup, with the value of the `UI_LANGUAGE` setting ("en" or "ja").
//! # let _turn = astarot_i18n::testing::use_language("en");
//! astarot_i18n::install("en");
//!
//! // In a view: the text is looked up when it is drawn, without an intermediate `String`.
//! let label = tr!(keys::config_page::side_menu_labels::DEVICE);
//! // With the variables of the text; a missing or misspelled one does not build.
//! let copy = tr!(keys::common::COPY_VERSION, version = "0.8.0");
//! assert!(copy.to_string().contains("0.8.0"));
//! # let _ = label;
//! ```
//!
//! A key written the i18next way maps to its constant part by part: `studio.minimize` is
//! `keys::studio::MINIMIZE`. The forms of a plural (`duration_seconds_one`,
//! `duration_seconds_other`) are one constant (`DURATION_SECONDS`) whose `count` chooses the form.
//!
//! The language is one for the whole process, as cpui's translations are. A test that depends on
//! it takes its turn with [`testing::use_language`].

pub mod errors;
#[cfg(feature = "cpui")]
pub mod testing;

#[cfg(feature = "cpui")]
use std::fmt;
#[cfg(feature = "cpui")]
use std::sync::Once;

#[cfg(feature = "cpui")]
use cpui::i18n::{Message, Translations};

/// The constants of the texts, generated from `locales/en.yml`: a module for each group of keys
/// and a constant for each text.
#[allow(
    rustdoc::broken_intra_doc_links,
    rustdoc::invalid_html_tags,
    rustdoc::bare_urls
)]
pub mod keys {
    include!(concat!(env!("OUT_DIR"), "/keys.rs"));
}

// `INDEX`: every key, sorted by its name. It stands outside `keys`, where every name belongs to
// the locale files.
include!(concat!(env!("OUT_DIR"), "/index.rs"));
// `REFERENCE_TEXTS`: the English text of every key, in the order of `INDEX`.
include!(concat!(env!("OUT_DIR"), "/reference_texts.rs"));
// `JAPANESE_TEXTS`: the Japanese text of every key, in the order of `INDEX`.
include!(concat!(env!("OUT_DIR"), "/japanese_texts.rs"));

#[cfg(feature = "cpui")]
const EN: &str = include_str!(concat!(env!("OUT_DIR"), "/en.ftl"));
#[cfg(feature = "cpui")]
const JA: &str = include_str!(concat!(env!("OUT_DIR"), "/ja.ftl"));

/// The languages of the UI: the values of the `UI_LANGUAGE` setting.
pub const LANGUAGES: [&str; 2] = ["en", "ja"];
/// The language shown for a setting that names no language of the UI, and the one a text missing
/// from another language is taken from (the `fallbackLng` of 0.8.x's Tauri UI).
pub const DEFAULT_LANGUAGE: &str = "en";

#[cfg(feature = "cpui")]
static INSTALLED: Once = Once::new();

/// The translations of every language, the default language first. [`install`] installs them;
/// a test checks them with [`Translations::check`].
#[cfg(feature = "cpui")]
pub fn translations() -> Translations {
    Translations::new().add("en", EN).add("ja", JA)
}

/// The language of the UI that `language` names, or the default language.
pub fn known_language(language: &str) -> &'static str {
    LANGUAGES
        .into_iter()
        .find(|known| *known == language)
        .unwrap_or(DEFAULT_LANGUAGE)
}

#[cfg(feature = "cpui")]
fn known(language: &str) -> &'static str {
    known_language(language)
}

/// Makes the translations the text of the process and shows `language` (the `UI_LANGUAGE`
/// setting), or the default language when it is not a language of the UI. Returns the language
/// now shown. cpui's own text, such as the buttons of its dialogs, follows.
///
/// Call it before the first window opens. cpui alone would choose the system's language.
#[cfg(feature = "cpui")]
pub fn install(language: &str) -> &'static str {
    set_language(language)
}

/// Shows `language` from now on, or the default language when it is not a language of the UI.
/// Returns the language now shown. Inside a view, use [`switch_language`], which also redraws.
#[cfg(feature = "cpui")]
pub fn set_language(language: &str) -> &'static str {
    INSTALLED.call_once(|| translations().install());
    let language = known(language);
    cpui::i18n::set_language(language);
    language
}

/// Shows `language` from now on and redraws every window with it, cpui's own text included.
/// Returns the language now shown.
#[cfg(feature = "cpui")]
pub fn switch_language(ui: &mut cpui::Ui<'_>, language: &str) -> &'static str {
    INSTALLED.call_once(|| translations().install());
    let language = known(language);
    ui.set_language(language);
    language
}

/// The language shown now, or the default language before [`install`].
#[cfg(feature = "cpui")]
pub fn language() -> &'static str {
    cpui::i18n::language().map_or(DEFAULT_LANGUAGE, |tag| known(&tag))
}

/// One text of the UI: a constant of [`keys`], or the key [`Key::find`] found by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    id: &'static str,
    name: &'static str,
    variables: &'static [&'static str],
}

impl Key {
    /// For the generated constants only.
    #[doc(hidden)]
    pub const fn new(
        id: &'static str,
        name: &'static str,
        variables: &'static [&'static str],
    ) -> Key {
        Key {
            id,
            name,
            variables,
        }
    }

    /// The key by the name the locale files and i18next know it by, such as
    /// `"backend_errors.ASR_ERROR"`; a plural by its base, without `_one` or `_other`. For a key
    /// put together at run time, such as an error code's. A fixed key is a constant of [`keys`].
    ///
    /// ```
    /// use astarot_i18n::{Key, keys};
    ///
    /// assert_eq!(Key::find("common.loading"), Some(keys::common::LOADING));
    /// assert_eq!(Key::find("common.no_such_text"), None);
    /// ```
    pub fn find(name: &str) -> Option<Key> {
        let index = INDEX.binary_search_by(|key| key.name.cmp(name)).ok()?;
        Some(INDEX[index])
    }

    /// Every text, sorted by its name.
    pub fn all() -> &'static [Key] {
        &INDEX
    }

    /// The id of the Fluent message: the name with `-` between its parts.
    pub const fn id(&self) -> &'static str {
        self.id
    }

    /// The name in the locale files: `studio.minimize`.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The variables the text takes, sorted. A plural takes `count`, which must be a number.
    pub const fn variables(&self) -> &'static [&'static str] {
        self.variables
    }

    /// The text, looked up in the current language when it is displayed. Add each of
    /// [`variables`](Key::variables) with [`Message::arg`]; [`tr!`] does both and checks the
    /// names when it builds.
    ///
    /// ```
    /// use astarot_i18n::Key;
    ///
    /// # let _turn = astarot_i18n::testing::use_language("en");
    /// astarot_i18n::install("en");
    /// let key = Key::find("common_error.unexpected_error").unwrap();
    /// let text = key.message().arg("code", "E42").to_string();
    /// assert!(text.contains("(E42)"));
    /// ```
    #[cfg(feature = "cpui")]
    pub fn message<'a>(&self) -> Message<'a> {
        Message::new(self.id)
    }

    /// The text in `language` (`"en"` or `"ja"`, falling back to English) without requiring `cpui`.
    pub fn text_for(&self, language: &str) -> &'static str {
        let Ok(index) = INDEX.binary_search_by(|key| key.name.cmp(self.name)) else {
            return "";
        };
        if known_language(language) == "ja" {
            JAPANESE_TEXTS[index]
        } else {
            REFERENCE_TEXTS[index]
        }
    }

    /// Formats the text in `language` by substituting `{{name}}` placeholders without requiring `cpui`.
    pub fn format_for(&self, language: &str, args: &[(&str, &str)]) -> String {
        let mut out = self.text_for(language).to_owned();
        for (name, value) in args {
            let placeholder = format!("{{{{{name}}}}}");
            out = out.replace(&placeholder, value);
        }
        out
    }

    /// The text in the default language (English), whatever language is shown, as the locale
    /// file writes it: with its `{{name}}` variables in place, and a plural by its `other` form.
    /// For comparing words, such as a search that also finds a setting by its English name; to
    /// show a text, use [`Key::message`] or [`tr!`].
    ///
    /// ```
    /// use astarot_i18n::keys;
    ///
    /// # let _turn = astarot_i18n::testing::use_language("ja");
    /// assert_eq!(keys::common::COPY_VERSION.reference_text(), "Copy version {{version}}");
    /// ```
    pub fn reference_text(&self) -> &'static str {
        INDEX
            .binary_search_by(|key| key.name.cmp(self.name))
            .map_or("", |index| REFERENCE_TEXTS[index])
    }

    /// Whether `names` are exactly the variables of the text, in any order.
    pub const fn takes_exactly(&self, names: &[&str]) -> bool {
        if names.len() != self.variables.len() {
            return false;
        }
        let mut index = 0;
        while index < self.variables.len() {
            let mut found = false;
            let mut other = 0;
            while other < names.len() {
                if same(self.variables[index], names[other]) {
                    found = true;
                }
                other += 1;
            }
            if !found {
                return false;
            }
            index += 1;
        }
        true
    }
}

/// The text in the current language, for a key without variables.
#[cfg(feature = "cpui")]
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message().fmt(f)
    }
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

/// What [`tr!`] checks when it builds.
#[doc(hidden)]
pub const fn check_arguments(key: &Key, names: &[&str]) {
    assert!(
        key.takes_exactly(names),
        "tr!: the arguments are not the variables of this text (Key::variables lists them)"
    );
}

/// The text of a constant of [`keys`], with its variables: `tr!(key, name = value, ...)`.
///
/// It returns cpui's [`Message`], which widgets display as it is and `to_string()` turns into a
/// `String`. The arguments must be exactly the variables of the text, or it does not build:
///
/// ```
/// use astarot_i18n::{keys, tr};
///
/// # let _turn = astarot_i18n::testing::use_language("en");
/// astarot_i18n::install("en");
/// assert_eq!(tr!(keys::common::LOADING).to_string(), "Loading…");
/// let version = String::from("0.8.0");
/// assert_eq!(tr!(keys::common::COPY_VERSION, version = &version).to_string(), "Copy version 0.8.0");
/// ```
///
/// ```compile_fail
/// use astarot_i18n::{keys, tr};
///
/// // `COPY_VERSION` takes `version`.
/// let _ = tr!(keys::common::COPY_VERSION, verison = "0.8.0");
/// ```
///
/// ```compile_fail
/// use astarot_i18n::{keys, tr};
///
/// let _ = tr!(keys::common::COPY_VERSION);
/// ```
///
/// The key must be a constant. For a key found at run time, use [`Key::message`].
#[cfg(feature = "cpui")]
#[macro_export]
macro_rules! tr {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        const { $crate::check_arguments(&$key, &[$(stringify!($name)),*]) };
        $crate::Key::message(&$key)$(.arg(stringify!($name), $value))*
    }};
}
