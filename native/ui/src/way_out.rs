//! What is wrong, in one line, and under it the link to the place where it is put right.
//!
//! The sentences of a refusal say what is wrong first and then what to do. Where a link leads to
//! the place, the second part repeats the link: it stands in the hint of the link instead.

use astarot_i18n::{keys::main_page::feature_settings, tr};
use cpui::{Response, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, text_link};

use crate::settings_frame::PageId;

/// What the link to a page of the settings says.
pub(crate) fn open_page(page: PageId) -> String {
    tr!(feature_settings::OPEN_PAGE, page = page.label().to_string()).to_string()
}

/// The first sentence of `words`: what is wrong.
pub(crate) fn cause(words: &str) -> &str {
    let full_stop = |(at, mark): (usize, char)| {
        let end = at + mark.len_utf8();
        let rest = &words[end..];
        match mark {
            '。' => Some(end),
            // A period in a name or a number has no space or newline after it.
            '.' if rest.starts_with([' ', '\n']) && !rest.trim_start().starts_with(char::is_lowercase) => Some(end),
            _ => None,
        }
    };
    &words[..words.char_indices().find_map(full_stop).unwrap_or(words.len())]
}

/// Says what is wrong and draws the link `to` the place that helps, which is answered.
pub(crate) fn told_with_link(ui: &mut Ui<'_>, theme: &SegalTheme, tone: ReadoutTone, words: &str, to: &str) -> Response {
    let first = cause(words);
    let mut link = None;
    // The key keeps this column out of the count of those beside it, so the controls under it stay
    // the same ones when it comes or goes (`status_readout`).
    ui.key(("told", to), |ui| {
        segal_cpui::view!(ui, theme, {
            <col class="w-full items-start">
                {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={tone} message={first} />
                    });
                    link = Some(text_link(ui, theme, to, (first.len() < words.len()).then_some(words)));
                }
            </col>
        });
    });
    link.expect("the column's children run once")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_sentence_says_what_is_wrong() {
        for (words, first) in [
            ("モデルがありません。設定で選んでください。", "モデルがありません。"),
            ("モデルがありません", "モデルがありません"),
            ("No model is set. Choose one in Settings.", "No model is set."),
            ("speech.cpp 0.16.0 did not start. Try again.", "speech.cpp 0.16.0 did not start."),
            ("Use would come to 5.5 GiB, over 5.0 GiB. Turn off Safe mode.", "Use would come to 5.5 GiB, over 5.0 GiB."),
            ("", ""),
        ] {
            assert_eq!(cause(words), first);
        }
    }

    /// Every reason a switch is blocked for says what is wrong before what to do.
    #[test]
    fn the_reasons_under_a_switch_start_with_what_is_wrong() {
        for language in ["ja", "en"] {
            let _language = astarot_i18n::testing::use_language(language);
            for reason in ["translation_model", "asr_engine", "asr_models", "asr_model_invalid", "ocr_models", "tts_source", "tts_output_device", "tts_model", "rvc_model", "rvc_route", "resource_budget"] {
                let words = astarot_i18n::Key::find(&format!("main_page.switch_blocked.{reason}")).expect(reason).to_string();
                let first = cause(&words);
                assert!(first.len() < words.len(), "{language} {reason}: {words}");
                assert!(!first.contains("設定の「") && !first.contains("Settings →"), "{language} {reason}: {first}");
            }
        }
    }
}
