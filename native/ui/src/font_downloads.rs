//! The Appearance page shares the model review's opt-in controls and download manager.
use astarot_i18n::{keys::{cpui::settings::fonts as text, model_downloads as actions}, tr};
use astarot_ops::downloads::{Downloads, fonts::{self, FONTS}};
use astarot_platform::UrlOpener;
use cpui::{FontSet, FontSpec, Ui};
use std::sync::{Arc, OnceLock};
use segal_cpui::{FontConfig, FontStrategy, SegalTheme};
use std::path::Path;
use crate::{fetch_flow::{review_buttons, review_in}, model_downloads::file_size};

pub const DIALOG: &str = "optional-ui-font";

/// Match the actual family or an installed alias, never an arbitrary fontconfig
/// substitute or a file whose name happens to start with the same letters.
fn recommended(tag: &str) -> &'static [&'static str] {
    match tag {
        "en" => &["Inter", "Inter Variable"],
        "ko" => &["Pretendard", "Pretendard Variable"],
        "ja" => &["Noto Sans JP", "Noto Sans CJK JP"],
        "zh-cn" => &["Noto Sans SC", "Noto Sans CJK SC"],
        "zh-tw" => &["Noto Sans TC", "Noto Sans CJK TC"],
        _ => &[],
    }
}

pub fn installed(tag: &str) -> Option<&'static str> {
    static CACHE: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();
    let families = CACHE.get_or_init(|| {
        let system = cpui_render::installed_fonts();
        FONTS.iter().filter_map(|font| {
            let name = recommended(font.tag).iter().copied().find(|name| {
                system.iter().any(|family| family.name.eq_ignore_ascii_case(name)
                    || family.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(name)))
                    && FontSpec::Name((*name).into()).check().is_ok()
            })?;
            Some((font.tag, name))
        }).collect()
    });
    families.iter().find_map(|&(language, name)| (language == tag).then_some(name))
}

/// An empty UI list asks CPUI for the native sans-serif chain. The explicit
/// family and file override remain ahead of automatic choices.
pub fn font_set(config: &FontConfig) -> FontSet {
    with_system_family(config, installed(&config.cjk_language))
}

fn with_system_family(config: &FontConfig, system: Option<&str>) -> FontSet {
    let mut set = config.to_cpui_font_set();
    let explicit = usize::from(config.user_family.is_some());
    set.ui.truncate(explicit + usize::from(!matches!(config.strategy, FontStrategy::OsJapanese)));
    if matches!(config.strategy, FontStrategy::OsJapanese) && let Some(name) = system {
        let spec = FontSpec::Name(name.into());
        if !set.ui.contains(&spec) { set.ui.push(spec); }
    }
    set
}

pub fn configure(mut config: FontConfig, language: &str) -> FontConfig {
    config.cjk_language = fonts::for_language(language).map_or(language, |font| font.tag).into();
    config
}

pub fn strategy(data: &Path, language: &str, override_path: Option<&str>) -> FontStrategy {
    let file = override_path.map(str::trim).filter(|s| !s.is_empty()).map(Into::into)
        .or_else(|| {
            let font = fonts::for_language(language)?;
            if installed(font.tag).is_some() { return None; }
            font.verified_path(data)
        });
    file.map_or(FontStrategy::OsJapanese, |path| FontStrategy::FontFile { path, fallback_os: true })
}

struct Review {
    selected: String,
    agreed: bool,
    expanded: bool,
    version: &'static str,
    failed: bool,
    link_error: bool,
}

pub(crate) struct FontDownloads {
    downloads: Arc<Downloads>,
    review: Option<Review>,
    active: Option<String>,
    offered: Vec<usize>,
}

// Linux captions probe fixed paths and can miss a family installed for one user.
fn offer_download(tag: &str) -> bool {
    (cfg!(target_os = "linux") && tag == "ja") || installed(tag).is_none()
}

impl FontDownloads {
    pub fn new(data: &Path) -> Self {
        let offered = FONTS.iter().enumerate().filter_map(|(i, font)| offer_download(font.tag).then_some(i)).collect();
        Self { downloads: Arc::new(fonts::manager(data).expect("reviewed UI font catalog")), review: None, active: None, offered }
    }

    pub fn connect(&mut self, core: &astarot_core::controller::Core) {
        self.downloads = core.share_font_downloads(Arc::clone(&self.downloads));
    }

    pub fn busy(&self) -> bool {
        self.downloads.idle() != Some(true)
    }

