//! The "About ASTAROT" page of the settings: what the app is, where it comes from, and the
//! notices it owes.
//!
//! The content is the shipping app's (`AboutVrct.tsx`), in its order: the app's name and
//! version, what it is, that it is an independent fork, the project's links, the original VRCT
//! and its links, the VOICEVOX credits, and VRChat's disclaimer. The pictures of the shipping
//! page are left out; the names stand in their place.
//!
//! - Nothing on the page is a setting, and the diagnostic summary stays local.
//! - A link opens in the browser, through the list of addresses the app may open. A link that
//!   could not be opened shows its address to copy.
//! - VRChat's disclaimer is shown in the language of the screen, with its English original
//!   under a fold where the two differ: the English text is the one VRChat asks for.

use astarot_i18n::keys::config_page::{about_vrct as text, common as common_text};
use astarot_i18n::keys::cpui::settings::about as own_text;
use astarot_i18n::{Key, tr};
use astarot_platform::{DialogService, UrlOpener};
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, fold};

use crate::settings_frame::{PageUi, sections};

mod diagnostics;

/// What the app is, in the words under its name. Never translated: it spells the name out.
// i18n-exempt: the app's name spelled out
pub const SUBTITLE: &str = "Speech, Translation, Accessibility, Revoicing & OCR Toolkit";
pub const REPOSITORY_URL: &str = "https://github.com/kein5/astarot";
pub const RELEASES_URL: &str = "https://github.com/kein5/astarot/releases";
pub const ISSUES_URL: &str = "https://github.com/kein5/astarot/issues";
pub const DISCORD_URL: &str = "https://discord.gg/2kd3MSTnbE";
pub const LICENSES_URL: &str = "https://github.com/kein5/astarot/blob/main/NOTICE.md";
pub const UPSTREAM_REPOSITORY_URL: &str = "https://github.com/misyaguziya/VRCT";
const UPSTREAM_DOCUMENTS_URL: &str = "https://misyaguziya.github.io/VRCT-Docs/";
const UPSTREAM_DOCUMENTS_URL_JA: &str = "https://misyaguziya.github.io/VRCT-Docs/ja";

/// The project's links, in the page's order.
pub const LINKS: [(Key, &str); 5] = [
    (text::links::REPOSITORY, REPOSITORY_URL),
    (text::links::RELEASES, RELEASES_URL),
    (text::links::ISSUES, ISSUES_URL),
    (text::links::DISCORD, DISCORD_URL),
    (text::links::LICENSES, LICENSES_URL),
];

/// The original VRCT's documentation, in the language of the screen where it has one.
pub fn upstream_documents_url(language: &str) -> &'static str {
    if language == "ja" { UPSTREAM_DOCUMENTS_URL_JA } else { UPSTREAM_DOCUMENTS_URL }
}

