//! For tests that depend on the language.
//!
//! The language is one for the whole process, and `cargo test` runs the tests of a binary on
//! several threads. A test that sets the language, or that compares text in one, takes its turn:
//!
//! ```
//! use astarot_i18n::{keys, testing, tr};
//!
//! let _language = testing::use_language("ja");
//! assert_eq!(tr!(keys::studio::MINIMIZE).to_string(), "ウィンドウを最小化");
//! ```

use std::sync::{Mutex, MutexGuard, PoisonError};

static TURN: Mutex<()> = Mutex::new(());

/// The turn of one test: the language stays as [`use_language`] set it until this is dropped.
#[must_use = "the language is kept only while the guard lives"]
pub struct LanguageGuard {
    _turn: MutexGuard<'static, ()>,
}

/// Waits for the other tests that hold a [`LanguageGuard`], installs the translations and shows
/// `language`. Dropping the guard goes back to the default language.
pub fn use_language(language: &str) -> LanguageGuard {
    // A test that failed while it held the turn leaves nothing half-done behind.
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    crate::set_language(language);
    LanguageGuard { _turn: turn }
}

impl Drop for LanguageGuard {
    fn drop(&mut self) {
        crate::set_language(crate::DEFAULT_LANGUAGE);
    }
}