    pub fn button(&mut self, ui: &mut Ui<'_>, language: &str) {
        if let Some(name) = fonts::for_language(language).and_then(|font| installed(font.tag)) {
            ui.text(tr!(text::INSTALLED, family = name)).w_fill();
        }
        let Some(&first) = self.offered.first() else { return };
        if ui.button(tr!(text::DOWNLOAD)).outline().response().clicked() {
            let default = fonts::for_language(language).filter(|font| offer_download(font.tag)).unwrap_or(&FONTS[first]);
            self.review = Some(Review {
                selected: self.active.clone().unwrap_or_else(|| default.entry().id),
                agreed: false, expanded: false, version: self.downloads.catalog_version(), failed: false, link_error: false,
            });
            ui.open_dialog(DIALOG);
        }
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, urls: &dyn UrlOpener) {
        let Some(mut review) = review_in(ui, DIALOG, &mut self.review) else { return };
        let state = serde_json::to_value(self.downloads.state()).expect("download state");
        let busy = self.busy();
        let languages = [text::LATIN, text::KOREAN, text::JAPANESE, text::SIMPLIFIED, text::TRADITIONAL];
        let entries = self.downloads.entries();
        let options: Vec<_> = self.offered.iter().map(|&i| {
            let (entry, language) = (&entries[i], languages[i]);
            (entry.id.clone(), format!("{} · {} · {}", language, entry.name, file_size(entry.total_bytes())))
        }).collect();
        let mut close = false;
        segal_cpui::dialog(ui, theme, DIALOG, &text::DOWNLOAD.to_string(), |ui| {
            ui.column().w_fill().gap(theme.spacing.medium).children(|ui| {
                if ui.select(&mut review.selected, &options).aria_label(tr!(text::DOWNLOAD)).w_fill().disabled(busy).response().changed() {
                    review.agreed = false;
                    review.expanded = false;
                    review.failed = false;
                    review.link_error = false;
                }
                let Some(entry) = entries.iter().find(|item| item.id == review.selected) else { return };
                let job = &state["jobs"][&entry.id];
                ui.row().w_fill().gap(theme.spacing.small).children(|ui| {
                    if ui.button(entry.license.as_str()).icon_end(cpui::IconName::ExternalLink).ghost().response().clicked() {
                        review.link_error = urls.open(&entry.licenses[0]).is_err();
                    }
                    let label = if review.expanded { text::HIDE_DETAILS } else { text::DETAILS };
                    if ui.button(label.to_string()).outline().response().clicked() {
                        review.expanded = !review.expanded;
                    }
                });
                if review.expanded {
                    ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                        ui.text(&entry.notice).w_fill().text_size(theme.typography.description);
                        ui.text(tr!(text::DESTINATION)).w_fill().text_size(theme.typography.description);
                        if ui.button(tr!(text::SOURCE, repo = &entry.repo)).icon_end(cpui::IconName::ExternalLink).ghost().response().clicked() {
                            let url = format!("https://github.com/{}/tree/{}", entry.repo, entry.revision);
                            review.link_error = urls.open(&url).is_err();
                        }
                    });
                }
                if review.link_error {
                    ui.text(tr!(text::LINK_FAILED)).w_fill();
                }
                if busy {
                    ui.request_repaint_after(crate::fetch_flow::POLL_EVERY);
                    let received = file_size(job["received_bytes"].as_u64().unwrap_or(0));
                    ui.text(tr!(text::PROGRESS, received = received)).w_fill();
                    if ui.button(tr!(actions::CANCEL)).outline().response().clicked()
                        && let Some(id) = job["job_id"].as_str() {
                        review.failed = self.downloads.cancel(&entry.id, id).is_err();
                    }
                    return;
                }
                if review.failed || job["phase"] == "failed" {
                    ui.text(tr!(text::FAILED)).w_fill();
                } else if state["downloaded"].get(&entry.id).is_some() {
                    ui.text(tr!(text::PRESENT)).w_fill();
                }
                crate::first_run::wrapped_checkbox(ui, theme, &mut review.agreed, &text::CONSENT.to_string(), false);
                let (back, start) = review_buttons(ui, theme.spacing.small, &actions::BACK.to_string(), &actions::START.to_string(), review.agreed, busy);
                close = back;
                if start {
                    review.failed = self.downloads.start(&serde_json::json!({
                        "id": entry.id, "consent": review.agreed, "catalog_version": review.version
                    })).is_err();
                    review.agreed = false;
                    self.active = Some(entry.id.clone());
                    ui.request_repaint();
                }
            });
        });
        if close {
            ui.close_dialog(DIALOG);
        } else {
            self.review = Some(review);
        }
    }
}