/// The page's own state: whether the fold of the disclaimer is open, and a link that failed.
#[derive(Debug, Default)]
pub struct AboutPage {
    diagnostics: diagnostics::Diagnostics,
    original_open: bool,
    credits_open: bool,
    /// The link pressed last, whether it could not be opened, and whether its address was
    /// copied: its address is shown under it, to copy, as the browser may not open.
    last_link: Option<LastLink>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LastLink {
    url: &'static str,
    failed: bool,
    copied: bool,
}

impl AboutPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draws the page.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, version: &str, urls: &dyn UrlOpener, dialogs: &dyn DialogService) {
        let small = theme.typography.description;
        let quiet = theme.palette.description_text;
        let language = astarot_i18n::language();
        let mut opened: Option<&'static str> = None;
        let mut copy: Option<&'static str> = None;
        let last = self.last_link.clone();
        // Links side by side, each with its whole name: what does not fit goes on to the next
        // line. Under them stands the address of the one pressed last with a button that copies
        // it: the browser may not open, and a failure is said there.
        let mut links = |ui: &mut Ui<'_>, page: &mut PageUi<'_>, links: &[(String, &'static str)]| {
            segal_cpui::view!(ui, theme, {
                <row class="w-full flex-wrap gap-sm">
                    {
                        for (name, url) in links {
                            let short = match *url {
                                UPSTREAM_REPOSITORY_URL => text::UPSTREAM_CODE.to_string(),
                                UPSTREAM_DOCUMENTS_URL | UPSTREAM_DOCUMENTS_URL_JA => text::UPSTREAM_GUIDE.to_string(),
                                _ => name.clone(),
                            };
                            let button = ui.button(short).aria_label(name).small();
                            let button = if matches!(*url, ISSUES_URL | LICENSES_URL) { button.outline() } else { button.ghost() }.response();
                            page.tab_stop(&button);
                            if button.clicked() {
                                opened = Some(url);
                            }
                        }
                    }
                </row>
            });
            if let Some(last) = last.as_ref().filter(|last| links.iter().any(|(_, url)| *url == last.url)) {
                let url = last.url;
                if last.failed {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Failed} message={&tr!(astarot_i18n::keys::model_downloads::LINK_ERROR).to_string()} />
                    });
                }
                segal_cpui::view!(ui, theme, {
                    <row class="w-full flex-wrap gap-sm items-center">
                        {
                            // i18n-exempt: a URL to copy
                            ui.text(url).mono().text_size(small).selectable();
                            let button = ui.button(tr!(own_text::COPY_LINK)).small().outline().response();
                            page.tab_stop(&button);
                            if button.clicked() {
                                copy = Some(url);
                            }
                        }
                    </row>
                });
                if last.copied {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Info} message={&tr!(own_text::COPIED).to_string()} />
                    });
                }
            }
        };

        page.section(ui, sections::ABOUT, |ui, page| {
            // i18n-exempt: the app's name
            segal_cpui::view!(ui, theme, {
                <setting_group title={"ASTAROT"}>
                    <col class="w-full gap-sm">
                        {
                            if !version.is_empty() {
                                segal_cpui::view!(ui, theme, {
                                    <text class="font-semibold">{tr!(common_text::VERSION, version = version)}</text>
                                });
                            }
                            ui.text(SUBTITLE).text_size(small).text_color(quiet);
                            segal_cpui::view!(ui, theme, {
                                <text>{tr!(text::SUMMARY)}</text>
                            });
                            ui.text(tr!(text::FORK_NOTICE)).text_size(small);
                            links(ui, page, &LINKS.map(|(name, url)| (name.to_string(), url)));
                        }
                    </col>
                </setting_group>
            });

            self.diagnostics.show(ui, theme, page, version, dialogs);

            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::ORIGINAL_HEADING).to_string()}>
                    {
                        let wide = ui.available_width() >= 500. * theme.ui_scaling_percent as f32 / 100.;
                        let row = if wide { ui.row().items_center() } else { ui.column() };
                        row.w_fill().gap(theme.spacing.small).children(|ui| {
                            ui.text(tr!(text::ORIGINAL_DESC)).w_fill().text_size(small);
                            let area = ui.column();
                            let area = if wide { area.w(220. * theme.ui_scaling_percent as f32 / 100.) } else { area.w_fill() };
                            area.children(|ui| {
                                links(ui, page, &[
                                    (text::image_links::PROJECT_LINK_DOCUMENTS.to_string(), upstream_documents_url(language)),
                                    (text::image_links::PROJECT_LINK_VRCT_GITHUB.to_string(), UPSTREAM_REPOSITORY_URL),
                                ]);
                            });
                        });
                    }
                </setting_group>
            });

            segal_cpui::view!(ui, theme, {
                <setting_group title={&tr!(text::VOICEVOX_HEADING).to_string()}>
                    {
                        ui.text(text::VOICEVOX.to_string()).w_fill().text_size(small);
                        let credits = text::VOICE_CREDITS.to_string();
                        let count = credits.lines().count();
                        let summary = tr!(text::CREDITS_SUMMARY, count = count).to_string();
                        fold(ui, theme, &summary, &mut self.credits_open, |ui| {
                            ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                                for name in credits.lines() {
                                    ui.text(name).text_size(small);
                                }
                            });
                        });
                    }
                </setting_group>
            });

            // VRChat's disclaimer: in the language of the screen, and its English original
            // under a fold where the two differ.
            let shown = text::VRCHAT_DISCLAIMER.to_string();
            let original = text::VRCHAT_DISCLAIMER.reference_text();
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        ui.text(&shown).text_size(small).text_color(quiet);
                        if shown != original {
                            let title = tr!(text::VRCHAT_DISCLAIMER_ORIGINAL).to_string();
                            fold(ui, theme, &title, &mut self.original_open, |ui| {
                                ui.text(original).text_size(small).text_color(quiet);
                            });
                        }
                    }
                </col>
            });
        });

        if let Some(url) = opened {
            self.last_link = Some(LastLink { url, failed: urls.open(url).is_err(), copied: false });
            ui.request_repaint();
        }
        if let Some(url) = copy {
            ui.copy_text(url);
            if let Some(last) = self.last_link.as_mut() {
                last.copied = true;
            }
            ui.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_original_vrcts_documentation_is_in_the_language_shown_where_it_has_one() {
        assert_eq!(upstream_documents_url("ja"), "https://misyaguziya.github.io/VRCT-Docs/ja");
        assert_eq!(upstream_documents_url("en"), "https://misyaguziya.github.io/VRCT-Docs/");
        assert_eq!(upstream_documents_url("fr"), "https://misyaguziya.github.io/VRCT-Docs/");
    }

    #[test]
    fn every_link_of_the_page_is_one_the_app_may_open() {
        let scope = astarot_platform::UrlScope::app();
        let links = LINKS.iter().map(|(_, url)| *url).chain([UPSTREAM_REPOSITORY_URL, UPSTREAM_DOCUMENTS_URL, UPSTREAM_DOCUMENTS_URL_JA]);
        for url in links {
            assert!(scope.allows(url), "{url}");
        }
    }
}
