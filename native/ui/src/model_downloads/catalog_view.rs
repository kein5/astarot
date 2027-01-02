//! Redesigned Model Catalog view: family grouping, NFKC search, 2-layer tag filters,
//! uniform 136px 4-slot cards with floating popovers, comparison list mode, and infinite scroll.

use std::collections::{BTreeSet, HashMap};

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::{model_catalog as cat, model_downloads as dl, recommended};
use astarot_i18n::{Key, tr};
use cpui::accesskit::Role;
use cpui::{
    Align, Color, FontWeight, IconName, Key as CpuiKey, KeyCode, Rect, Scrollbar, Shortcut, Side,
    Sizing, Ui,
};
use segal_cpui::{SegalTheme, tint_over};
use unicode_normalization::UnicodeNormalization;

use super::recommendations::{Pick, Picks};
use super::{
    CatalogModel, CoreLink, Job, ModelDownloads, ModelStatus, RowAction, error_words, file_size,
    size_of, warning_words,
};
use crate::model_hardware::Warning;

/// Card height at 100% UI scale (4 slots: 20 + 36 + 26 + padding + 28 bottom band).
pub(crate) const CARD_HEIGHT: f32 = 136.0;
const CARD_GAP: f32 = 10.0;
const SLOT1_HEIGHT: f32 = 20.0;
const SLOT2_HEIGHT: f32 = 36.0;
const SLOT3_HEIGHT: f32 = 26.0;
const SLOT4_HEIGHT: f32 = 28.0;
const GRID_INITIAL_COUNT: usize = 16;
const LIST_INITIAL_COUNT: usize = 20;
const CHUNK_INCREMENT: usize = 16;
const SCROLL_TRIGGER_PX: f32 = 240.0;
const LIGHTWEIGHT_BYTES: u64 = 1024 * 1024 * 1024;

/// Layer-1 category filter tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Hash)]
pub enum CatalogCategory {
    #[default]
    All,
    Asr,
    JapaneseTts,
    MultilingualTts,
    Rvc,
    Translation,
    Voicevox,
    Other,
}

impl CatalogCategory {
    pub const ALL: [Self; 8] = [
        Self::All,
        Self::Asr,
        Self::JapaneseTts,
        Self::MultilingualTts,
        Self::Rvc,
        Self::Translation,
        Self::Voicevox,
        Self::Other,
    ];

    pub fn from_target(target: &str) -> Self {
        match target {
            "asr" => Self::Asr,
            "japanese" => Self::JapaneseTts,
            "multilingual" => Self::MultilingualTts,
            "rvc" => Self::Rvc,
            "translation" => Self::Translation,
            "voicevox" => Self::Voicevox,
            _ => Self::Other,
        }
    }

    pub fn label_key(self) -> Key {
        use cat::category;
        match self {
            Self::All => category::ALL,
            Self::Asr => category::ASR,
            Self::JapaneseTts => category::JAPANESE,
            Self::MultilingualTts => category::MULTILINGUAL,
            Self::Rvc => category::RVC,
            Self::Translation => category::TRANSLATION,
            Self::Voicevox => category::VOICEVOX,
            Self::Other => category::OTHER,
        }
    }

    pub fn dot_color(self, theme: &SegalTheme) -> Color {
        let p = theme.palette;
        match self {
            Self::Asr => p.speaker_a,
            Self::JapaneseTts => p.primary,
            Self::MultilingualTts => p.speaker_b,
            Self::Rvc => p.speaker_c,
            Self::Translation => p.state_active,
            Self::Voicevox => p.speaker_d,
            Self::Other | Self::All => p.secondary_text,
        }
    }
}

/// Layer-2 attribute & status filter tags (AND-combined).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CatalogTag {
    Recommended,
    Downloaded,
    InUse,
    NotDownloaded,
    CommercialOk,
    Restricted,
    FitsPc,
    Lightweight,
    AutoLanguage,
    JapaneseOnly,
}

impl CatalogTag {
    pub const QUICK: [Self; 3] = [Self::Recommended, Self::Downloaded, Self::CommercialOk];
    pub const STATUS_GROUP: [Self; 4] = [
        Self::Recommended,
        Self::Downloaded,
        Self::InUse,
        Self::NotDownloaded,
    ];
    pub const LICENSE_GROUP: [Self; 2] = [Self::CommercialOk, Self::Restricted];
    pub const HARDWARE_GROUP: [Self; 4] = [
        Self::FitsPc,
        Self::Lightweight,
        Self::AutoLanguage,
        Self::JapaneseOnly,
    ];

    pub fn short_label(self) -> Key {
        use cat::tags;
        match self {
            Self::Recommended => tags::RECOMMENDED,
            Self::Downloaded => tags::DOWNLOADED,
            Self::InUse => tags::IN_USE,
            Self::NotDownloaded => tags::NOT_DOWNLOADED,
            Self::CommercialOk => tags::COMMERCIAL_OK,
            Self::Restricted => tags::RESTRICTED,
            Self::FitsPc => tags::FITS_PC,
            Self::Lightweight => tags::LIGHTWEIGHT,
            Self::AutoLanguage => tags::AUTO_LANGUAGE,
            Self::JapaneseOnly => tags::JAPANESE_ONLY,
        }
    }

    pub fn popover_label(self) -> Key {
        match self {
            Self::CommercialOk => cat::tags::COMMERCIAL_OK_LONG,
            _ => self.short_label(),
        }
    }
}

/// Persistent UI filter, search, infinite-scroll, and list-expansion state for the full catalog.
#[derive(Debug)]
pub(crate) struct CatalogViewState {
    pub query: String,
    pub category: CatalogCategory,
    pub tags: BTreeSet<CatalogTag>,
    pub loaded_count: usize,
    pub reset_scroll: bool,
    pub focus_search: bool,
    pub popover_open: bool,
    pub active_card_visible: bool,
    pub expanded_list_rows: BTreeSet<String>,
    last_list_mode: Option<bool>,
    last_filtered_len: usize,
    laid_out_shown: usize,
}

impl Default for CatalogViewState {
    fn default() -> Self {
        Self {
            query: String::new(),
            category: CatalogCategory::All,
            tags: BTreeSet::new(),
            loaded_count: 0,
            reset_scroll: false,
            focus_search: false,
            popover_open: false,
            active_card_visible: true,
            expanded_list_rows: BTreeSet::new(),
            last_list_mode: None,
            last_filtered_len: 0,
            laid_out_shown: 0,
        }
    }
}

impl CatalogViewState {
    pub fn has_query(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub fn clear_query(&mut self) {
        self.query.clear();
        self.reset_pagination();
    }

    pub fn clear_all_filters(&mut self) {
        self.query.clear();
        self.category = CatalogCategory::All;
        self.tags.clear();
        self.reset_pagination();
    }

    pub fn reset_pagination(&mut self) {
        self.loaded_count = 0;
        self.laid_out_shown = 0;
        self.reset_scroll = true;
    }

    pub fn active_filter_count(&self) -> usize {
        self.tags.len() + usize::from(self.category != CatalogCategory::All)
    }

    fn ensure_loaded(&mut self, is_list: bool) -> usize {
        let initial = if is_list {
            LIST_INITIAL_COUNT
        } else {
            GRID_INITIAL_COUNT
        };
        if self.last_list_mode.replace(is_list) != Some(is_list) {
            self.loaded_count = initial;
            self.reset_scroll = true;
        } else if self.loaded_count < initial {
            self.loaded_count = initial;
        }
        self.loaded_count
    }

    fn load_more(&mut self, total: usize) -> bool {
        if self.loaded_count < total {
            self.loaded_count = (self.loaded_count + CHUNK_INCREMENT).min(total);
            return true;
        }
        false
    }
}

/// Internal hit inside a collapsed part of a family card (another quantization or VOICEVOX voice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InternalMatch {
    Voice {
        name: String,
        token: String,
        other_count: usize,
    },
    Variant {
        model_id: String,
        label: String,
        size_bytes: u64,
        token: String,
        other_count: usize,
    },
}

/// One model family shown as a single uniform card or comparison list row.
#[derive(Debug, Clone)]
pub(crate) struct ModelFamily<'a> {
    pub key: String,
    pub category: CatalogCategory,
    pub representative: &'a CatalogModel,
    pub variants: Vec<&'a CatalogModel>,
    pub base_name: String,
    pub quant_chip: Option<String>,
    pub internal_match: Option<InternalMatch>,
}

impl<'a> ModelFamily<'a> {
    pub fn other_variants(&self) -> Vec<&'a CatalogModel> {
        self.variants
            .iter()
            .copied()
            .filter(|m| m.id != self.representative.id)
            .collect()
    }

    pub fn min_other_bytes(&self) -> Option<u64> {
        self.other_variants().iter().map(|m| m.total_bytes).min()
    }
}

/// Normalizes text via NFKC + lowercase for Japanese/full-width-tolerant search.
pub(crate) fn normalize_search(text: &str) -> String {
    text.nfkc().collect::<String>().to_lowercase()
}

/// Splits `"Model Base · Q8_0"` into `(base_name, Some("Q8_0"))`, handling VOICEVOX and long suffixes.
pub(crate) fn split_model_name(model: &CatalogModel) -> (String, Option<String>) {
    if model.target == "voicevox" {
        let stripped = model
            .name
            .strip_suffix(".vvm")
            .unwrap_or(&model.name)
            .trim()
            .to_owned();
        return (stripped, Some("VVM".to_owned()));
    }
    if let Some((base, suffix)) = model.name.split_once(" · ") {
        let suffix = suffix.trim();
        // Keep long descriptive suffixes (such as OCR script lists) in the main title.
        if !suffix.is_empty() && suffix.chars().count() <= 16 && !suffix.contains(',') {
            return (base.trim().to_owned(), Some(suffix.to_owned()));
        }
        // Handle e.g. "Nemotron 3 Diarization · Q8_0 (up to 8 speakers)".
        if let Some((quant, extra)) = suffix.split_once(" (")
            && !quant.is_empty()
            && quant.chars().count() <= 16
        {
            return (
                format!("{} ({extra}", base.trim()),
                Some(quant.trim().to_owned()),
            );
        }
    }
    (model.name.clone(), None)
}

/// Short label for one variant inside a family popover / list sub-row.
pub(crate) fn variant_label(model: &CatalogModel, family_base: &str) -> String {
    let (base, chip) = split_model_name(model);
    if base != family_base {
        // E.g. translation family M2M100: "1.2B · int8" or "418M · int8".
        let prefix = common_word_prefix(&base, family_base);
        let diff = base[prefix..].trim();
        if !diff.is_empty() {
            return match chip {
                Some(c) => format!("{diff} · {c}"),
                None => diff.to_owned(),
            };
        }
    }
    chip.unwrap_or_else(|| model.name.clone())
}

fn common_word_prefix(a: &str, b: &str) -> usize {
    let mut last_boundary = 0;
    for ((idx, ca), cb) in a.char_indices().zip(b.chars()) {
        if ca != cb {
            break;
        }
        if ca.is_whitespace() {
            last_boundary = idx + ca.len_utf8();
        }
    }
    last_boundary
}

/// Family grouping key: groups quantizations of the same model while keeping distinct models separate.
pub(crate) fn family_key(model: &CatalogModel) -> String {
    if !model.speech_name.is_empty() {
        return format!("{}:{}", model.target, model.speech_name);
    }
    if model.target == "translation" {
        if model.id.starts_with("m2m100-") {
            return "translation:m2m100".to_owned();
        }
        if model.id.starts_with("nllb-200-") {
            return "translation:nllb-200".to_owned();
        }
    }
    format!("{}:{}", model.target, model.id)
}

/// Checks whether a model's license/terms allow commercial use without restriction.
pub(crate) fn is_commercial_ok(model: &CatalogModel) -> bool {
    let has_commercial_restriction = model.restrictions.iter().any(|r| {
        matches!(
            r.as_str(),
            "non_commercial"
                | "personal_non_commercial"
                | "commercial_use_needs_permission"
                | "company_use_needs_permission"
        )
    });
    if has_commercial_restriction {
        return false;
    }
    let upper = model.license.to_ascii_uppercase();
    !upper.contains("BY-NC") && !upper.contains("NONCOMMERCIAL")
}

fn is_japanese_only(model: &CatalogModel) -> bool {
    match model.target.as_str() {
        "japanese" | "voicevox" => true,
        "asr" => {
            !model.detects
                && !model.languages.is_empty()
                && model.languages.iter().all(|l| l == "ja")
        }
        _ => false,
    }
}

fn target_short_label(target: &str) -> String {
    use cat::target_short;
    match target {
        "japanese" => target_short::JAPANESE.to_string(),
        "multilingual" => target_short::MULTILINGUAL.to_string(),
        "asr" => target_short::ASR.to_string(),
        "vad" => target_short::VAD.to_string(),
        "diarization" => target_short::DIARIZATION.to_string(),
        "rvc" => target_short::RVC.to_string(),
        "translation" => target_short::TRANSLATION.to_string(),
        "voicevox" => target_short::VOICEVOX.to_string(),
        "ocr" => target_short::OCR.to_string(),
        "codec_decoder" => target_short::CODEC_DECODER.to_string(),
        other => other.to_owned(),
    }
}

/// Groups catalog entries into families, picks each representative, and orders families.
pub(crate) fn build_families<'a>(
    downloads: &'a ModelDownloads,
    config: Option<&Config>,
    picks: &Picks<'a>,
) -> Vec<ModelFamily<'a>> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<&'a CatalogModel>> = HashMap::new();
    for model in &downloads.models {
        let key = family_key(model);
        groups
            .entry(key.clone())
            .or_insert_with(|| {
                order.push(key);
                Vec::new()
            })
            .push(model);
    }

    let mut families: Vec<ModelFamily<'a>> = order
        .into_iter()
        .filter_map(|key| {
            let variants = groups.remove(&key)?;
            let rep = choose_representative(downloads, config, picks, &variants);
            let (base_name, quant_chip) = split_model_name(rep);
            Some(ModelFamily {
                key,
                category: CatalogCategory::from_target(&rep.target),
                representative: rep,
                variants,
                base_name,
                quant_chip,
                internal_match: None,
            })
        })
        .collect();

    families.sort_by_cached_key(|family| {
        let has_pick = family
            .variants
            .iter()
            .any(|m| picks.for_model(m).is_some());
        if has_pick {
            return 0;
        }
        if !matches!(
            family.representative.target.as_str(),
            "asr" | "japanese" | "multilingual"
        ) {
            return 3;
        }
        let in_use = family
            .variants
            .iter()
            .any(|m| downloads.status_of(m, config).is_in_use());
        if in_use {
            return 1;
        }
        let obtained = family
            .variants
            .iter()
            .any(|m| downloads.status_of(m, config).is_obtained());
        if obtained { 2 } else { 3 }
    });

    families
}

fn choose_representative<'a>(
    downloads: &ModelDownloads,
    config: Option<&Config>,
    picks: &Picks<'a>,
    variants: &[&'a CatalogModel],
) -> &'a CatalogModel {
    variants
        .iter()
        .copied()
        .enumerate()
        .min_by_key(|&(idx, model)| {
            let status = downloads.status_of(model, config);
            let failed = downloads
                .job(&model.id)
                .is_some_and(|job| job.phase == "failed");
            let rank = if status == ModelStatus::Working {
                0
            } else if status.is_in_use() {
                1
            } else if picks.for_model(model).is_some() {
                2
            } else if status.is_obtained() {
                3
            } else if status == ModelStatus::Unreadable || failed {
                4
            } else if model.target == "translation" || model.default_file {
                5
            } else {
                6
            };
            let size_tie = if model.target == "translation" {
                model.total_bytes
            } else {
                0
            };
            (rank, size_tie, idx)
        })
        .map(|(_, model)| model)
        .expect("family has at least one variant")
}

/// Checks whether a family matches all selected Layer-2 attribute tags.
pub(crate) fn matches_tags(
    downloads: &ModelDownloads,
    config: Option<&Config>,
    picks: &Picks<'_>,
    family: &ModelFamily<'_>,
    tags: &BTreeSet<CatalogTag>,
) -> bool {
    tags.iter().all(|tag| match tag {
        CatalogTag::Recommended => family
            .variants
            .iter()
            .any(|m| picks.for_model(m).is_some() && downloads.warning_of(m).is_none()),
        CatalogTag::Downloaded => family
            .variants
            .iter()
            .any(|m| downloads.status_of(m, config).is_obtained()),
        CatalogTag::InUse => family
            .variants
            .iter()
            .any(|m| downloads.status_of(m, config).is_in_use()),
        CatalogTag::NotDownloaded => family
            .variants
            .iter()
            .all(|m| !downloads.status_of(m, config).is_obtained()),
        CatalogTag::CommercialOk => is_commercial_ok(family.representative),
        CatalogTag::Restricted => {
            !family.representative.restrictions.is_empty()
                || !is_commercial_ok(family.representative)
        }
        CatalogTag::FitsPc => family
            .variants
            .iter()
            .any(|m| downloads.fits_pc(m)),
        CatalogTag::Lightweight => family
            .variants
            .iter()
            .any(|m| m.total_bytes < LIGHTWEIGHT_BYTES),
        CatalogTag::AutoLanguage => family.variants.iter().any(|m| m.detects),
        CatalogTag::JapaneseOnly => is_japanese_only(family.representative),
    })
}

/// Matches a family against whitespace-separated NFKC query tokens and computes any internal hit.
pub(crate) fn match_query(family: &ModelFamily<'_>, tokens: &[String]) -> Option<Option<InternalMatch>> {
    if tokens.is_empty() {
        return Some(None);
    }
    let cat_key = family.category.label_key();
    let target_label = target_short_label(&family.representative.target);
    let rep_blob = normalize_search(&format!(
        "{} {} {} {} {} {} {} {}",
        family.representative.name,
        family.representative.id,
        family.representative.license,
        family.representative.provider,
        family.representative.target,
        target_label,
        cat_key,
        cat_key.reference_text(),
    ));

    // Build combined searchable blob across all variants & VOICEVOX characters.
    let mut full_blob = rep_blob.clone();
    for v in &family.variants {
        if v.id != family.representative.id {
            full_blob.push(' ');
            full_blob.push_str(&normalize_search(&format!("{} {}", v.name, v.id)));
        }
        for voice in &v.voices {
            full_blob.push(' ');
            full_blob.push_str(&normalize_search(&voice.name));
        }
    }
    if !tokens.iter().all(|tok| full_blob.contains(tok.as_str())) {
        return None;
    }

    // 1. Check VOICEVOX character match for Slot 4 direct highlight.
    if !family.representative.voices.is_empty() {
        for voice in &family.representative.voices {
            let norm_voice = normalize_search(&voice.name);
            if let Some(tok) = tokens.iter().find(|t| norm_voice.contains(t.as_str())) {
                let other_count = family.representative.voices.len().saturating_sub(1);
                return Some(Some(InternalMatch::Voice {
                    name: voice.name.clone(),
                    token: tok.clone(),
                    other_count,
                }));
            }
        }
    }

    // 2. Check non-representative variant match (e.g. searching "Q4" when Q8_0 is representative).
    let others = family.other_variants();
    if !others.is_empty() {
        let missing_from_rep: Vec<&String> = tokens
            .iter()
            .filter(|t| !rep_blob.contains(t.as_str()))
            .collect();
        if !missing_from_rep.is_empty() {
            // Prefer a variant that satisfies ALL remaining tokens not covered by the
            // representative; fall back to a partial match only if tokens span multiple variants.
            let found = others
                .iter()
                .find_map(|v| {
                    let label = variant_label(v, &family.base_name);
                    let norm_label = normalize_search(&format!("{label} {} {}", v.name, v.id));
                    missing_from_rep
                        .iter()
                        .all(|t| norm_label.contains(t.as_str()))
                        .then(|| {
                            let norm_chip = normalize_search(&label);
                            let tok = missing_from_rep
                                .iter()
                                .copied()
                                .find(|t| norm_chip.contains(t.as_str()))
                                .unwrap_or(missing_from_rep[0]);
                            (*v, label, tok.clone())
                        })
                })
                .or_else(|| {
                    others.iter().find_map(|v| {
                        let label = variant_label(v, &family.base_name);
                        let norm_label = normalize_search(&format!("{label} {} {}", v.name, v.id));
                        missing_from_rep
                            .iter()
                            .find(|t| norm_label.contains(t.as_str()))
                            .map(|tok| (*v, label, (*tok).clone()))
                    })
                });
            if let Some((v, label, token)) = found {
                return Some(Some(InternalMatch::Variant {
                    model_id: v.id.clone(),
                    label,
                    size_bytes: v.total_bytes,
                    token,
                    other_count: others.len().saturating_sub(1),
                }));
            }
        }
    }

    Some(None)
}

/// Filters families by query + Layer-2 tags, returning both per-category counts and final matches.
pub(crate) fn filter_families<'a>(
    downloads: &ModelDownloads,
    config: Option<&Config>,
    picks: &Picks<'a>,
    all: Vec<ModelFamily<'a>>,
    state: &CatalogViewState,
) -> (HashMap<CatalogCategory, usize>, Vec<ModelFamily<'a>>) {
    let tokens: Vec<String> = state
        .query
        .split_whitespace()
        .map(normalize_search)
        .filter(|t| !t.is_empty())
        .collect();

    let mut counts: HashMap<CatalogCategory, usize> = HashMap::new();
    let mut matched = Vec::new();
    for mut family in all {
        if !matches_tags(downloads, config, picks, &family, &state.tags) {
            continue;
        }
        let Some(internal_match) = match_query(&family, &tokens) else {
            continue;
        };
        family.internal_match = internal_match;
        *counts.entry(CatalogCategory::All).or_insert(0) += 1;
        *counts.entry(family.category).or_insert(0) += 1;
        if state.category == CatalogCategory::All || state.category == family.category {
            matched.push(family);
        }
    }
    (counts, matched)
}

/// Splits `text` around the first case/NFKC-insensitive occurrence of `token` for highlight display.
fn split_highlight<'a>(text: &'a str, token: &str) -> (&'a str, &'a str, &'a str) {
    if token.is_empty() {
        return (text, "", "");
    }
    let norm_token = normalize_search(token);
    if norm_token.is_empty() {
        return (text, "", "");
    }
    // Try direct ASCII/lowercase char-index scan first so byte slicing stays valid on UTF-8 boundaries.
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for start in 0..chars.len() {
        let mut acc = String::new();
        for end in start..chars.len() {
            let ch = chars[end].1;
            acc.push_str(&ch.to_string().nfkc().collect::<String>().to_lowercase());
            if acc == norm_token {
                let b0 = chars[start].0;
                let b1 = chars
                    .get(end + 1)
                    .map_or(text.len(), |&(next, _)| next);
                return (&text[..b0], &text[b0..b1], &text[b1..]);
            }
            if !norm_token.starts_with(&acc) {
                break;
            }
        }
    }
    (text, "", "")
}

/// Renders the compact top-row controls (help info, family count pill, GPU refresh, Grid/List toggle).
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_header_controls(
    downloads: &mut ModelDownloads,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: Option<&Config>,
    link: Option<&CoreLink>,
    stops: &mut dyn FnMut(&cpui::Response),
    narrow: bool,
    show_summary: bool,
) {
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    ui.with_theme(settings_theme(theme), |ui| {
        ui.row()
            .items_center()
            .gap(theme.spacing.small)
            .children(|ui| {
                if show_summary && !downloads.models.is_empty() {
                    let picks = downloads.recommendations(config);
                    let families = build_families(downloads, config, &picks);
                    let total_families = families.len();
                    let obtained_families = families
                        .iter()
                        .filter(|f| {
                            f.variants
                                .iter()
                                .any(|m| downloads.status_of(m, config).is_obtained())
                        })
                        .count();
                    let help = dl::HELP.to_string();
                    let title = astarot_i18n::keys::node_graph::sidebar::MODELS.to_string();
                    stops(&crate::resources_page::info(ui, theme, &title, &help));
                    if !narrow {
                        let summary = if obtained_families > 0 {
                            tr!(
                                cat::SUMMARY_COUNT,
                                families = total_families,
                                obtained = obtained_families
                            )
                            .to_string()
                        } else {
                            tr!(cat::SUMMARY_FAMILIES, families = total_families).to_string()
                        };
                        ui.row()
                            .bg(theme.palette.surface)
                            .border(1.0, theme.palette.border)
                            .rounded_full()
                            .px(8.0 * scale)
                            .py(2.0 * scale)
                            .children(|ui| {
                                ui.text(&summary)
                                    .text_size(11.0 * scale)
                                    .text_color(theme.palette.secondary_text)
                                    .tabular_nums(true);
                            });
                    }
                }
                if show_hardware_refresh_compact(downloads, ui, theme, link, stops, narrow)
                    && let Some(link) = link
                {
                    downloads.refresh_hardware(link);
                }
                if let Some(config) = config {
                    show_layout_switch_compact(ui, theme, config, stops, narrow);
                }
            });
    });
}

fn show_hardware_refresh_compact(
    downloads: &ModelDownloads,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    link: Option<&CoreLink>,
    stops: &mut dyn FnMut(&cpui::Response),
    narrow: bool,
) -> bool {
    let probing = downloads.hardware.phase == "probing" || downloads.hardware_refresh.is_pending();
    let off = probing || link.is_none_or(|l| !l.is_ready());
    let full_label = dl::HARDWARE_REFRESH.to_string();
    let short_label = cat::HARDWARE_REFRESH_SHORT.to_string();
    let refresh = if narrow {
        ui.button("")
            .icon(IconName::Refresh)
            .icon_only()
            .small()
            .outline()
            .disabled(off)
            .aria_label(&full_label)
            .tooltip(&full_label)
            .response()
    } else {
        ui.button(&short_label)
            .icon(IconName::Refresh)
            .small()
            .outline()
            .disabled(off)
            .aria_label(&full_label)
            .tooltip(&full_label)
            .response()
    };
    if !off {
        stops(&refresh);
    }
    if probing {
        segal_cpui::loading_readout(ui, theme, &dl::HARDWARE_PROBING.to_string(), 0);
    }
    refresh.clicked() && link.is_some()
}

fn show_layout_switch_compact(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: &Config,
    stops: &mut dyn FnMut(&cpui::Response),
    narrow: bool,
) {
    let _ = theme;
    use cat::layout;
    let saved = config.read(keys::CATALOG_LAYOUT);
    let mut selected = Some(saved.as_str());
    let label = layout::LABEL.to_string();
    let grid_label = layout::GRID.to_string();
    let list_label = layout::LIST.to_string();
    ui.key("catalog-layout-switch", |ui| {
        ui.toggle_group(&mut selected)
            .small()
            .outline()
            .aria_label(&label)
            .children(|group| {
                let grid = if narrow {
                    group
                        .item("grid", "")
                        .icon(IconName::Modules)
                        .aria_label(&grid_label)
                        .tooltip(&grid_label)
                        .response()
                } else {
                    group
                        .item("grid", &grid_label)
                        .icon(IconName::Modules)
                        .response()
                };
                let list = if narrow {
                    group
                        .item("list", "")
                        .icon(IconName::List)
                        .aria_label(&list_label)
                        .tooltip(&list_label)
                        .response()
                } else {
                    group
                        .item("list", &list_label)
                        .icon(IconName::List)
                        .response()
                };
                stops(
                    if list.focused() || (!grid.focused() && saved == "list") {
                        &list
                    } else {
                        &grid
                    },
                );
            });
    });
    if let Some(next) = selected.filter(|next| *next != saved)
        && config.write(keys::CATALOG_LAYOUT, next.to_owned()).is_ok()
    {
        ui.request_repaint();
    }
}

fn settings_theme(theme: &SegalTheme) -> cpui::Theme {
    theme.to_settings_cpui_theme()
}

/// Renders the full redesigned Model Catalog.
///
/// When `dedicated_scroll` is `true` (SidebarDialog::Models), the header, search bar, tags,
/// category bar, and list column headers stay fixed at the top while only the catalog items
/// scroll inside a dedicated `ui.scroll().fill()` area.
/// When `dedicated_scroll` is `false` (AdvancedSettings / test `Host` that already owns an outer
/// scroll container), items render inline and infinite scroll triggers via viewport bounds / Tab.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_catalog(
    downloads: &mut ModelDownloads,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: Option<&Config>,
    link: Option<&CoreLink>,
    urls: &dyn astarot_platform::UrlOpener,
    now: std::time::Instant,
    stops: &mut dyn FnMut(&cpui::Response),
    on_open_transcription: Option<&mut dyn FnMut()>,
    dedicated_scroll: bool,
    header_in_modal_bar: bool,
) {
    if downloads.models.is_empty() {
        downloads.fetch.show_missing(
            ui,
            theme,
            link.is_some_and(CoreLink::is_ready),
            stops,
            [dl::LOADING, dl::CATALOG_ERROR, dl::CATALOG_EMPTY],
        );
        return;
    }

    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let avail_w = ui.available_width().max(1.0);
    let (_, win_h) = ui.window_size();
    let narrow = avail_w < 680.0 * scale;
    let short_modal = dedicated_scroll && win_h < 520.0 * scale.max(1.0);
    let body_dedicated_scroll = dedicated_scroll && !short_modal;
    let is_list = config.is_some_and(|c| c.read(keys::CATALOG_LAYOUT) == "list");

    let mut view_state = std::mem::take(&mut downloads.catalog_view);

    // Ctrl+F / Cmd+F focuses the search box when no review/cancel modal is open.
    if !downloads.dialog_open(ui)
        && ui.shortcut_pressed(Shortcut::command(KeyCode::Char('f')))
    {
        view_state.focus_search = true;
    }

    // Track whether any popover is open during this pass (for staged Escape).
    view_state.popover_open = false;

    let mut action = RowAction::default();
    let mut refresh_hw = false;
    let mut card_anchors_out: Vec<(cpui::Response, bool)> = Vec::new();

    ui.with_theme(settings_theme(theme), |ui| {
        // Compute grouped families, filter counts, and active job once per frame so both the
        // short-modal fixed progress bar and the scrollable catalog share one consistent view.
        let picks = downloads.recommendations(config);
        let all_families = build_families(downloads, config, &picks);
        let total_families = all_families.len();
        let obtained_families = all_families
            .iter()
            .filter(|f| {
                f.variants
                    .iter()
                    .any(|m| downloads.status_of(m, config).is_obtained())
            })
            .count();
        let present_categories: BTreeSet<CatalogCategory> =
            all_families.iter().map(|f| f.category).collect();
        let (counts, filtered) =
            filter_families(downloads, config, &picks, all_families, &view_state);
        let matched_all_categories = counts.get(&CatalogCategory::All).copied().unwrap_or(0);
        let filtered_len = filtered.len();
        let active_job_model: Option<(CatalogModel, Job)> = downloads
            .jobs
            .iter()
            .find(|(_, job)| job.is_active())
            .and_then(|(id, job)| {
                downloads
                    .models
                    .iter()
                    .find(|m| &m.id == id)
                    .cloned()
                    .map(|m| (m, job.clone()))
            });
        let loaded_limit = view_state.ensure_loaded(is_list);
        let shown_count = filtered_len.min(loaded_limit);
        let active_in_shown = active_job_model.as_ref().is_some_and(|(m, _)| {
            filtered
                .iter()
                .take(shown_count)
                .any(|f| f.variants.iter().any(|v| v.id == m.id))
        });
        let pinned_bar_shown = active_job_model.is_some()
            && (!active_in_shown || !view_state.active_card_visible);

        let mut draw_catalog = |ui: &mut Ui<'_>,
                                outer_vp: Option<Rect>,
                                view_state: &mut CatalogViewState,
                                action: &mut RowAction,
                                stops: &mut dyn FnMut(&cpui::Response)|
         -> (bool, bool, bool) {
            // 1. Inline header toolbar (when not placed in SidebarDialog's top bar).
            if !header_in_modal_bar {
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(theme.spacing.small)
                    .children(|ui| {
                        let help = dl::HELP.to_string();
                        let title = dl::TITLE.to_string();
                        stops(&crate::resources_page::info(ui, theme, &title, &help));
                        let summary = if obtained_families > 0 {
                            tr!(
                                cat::SUMMARY_COUNT,
                                families = total_families,
                                obtained = obtained_families
                            )
                            .to_string()
                        } else {
                            tr!(cat::SUMMARY_FAMILIES, families = total_families).to_string()
                        };
                        ui.row()
                            .bg(theme.palette.surface)
                            .border(1.0, theme.palette.border)
                            .rounded_full()
                            .px(8.0 * scale)
                            .py(2.0 * scale)
                            .children(|ui| {
                                ui.text(&summary)
                                    .text_size(11.0 * scale)
                                    .text_color(theme.palette.secondary_text)
                                    .tabular_nums(true);
                            });
                        ui.spacer();
                        refresh_hw |= show_hardware_refresh_compact(downloads, ui, theme, link, stops, narrow);
                        if let Some(config) = config {
                            show_layout_switch_compact(ui, theme, config, stops, narrow);
                        }
                    });
            }

            // 2. Search row + quick tags + Tag filter popover.
            show_search_and_tags_row(
                view_state,
                ui,
                theme,
                narrow,
                matched_all_categories,
                total_families,
                stops,
            );

            // 3. Active filter chips strip (only when category != All or any tag is selected).
            if view_state.active_filter_count() > 0 {
                show_active_filter_strip(view_state, ui, theme, stops);
            }

            // 4. Layer-1 Category bar (single horizontal row, wraps cleanly if narrow).
            show_category_bar(
                view_state,
                ui,
                theme,
                &present_categories,
                &counts,
                stops,
            );

            // 5. Refusal / bundled proposal banner (full hairline border, NO left accent bar).
            if let Some(refusal) = downloads.refusal() {
                show_border_banner(ui, theme, theme.palette.state_failed, theme.palette.failed_tint, &refusal);
            }
            downloads.bundled_proposal.show_outcome(ui, theme);

            // 6. Pinned active-download mini-bar if any active job is not currently visible.
            // In short_modal this bar is rendered outside the scroll container above draw_catalog
            // so toggling it never shifts cards and it stays reachable while scrolling.
            if !short_modal
                && pinned_bar_shown
                && let Some((ref active_model, ref active_job)) = active_job_model
            {
                show_pinned_active_bar(
                    downloads,
                    ui,
                    theme,
                    link,
                    active_model,
                    active_job,
                    avail_w,
                    action,
                    stops,
                );
            }

            // 7. Fixed table header for List mode when wide enough.
            if is_list && !filtered.is_empty() && avail_w >= 580.0 * scale {
                show_list_header(ui, theme, scale);
            }

            // 8. Catalog body (dedicated scroll in modal, inline in embedded page).
            let mut active_rect_this_frame: Option<Rect> = None;
            let mut focused_near_end = false;
            let mut focused_control: Option<cpui::Response> = None;
            let mut popover_open_this_frame = false;
            let mut sentinel_rect = Rect::default();
            let mut body_layout_key = (0.0f32, is_list, 1usize);

            let max_bytes = filtered
                .iter()
                .map(|f| f.representative.total_bytes)
                .max()
                .unwrap_or(1)
                .max(1);
            let layout_settled = view_state.last_filtered_len == filtered_len
                && view_state.laid_out_shown == shown_count;
            let mut reset_scroll = std::mem::take(&mut view_state.reset_scroll);
            let mut render_body = |ui: &mut Ui<'_>, viewport: Option<Rect>| {
                if filtered.is_empty() {
                    show_empty_state(view_state, ui, theme, stops);
                    view_state.active_card_visible = false;
                    return;
                }
                let body_w = ui.available_width().max(1.0);
                let cols = if is_list {
                    1
                } else if body_w >= 1060.0 * scale {
                    3
                } else if body_w >= 680.0 * scale {
                    2
                } else {
                    1
                };
                body_layout_key = (body_w, is_list, cols);
                let slice = &filtered[..shown_count];
                if is_list {
                    ui.key("catalog-list", |ui| {
                        ui.column().w_fill().children(|ui| {
                            for (idx, family) in slice.iter().enumerate() {
                                let near_end = idx + 4 >= shown_count;
                                let (resp, row_focused, row_pop) =
                                    ui.key(("model-row", &family.key), |ui| {
                                        show_list_row(
                                            downloads,
                                            &mut view_state.expanded_list_rows,
                                            ui,
                                            theme,
                                            config,
                                            link,
                                            &picks,
                                            family,
                                            max_bytes,
                                            body_w,
                                            pinned_bar_shown,
                                            action,
                                            stops,
                                        )
                                    });
                                if let Some(f) = row_focused {
                                    focused_control = Some(f);
                                    if near_end {
                                        focused_near_end = true;
                                    }
                                }
                                popover_open_this_frame |= row_pop;
                                let is_active = active_job_model.as_ref().is_some_and(|(m, _)| {
                                    family.variants.iter().any(|v| v.id == m.id)
                                });
                                if is_active {
                                    active_rect_this_frame = Some(resp.rect());
                                }
                                let is_anchor = is_active
                                    || downloads
                                        .anchor_model
                                        .as_deref()
                                        .is_some_and(|a| family.variants.iter().any(|v| v.id == a));
                                card_anchors_out.push((resp, is_anchor));
                            }
                        });
                    });
                } else {
                    let gap = CARD_GAP * scale;
                    // Keep every card under one flat grid container so reflowing between
                    // 1 / 2 / 3 columns preserves widget IDs and keyboard focus.
                    ui.key("catalog-grid", |ui| {
                        ui.grid_cols(cols as u32).w_fill().gap(gap).children(|ui| {
                            for (idx, family) in slice.iter().enumerate() {
                                let near_end = idx + 4 >= shown_count;
                                let (resp, card_focused, card_pop) =
                                    ui.key(("model-card", &family.key), |ui| {
                                        show_uniform_card(
                                            downloads,
                                            ui,
                                            theme,
                                            config,
                                            link,
                                            &picks,
                                            family,
                                            pinned_bar_shown,
                                            action,
                                            stops,
                                        )
                                    });
                                if let Some(f) = card_focused {
                                    focused_control = Some(f);
                                    if near_end {
                                        focused_near_end = true;
                                    }
                                }
                                popover_open_this_frame |= card_pop;
                                let is_active = active_job_model.as_ref().is_some_and(|(m, _)| {
                                    family.variants.iter().any(|v| v.id == m.id)
                                });
                                if is_active {
                                    active_rect_this_frame = Some(resp.rect());
                                }
                                let is_anchor = is_active
                                    || downloads.anchor_model.as_deref().is_some_and(|a| {
                                        family.variants.iter().any(|v| v.id == a)
                                    });
                                card_anchors_out.push((resp, is_anchor));
                            }
                        });
                    });
                }

                // Infinite scroll footer: skeletons + keyboard-focusable Load More trigger while
                // more items remain (so Tab reaches item 17+ even if the last 4 cards have no
                // focusable controls), quiet end label when done.
                let (_, s_resp) = ui
                    .column()
                    .w_fill()
                    .pt(theme.spacing.small)
                    .gap(theme.spacing.small)
                    .children_with_response(|ui| {
                        if shown_count < filtered_len {
                            show_loading_skeletons(ui, theme, is_list, cols, scale);
                            ui.row().w_fill().justify_center().children(|ui| {
                                let label = tr!(
                                    cat::scroll::LOADING_MORE,
                                    shown = shown_count,
                                    total = filtered_len
                                )
                                .to_string();
                                let more = ui
                                    .button(&label)
                                    .small()
                                    .ghost()
                                    .aria_label(&label)
                                    .response();
                                stops(&more);
                                if more.focused() || more.clicked() {
                                    focused_near_end = true;
                                }
                            });
                        } else {
                            ui.row()
                                .w_fill()
                                .justify_center()
                                .py(theme.spacing.xsmall)
                                .children(|ui| {
                                    ui.text(
                                        tr!(cat::scroll::ALL_SHOWN, total = filtered_len)
                                            .to_string(),
                                    )
                                    .text_size(theme.typography.description)
                                    .text_color(theme.palette.description_text)
                                    .tabular_nums(true);
                                });
                        }
                    });
                sentinel_rect = s_resp.rect();

                // Update whether the active download card was visible in the viewport.
                let is_vis = match (active_rect_this_frame, viewport) {
                    // Unmeasured on the very first frame before layout runs.
                    (Some(r), _) if r.x == 0.0 && r.y == 0.0 && r.w == 0.0 && r.h == 0.0 => true,
                    (Some(r), Some(v)) => r.h > 0.0 && v.intersect(r).h >= r.h * 0.25,
                    (Some(r), None) => {
                        let (_, win_h) = ui.window_size();
                        r.h > 0.0 && r.y + r.h > 0.0 && r.y < win_h
                    }
                    (None, _) => false,
                };
                if view_state.active_card_visible != is_vis {
                    view_state.active_card_visible = is_vis;
                    ui.request_repaint();
                }

                // Keep focused control in view when width / column count / layout mode reflows.
                let reflowed = ui.local_mut("catalog-reflow-key", || body_layout_key, |last| {
                    std::mem::replace(last, body_layout_key) != body_layout_key
                });
                if reflowed && let Some(btn) = focused_control {
                    ui.scroll_into_view(&btn);
                }
            };

            let mut outer_state = (false, layout_settled, false);
            if body_dedicated_scroll {
                let mut scroll_trigger = false;
                ui.key("catalog-body-scroll", |ui| {
                    ui.stack().fill().children(|ui| {
                        let last_vp = ui.local("catalog-scroll-vp", || None::<Rect>);
                        let ((_, inner_resp), scroll_area) = ui
                            .scroll()
                            .fill()
                            .scrollbar(Scrollbar::Auto)
                            .children_with_response(|ui| {
                                ui.column()
                                    .w_fill()
                                    .pr(theme.spacing.small)
                                    .pb(theme.spacing.small)
                                    .children_with_response(|ui| {
                                        render_body(ui, last_vp);
                                    })
                            });
                        let vp = ui.scroll_viewport(&scroll_area);
                        ui.local_mut("catalog-scroll-vp", || None::<Rect>, |slot| *slot = vp);
                        if std::mem::take(&mut reset_scroll) {
                            ui.set_scroll_offset(&scroll_area, 0.0);
                        }
                        if layout_settled
                            && let Some(metrics) = ui.scroll_metrics(&scroll_area)
                        {
                            let remaining = metrics.max_offset() - metrics.offset;
                            if remaining <= SCROLL_TRIGGER_PX * scale {
                                scroll_trigger = true;
                            }
                        }
                        segal_cpui::setting_surface::scroll_edges(
                            ui,
                            theme.palette.canvas,
                            &scroll_area,
                            &inner_resp,
                        );
                    });
                });
                view_state.last_filtered_len = filtered_len;
                view_state.laid_out_shown = shown_count;
                if (scroll_trigger || focused_near_end) && view_state.load_more(filtered_len) {
                    ui.request_repaint();
                }
            } else {
                render_body(ui, outer_vp);
                view_state.last_filtered_len = filtered_len;
                view_state.laid_out_shown = shown_count;
                outer_state = (reset_scroll, layout_settled, focused_near_end);
                if !short_modal {
                    let (_, win_h) = ui.window_size();
                    let sentinel_near = layout_settled
                        && sentinel_rect.h > 0.0
                        && sentinel_rect.y <= win_h + SCROLL_TRIGGER_PX * scale;
                    if (sentinel_near || focused_near_end) && view_state.load_more(filtered_len) {
                        ui.request_repaint();
                    }
                }
            }

            view_state.popover_open |= popover_open_this_frame;
            outer_state
        };

        if short_modal {
            // When the viewport is too short to hold sticky search/filter/category headers plus
            // cards, keep the active-download mini-bar fixed outside the scroll container and
            // scroll the rest of the catalog so cards and Review buttons remain reachable without
            // top-edge visibility oscillation.
            ui.column().fill().gap(theme.spacing.small).children(|ui| {
                if pinned_bar_shown
                    && let Some((ref active_model, ref active_job)) = active_job_model
                {
                    show_pinned_active_bar(
                        downloads,
                        ui,
                        theme,
                        link,
                        active_model,
                        active_job,
                        avail_w,
                        &mut action,
                        stops,
                    );
                }
                let mut scroll_trigger = false;
                let mut outer_focused_near_end = false;
                ui.key("catalog-short-scroll", |ui| {
                    ui.stack().fill().children(|ui| {
                        let last_outer_vp = ui.local("catalog-short-scroll-vp", || None::<Rect>);
                        let (((outer_reset_scroll, outer_layout_settled, focused_end), inner_resp), scroll_area) = ui
                            .scroll()
                            .fill()
                            .scrollbar(Scrollbar::Auto)
                            .children_with_response(|ui| {
                                ui.column()
                                    .w_fill()
                                    .pr(theme.spacing.small)
                                    .pb(theme.spacing.small)
                                    .gap(theme.spacing.small)
                                    .children_with_response(|ui| {
                                        draw_catalog(ui, last_outer_vp, &mut view_state, &mut action, stops)
                                    })
                            });
                        let vp = ui.scroll_viewport(&scroll_area);
                        ui.local_mut("catalog-short-scroll-vp", || None::<Rect>, |slot| *slot = vp);
                        outer_focused_near_end = focused_end;
                        if outer_reset_scroll {
                            ui.set_scroll_offset(&scroll_area, 0.0);
                        }
                        if outer_layout_settled
                            && let Some(metrics) = ui.scroll_metrics(&scroll_area)
                        {
                            let remaining = metrics.max_offset() - metrics.offset;
                            if remaining <= SCROLL_TRIGGER_PX * scale {
                                scroll_trigger = true;
                            }
                        }
                        segal_cpui::setting_surface::scroll_edges(
                            ui,
                            theme.palette.canvas,
                            &scroll_area,
                            &inner_resp,
                        );
                    });
                });
                if (scroll_trigger || outer_focused_near_end) && view_state.load_more(filtered_len) {
                    ui.request_repaint();
                }
            });
        } else if body_dedicated_scroll {
            ui.column()
                .fill()
                .gap(theme.spacing.small)
                .children(|ui| {
                    let _ = draw_catalog(ui, None, &mut view_state, &mut action, stops);
                });
        } else {
            ui.column()
                .w_fill()
                .gap(theme.spacing.small)
                .children(|ui| {
                    let _ = draw_catalog(ui, None, &mut view_state, &mut action, stops);
                });
        }
    });

    downloads.catalog_view = view_state;
    downloads.scroll_anchors = card_anchors_out;
    if refresh_hw
        && let Some(link) = link
    {
        downloads.refresh_hardware(link);
    }

    downloads.after_rows_with_navigation(
        ui,
        theme,
        config,
        link,
        urls,
        now,
        action,
        on_open_transcription,
    );
}

fn show_search_and_tags_row(
    state: &mut CatalogViewState,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    narrow: bool,
    matched_count: usize,
    total_count: usize,
    stops: &mut dyn FnMut(&cpui::Response),
) {
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let p = theme.palette;
    ui.row()
        .w_fill()
        .items_center()
        .gap(theme.spacing.small)
        .children(|ui| {
            let placeholder = if narrow {
                cat::SEARCH_PLACEHOLDER_SHORT.to_string()
            } else {
                cat::SEARCH_PLACEHOLDER.to_string()
            };
            let label = cat::SEARCH_LABEL.to_string();
            let input = ui.key("catalog-search-input", |ui| {
                ui.text_input(&mut state.query)
                    .w_fill()
                    .icon(IconName::Search)
                    .clearable()
                    .placeholder(&placeholder)
                    .aria_label(&label)
                    .response()
            });
            stops(&input);
            if std::mem::take(&mut state.focus_search) {
                ui.focus(&input);
            }
            if input.changed() {
                state.reset_pagination();
                ui.request_repaint();
            }
            // Escape while typing in the search field clears the query first (in non-modal contexts too).
            if (input.focused() || input.lost_focus())
                && !state.query.is_empty()
                && ui.input().preedit.is_empty()
                && ui.take_key(CpuiKey::Escape)
            {
                state.clear_query();
                ui.request_repaint();
            }

            // Quick tag toggles on wider layouts.
            if !narrow {
                for tag in CatalogTag::QUICK {
                    let active = state.tags.contains(&tag);
                    let word = tag.short_label().to_string();
                    let btn = ui.key(("quick-tag", tag), |ui| {
                        let b = ui.button(&word).small();
                        let b = if active {
                            b.icon(IconName::Check).primary()
                        } else {
                            b.outline()
                        };
                        b.response()
                    });
                    stops(&btn);
                    if btn.clicked() {
                        if active {
                            state.tags.remove(&tag);
                        } else {
                            state.tags.insert(tag);
                        }
                        state.reset_pagination();
                        ui.request_repaint();
                    }
                }
            }

            // Layer-2 Tags popover button.
            let tag_count = state.tags.len();
            let tags_label = if tag_count > 0 {
                tr!(cat::tags::BUTTON_COUNT, count = tag_count).to_string()
            } else {
                cat::tags::BUTTON.to_string()
            };
            let tag_btn = ui.key("catalog-tags-trigger", |ui| {
                let b = ui
                    .button(&tags_label)
                    .icon(IconName::Tag)
                    .icon_end(IconName::ChevronDown)
                    .small();
                let b = if tag_count > 0 {
                    b.primary()
                } else {
                    b.outline()
                };
                b.response()
            });
            stops(&tag_btn);

            let pop_w = (360.0 * scale).min(ui.window_size().0 - 32.0).max(240.0);
            let open = ui
                .popover(&tag_btn)
                .side(Side::Bottom)
                .align(Align::End)
                .w(pop_w)
                .children(|ui| {
                    ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                        show_tag_group(
                            state,
                            ui,
                            theme,
                            &cat::tags::SECTION_STATUS.to_string(),
                            &CatalogTag::STATUS_GROUP,
                        );
                        show_tag_group(
                            state,
                            ui,
                            theme,
                            &cat::tags::SECTION_LICENSE.to_string(),
                            &CatalogTag::LICENSE_GROUP,
                        );
                        show_tag_group(
                            state,
                            ui,
                            theme,
                            &cat::tags::SECTION_HARDWARE.to_string(),
                            &CatalogTag::HARDWARE_GROUP,
                        );
                        ui.canvas(Sizing::FILL, 1.0).paint(|painter| {
                            let (w, h) = painter.size();
                            painter.rect(Rect::new(0.0, 0.0, w, h), p.border);
                        });
                        ui.row().w_fill().items_center().children(|ui| {
                            ui.text(
                                tr!(
                                    cat::tags::MATCHED_COUNT,
                                    matched = matched_count,
                                    total = total_count
                                )
                                .to_string(),
                            )
                            .text_size(theme.typography.description)
                            .text_color(p.secondary_text)
                            .tabular_nums(true);
                            ui.spacer();
                            if ui
                                .button(cat::tags::RESET.to_string())
                                .small()
                                .ghost()
                                .disabled(state.tags.is_empty())
                                .clicked()
                            {
                                state.tags.clear();
                                state.reset_pagination();
                                ui.request_repaint();
                            }
                        });
                    });
                })
                .is_some();
            if open {
                state.popover_open = true;
            }
        });
}

fn show_tag_group(
    state: &mut CatalogViewState,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    heading: &str,
    tags: &[CatalogTag],
) {
    ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
        ui.text(heading)
            .text_size(theme.typography.description)
            .text_color(theme.palette.secondary_text);
        ui.flow()
            .w_fill()
            .gap(theme.spacing.xsmall)
            .children(|ui| {
                for &tag in tags {
                    let active = state.tags.contains(&tag);
                    let label = tag.popover_label().to_string();
                    let btn = ui.key(("pop-tag", tag), |ui| {
                        let b = ui.button(&label).small();
                        if active {
                            b.icon(IconName::Check).primary().response()
                        } else {
                            b.outline().response()
                        }
                    });
                    if btn.clicked() {
                        if active {
                            state.tags.remove(&tag);
                        } else {
                            state.tags.insert(tag);
                        }
                        state.reset_pagination();
                        ui.request_repaint();
                    }
                }
            });
    });
}

fn show_active_filter_strip(
    state: &mut CatalogViewState,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    stops: &mut dyn FnMut(&cpui::Response),
) {
    let p = theme.palette;
    ui.row()
        .w_fill()
        .items_center()
        .gap(theme.spacing.small)
        .children(|ui| {
            ui.text(cat::tags::ACTIVE_PREFIX.to_string())
                .text_size(theme.typography.description)
                .text_color(p.secondary_text);
            ui.flow()
                .w_fill()
                .gap(theme.spacing.xsmall)
                .items_center()
                .children(|ui| {
                    if state.category != CatalogCategory::All {
                        let name = state.category.label_key().to_string();
                        let aria = tr!(cat::tags::REMOVE_FILTER, name = &name).to_string();
                        let chip = ui
                            .button(&name)
                            .icon_end(IconName::Close)
                            .small()
                            .outline()
                            .aria_label(&aria)
                            .response();
                        stops(&chip);
                        if chip.clicked() {
                            state.category = CatalogCategory::All;
                            state.reset_pagination();
                            ui.request_repaint();
                        }
                    }
                    let tags: Vec<CatalogTag> = state.tags.iter().copied().collect();
                    for tag in tags {
                        let name = tag.short_label().to_string();
                        let aria = tr!(cat::tags::REMOVE_FILTER, name = &name).to_string();
                        let chip = ui
                            .button(&name)
                            .icon_end(IconName::Close)
                            .small()
                            .outline()
                            .aria_label(&aria)
                            .response();
                        stops(&chip);
                        if chip.clicked() {
                            state.tags.remove(&tag);
                            state.reset_pagination();
                            ui.request_repaint();
                        }
                    }
                });
            let clear = ui
                .button(cat::tags::CLEAR_ALL.to_string())
                .small()
                .ghost()
                .response();
            stops(&clear);
            if clear.clicked() {
                state.clear_all_filters();
                ui.request_repaint();
            }
        });
}

fn show_category_bar(
    state: &mut CatalogViewState,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    present: &BTreeSet<CatalogCategory>,
    counts: &HashMap<CatalogCategory, usize>,
    stops: &mut dyn FnMut(&cpui::Response),
) {
    // Only show All + categories present in the loaded catalog (all 8 on the real catalog).
    let categories: Vec<CatalogCategory> = CatalogCategory::ALL
        .into_iter()
        .filter(|&c| c == CatalogCategory::All || present.contains(&c) || state.category == c)
        .collect();
    // Skip redundant category bar when there is only 1 category in a tiny synthetic catalog.
    if categories.len() <= 2 && present.len() <= 1 && state.category == CatalogCategory::All {
        return;
    }
    ui.flow()
        .w_fill()
        .gap(theme.spacing.xsmall)
        .items_center()
        .children(|ui| {
            for cat_item in categories {
                let count = counts.get(&cat_item).copied().unwrap_or(0);
                let label = format!("{} {count}", cat_item.label_key());
                let selected = state.category == cat_item;
                let btn = ui.key(("catalog-cat", cat_item), |ui| {
                    let b = ui.button(&label).small();
                    if selected {
                        b.primary().response()
                    } else {
                        b.outline().response()
                    }
                });
                stops(&btn);
                if btn.clicked() && !selected {
                    state.category = cat_item;
                    state.reset_pagination();
                    ui.request_repaint();
                }
            }
        });
}

/// Full-perimeter thin-border banner without any left colored bar.
fn show_border_banner(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    ink: Color,
    tint: Color,
    message: &str,
) {
    let bg = tint_over(tint, theme.palette.surface);
    ui.row()
        .w_fill()
        .bg(bg)
        .border(1.0, ink.alpha(0.45))
        .rounded(theme.radii.control)
        .px(theme.spacing.small)
        .py(theme.spacing.xsmall)
        .gap(theme.spacing.small)
        .items_center()
        .children(|ui| {
            ui.icon(IconName::Warning)
                .size(theme.typography.description)
                .text_color(ink);
            ui.text(message)
                .w_fill()
                .text_size(theme.typography.description)
                .text_color(ink);
        });
}

#[allow(clippy::too_many_arguments)]
fn show_pinned_active_bar(
    downloads: &ModelDownloads,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    link: Option<&CoreLink>,
    model: &CatalogModel,
    job: &Job,
    avail_w: f32,
    action: &mut RowAction,
    stops: &mut dyn FnMut(&cpui::Response),
) {
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let p = theme.palette;
    let fraction = (job.total_bytes > 0)
        .then(|| (job.received_bytes as f32 / job.total_bytes as f32).clamp(0.0, 1.0));
    let pct_text = fraction.map_or_else(
        || "…".to_owned(),
        |f| format!("{:.0}%", (f * 100.0).min(100.0)),
    );
    let title = if job.action == "verify" {
        tr!(cat::scroll::PINNED_VERIFYING, name = &model.name).to_string()
    } else {
        tr!(cat::scroll::PINNED_WORKING, name = &model.name).to_string()
    };
    let cancelling = job.phase == "cancelling";
    let off = link.is_none() || cancelling || downloads.cancellation.is_pending();
    let cancel_aria = tr!(dl::CANCEL_NAMED, name = &model.name).to_string();
    let words = job.words();
    let compact = avail_w < 520.0 * scale;

    if compact {
        ui.column()
            .w_fill()
            .bg(p.surface)
            .border(1.0, p.primary.alpha(0.45))
            .rounded(theme.radii.group)
            .px(theme.spacing.small)
            .py(theme.spacing.xsmall)
            .gap(theme.spacing.xsmall)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .gap(theme.spacing.small)
                    .items_center()
                    .children(|ui| {
                        draw_dot(ui, 7.0 * scale, p.primary);
                        ui.text(&title)
                            .w_fill()
                            .truncate()
                            .text_size(theme.typography.description)
                            .font_weight(FontWeight::SEMIBOLD);
                        let btn = ui
                            .button(dl::CANCEL.to_string())
                            .small()
                            .outline()
                            .disabled(off)
                            .aria_label(&cancel_aria)
                            .response();
                        if !off {
                            stops(&btn);
                        }
                        if btn.clicked() {
                            action.cancel = Some(model.id.clone());
                        }
                    });
                ui.row()
                    .w_fill()
                    .gap(theme.spacing.small)
                    .items_center()
                    .children(|ui| {
                        draw_progress_bar(ui, theme, fraction, 5.0 * scale, Some(&words), true);
                        ui.text(&pct_text)
                            .text_size(theme.typography.description)
                            .text_color(p.secondary_text)
                            .tabular_nums(true);
                    });
            });
        return;
    }

    ui.row()
        .w_fill()
        .bg(p.surface)
        .border(1.0, p.primary.alpha(0.45))
        .rounded(theme.radii.group)
        .px(theme.spacing.small)
        .py(theme.spacing.xsmall)
        .gap(theme.spacing.small)
        .items_center()
        .children(|ui| {
            draw_dot(ui, 7.0 * scale, p.primary);
            let title_max = (avail_w * 0.42).min(260.0 * scale).max(120.0 * scale);
            ui.row().max_w(title_max).children(|ui| {
                ui.text(&title)
                    .truncate()
                    .text_size(theme.typography.description)
                    .font_weight(FontWeight::SEMIBOLD);
            });
            draw_progress_bar(ui, theme, fraction, 5.0 * scale, Some(&words), true);
            ui.text(&pct_text)
                .w(40.0 * scale)
                .text_size(theme.typography.description)
                .text_color(p.secondary_text)
                .tabular_nums(true);
            let btn = ui
                .button(dl::CANCEL.to_string())
                .small()
                .outline()
                .disabled(off)
                .aria_label(&cancel_aria)
                .response();
            if !off {
                stops(&btn);
            }
            if btn.clicked() {
                action.cancel = Some(model.id.clone());
            }
        });
}

fn show_empty_state(
    state: &mut CatalogViewState,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    stops: &mut dyn FnMut(&cpui::Response),
) {
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let p = theme.palette;
    let mut parts = Vec::new();
    if !state.query.trim().is_empty() {
        parts.push(format!("\"{}\"", state.query.trim()));
    }
    if state.category != CatalogCategory::All {
        parts.push(state.category.label_key().to_string());
    }
    for tag in &state.tags {
        parts.push(tag.short_label().to_string());
    }
    let criteria = parts.join(" + ");

    ui.column()
        .w_fill()
        .bg(p.surface)
        .border(1.0, p.border)
        .rounded(10.0 * scale)
        .py(36.0 * scale)
        .px(theme.spacing.large)
        .gap(theme.spacing.small)
        .items_center()
        .children(|ui| {
            ui.text(cat::empty::TITLE.to_string())
                .text_size(theme.typography.subheading)
                .font_weight(FontWeight::SEMIBOLD);
            if !criteria.is_empty() {
                ui.text(tr!(cat::empty::SUMMARY, criteria = &criteria).to_string())
                    .text_size(theme.typography.description)
                    .text_color(p.secondary_text);
            }
            let clear = ui
                .button(cat::empty::CLEAR_BUTTON.to_string())
                .small()
                .outline()
                .response();
            stops(&clear);
            if clear.clicked() {
                state.clear_all_filters();
                ui.request_repaint();
            }
        });
}

fn show_loading_skeletons(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    is_list: bool,
    cols: usize,
    scale: f32,
) {
    let p = theme.palette;
    if is_list {
        for i in 0..2 {
            ui.key(("skel-row", i), |ui| {
                ui.row()
                    .w_fill()
                    .h(40.0 * scale)
                    .bg(p.surface.alpha(0.5))
                    .border(1.0, p.border.alpha(0.5))
                    .rounded(6.0 * scale)
                    .px(theme.spacing.small)
                    .items_center()
                    .gap(theme.spacing.medium)
                    .children(|ui| {
                        ui.column().w(180.0 * scale).h(10.0 * scale).bg(p.border.alpha(0.45)).rounded_full().children(|_| {});
                        ui.spacer();
                        ui.column().w(64.0 * scale).h(10.0 * scale).bg(p.border.alpha(0.35)).rounded_full().children(|_| {});
                    });
            });
        }
        return;
    }
    let count = cols.clamp(1, 2);
    ui.grid_cols(cols as u32)
        .w_fill()
        .gap(CARD_GAP * scale)
        .children(|ui| {
            for i in 0..count {
                ui.key(("skel-card", i), |ui| {
                    ui.column()
                        .w_fill()
                        .h(CARD_HEIGHT * scale)
                        .bg(p.surface.alpha(0.5))
                        .border(1.0, p.border.alpha(0.5))
                        .rounded(10.0 * scale)
                        .p(13.0 * scale)
                        .gap(10.0 * scale)
                        .children(|ui| {
                            ui.column()
                                .w(84.0 * scale)
                                .h(10.0 * scale)
                                .bg(p.border.alpha(0.45))
                                .rounded_full()
                                .children(|_| {});
                            ui.column()
                                .w(190.0 * scale)
                                .h(14.0 * scale)
                                .bg(p.border.alpha(0.55))
                                .rounded_full()
                                .children(|_| {});
                            ui.spacer();
                            ui.column()
                                .w(120.0 * scale)
                                .h(10.0 * scale)
                                .bg(p.border.alpha(0.35))
                                .rounded_full()
                                .children(|_| {});
                        });
                });
            }
        });
}

/// Draws one uniform 136px 4-slot model family card.
#[allow(clippy::too_many_arguments)]
fn show_uniform_card(
    downloads: &ModelDownloads,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: Option<&Config>,
    link: Option<&CoreLink>,
    picks: &Picks<'_>,
    family: &ModelFamily<'_>,
    pinned_bar_shown: bool,
    action: &mut RowAction,
    stops: &mut dyn FnMut(&cpui::Response),
) -> (cpui::Response, Option<cpui::Response>, bool) {
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let p = theme.palette;
    let model = family.representative;
    let job = downloads.job(&model.id);
    let status = downloads.status_of(model, config);
    let warning = downloads.warning_of(model);
    let target_has_downloaded = downloads
        .models
        .iter()
        .any(|other| other.target == model.target && downloads.is_downloaded(&other.id));
    let pick = picks.for_model(model).filter(|_| !target_has_downloaded);
    let failed_job = job.filter(|j| j.phase == "failed");
    let files_changed = failed_job.is_some_and(|j| {
        matches!(
            j.error_code.as_deref(),
            Some("model_files_changed" | "model_not_downloaded")
        )
    });
    let apply_failure = downloads
        .apply_results
        .values()
        .filter_map(|r| r.failure.as_ref())
        .find(|(id, _)| id == &model.id)
        .map(|(_, code)| code.as_str());
    let companion_err = downloads
        .companion_error
        .as_ref()
        .filter(|(id, _)| id == &model.id)
        .and_then(|_| downloads.companion_error());
    let has_failure = status == ModelStatus::Unreadable
        || failed_job.is_some()
        || apply_failure.is_some()
        || companion_err.is_some();

    let border_color = if has_failure {
        p.state_failed.alpha(0.45)
    } else if status.is_in_use() {
        p.success.alpha(0.40)
    } else if status == ModelStatus::Working {
        p.primary.alpha(0.45)
    } else if warning.is_some() || !model.restrictions.is_empty() || model.id == "irodori-v5-pdd2-q8"
    {
        p.state_warning.alpha(0.38)
    } else if pick.is_some() {
        p.primary.alpha(0.38)
    } else {
        p.border
    };

    let mut focused = None;
    let mut track_stop = |resp: &cpui::Response| {
        if resp.focused() {
            focused = Some(*resp);
        }
        stops(resp);
    };
    let mut slot4_trigger: Option<cpui::Response> = None;

    let (_, card_resp) = ui
        .column()
        .w_fill()
        .h(CARD_HEIGHT * scale)
        .bg(p.surface)
        .border(1.0, border_color)
        .rounded(10.0 * scale)
        .overflow_hidden()
        .children_with_response(|ui| {
            // Upper 3 slots (height = 108px * scale).
            ui.column()
                .w_fill()
                .h((CARD_HEIGHT - SLOT4_HEIGHT) * scale)
                .pt(10.0 * scale)
                .pb(8.0 * scale)
                .px(13.0 * scale)
                .gap(4.0 * scale)
                .children(|ui| {
                    // Slot 1: category dot + short target label + right-aligned pills (max 2).
                    ui.row()
                        .w_fill()
                        .h(SLOT1_HEIGHT * scale)
                        .items_center()
                        .gap(6.0 * scale)
                        .children(|ui| {
                            draw_dot(ui, 6.0 * scale, family.category.dot_color(theme));
                            ui.text(target_short_label(&model.target))
                                .truncate()
                                .text_size(11.0 * scale)
                                .text_color(p.secondary_text);
                            ui.spacer();
                            show_slot1_pills(
                                ui,
                                theme,
                                model,
                                status,
                                job,
                                pick,
                                picks,
                                warning.as_ref(),
                                scale,
                            );
                        });

                    // Slot 2: fixed 2-line title container (36px * scale) + monospace quant chip.
                    ui.row()
                        .w_fill()
                        .h(SLOT2_HEIGHT * scale)
                        .items_center()
                        .gap(6.0 * scale)
                        .children(|ui| {
                            ui.text(&family.base_name)
                                .text_size(13.2 * scale)
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_clamp(2)
                                .tooltip(&model.name);
                            if let Some(chip) = &family.quant_chip {
                                show_quant_chip(ui, theme, chip, scale);
                            }
                        });

                    // Slot 3: license pill + tabular size + right-aligned primary action button(s).
                    ui.row()
                        .w_fill()
                        .h(SLOT3_HEIGHT * scale)
                        .items_center()
                        .gap(6.0 * scale)
                        .children(|ui| {
                            show_license_pill(ui, theme, model, scale);
                            let size_label = if status == ModelStatus::Working
                                && let Some(j) = job
                                && j.total_bytes > 0
                            {
                                let recv = size_of(j.received_bytes, j.total_bytes);
                                let total = file_size(j.total_bytes);
                                let num = recv.split_whitespace().next().unwrap_or_default();
                                format!("{num} / {total}")
                            } else {
                                file_size(model.total_bytes)
                            };
                            ui.text(&size_label)
                                .text_size(11.5 * scale)
                                .text_color(p.secondary_text)
                                .tabular_nums(true)
                                .truncate();
                            ui.spacer();
                            show_card_actions(
                                downloads,
                                ui,
                                theme,
                                config,
                                link,
                                picks,
                                model,
                                status,
                                job,
                                files_changed,
                                action,
                                &mut track_stop,
                                false,
                                pinned_bar_shown,
                            );
                        });
                });

            // Slot 4: bottom sub-band (height = 28px * scale, always present).
            slot4_trigger = show_slot4_band(
                ui,
                theme,
                family,
                status,
                job,
                apply_failure,
                companion_err.as_deref(),
                pinned_bar_shown,
                scale,
                &mut track_stop,
            );
        });

    // Floating bordered popover anchored to the card bottom (outside overflow_hidden card).
    let mut popover_open = false;
    if let Some(trigger) = slot4_trigger {
        let others = family.other_variants();
        let pop_w = card_resp.rect().w.max(330.0 * scale);
        if !others.is_empty() {
            popover_open = ui
                .popover(&trigger)
                .anchor(&card_resp)
                .side(Side::Bottom)
                .align(Align::Start)
                .w(pop_w)
                .children(|ui| {
                    show_variants_popover(
                        downloads,
                        ui,
                        theme,
                        config,
                        link,
                        picks,
                        family,
                        &others,
                        action,
                    );
                })
                .is_some();
        } else if !model.voices.is_empty() {
            popover_open = ui
                .popover(&trigger)
                .anchor(&card_resp)
                .side(Side::Bottom)
                .align(Align::Start)
                .w(pop_w)
                .children(|ui| {
                    show_voices_popover(ui, theme, family);
                })
                .is_some();
        }
    }

    (card_resp, focused, popover_open)
}

#[allow(clippy::too_many_arguments)]
fn draw_slot1_pill(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    count: &mut usize,
    text: &str,
    fg: Color,
    bg: Color,
    border: Color,
    icon: Option<IconName>,
    info_tip: Option<&str>,
    scale: f32,
) {
    if *count >= 2 {
        return;
    }
    *count += 1;
    let (_, resp) = ui
        .row()
        .h(18.0 * scale)
        .px(7.0 * scale)
        .gap(4.0 * scale)
        .items_center()
        .bg(bg)
        .border(1.0, border)
        .rounded_full()
        .children_with_response(|ui| {
            if let Some(ic) = icon {
                ui.icon(ic).size(10.5 * scale).text_color(fg);
            }
            ui.text(text)
                .text_size(10.5 * scale)
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .truncate();
            if let Some(tip) = info_tip {
                crate::resources_page::info(ui, theme, text, tip);
            }
        });
    if let Some(tip) = info_tip {
        ui.tooltip(&resp, tip);
    }
}

#[allow(clippy::too_many_arguments)]
fn show_slot1_pills(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    model: &CatalogModel,
    status: ModelStatus,
    job: Option<&Job>,
    pick: Option<Pick<'_>>,
    picks: &Picks<'_>,
    warning: Option<&Warning>,
    scale: f32,
) {
    let p = theme.palette;
    let mut count = 0usize;

    // Priority 1: Active / failure / PDD2 / hardware warning / recommendation / status.
    match status {
        ModelStatus::Working => {
            let label = job
                .filter(|j| j.total_bytes > 0)
                .map_or_else(
                    || cat::badge::WORKING_PLAIN.to_string(),
                    |j| {
                        let pct = ((100.0 * j.received_bytes as f64 / j.total_bytes as f64)
                            .min(100.0)) as u32;
                        tr!(cat::badge::WORKING, percent = pct).to_string()
                    },
                );
            let words = job.map(Job::words);
            draw_slot1_pill(
                ui,
                theme,
                &mut count,
                &label,
                p.primary,
                tint_over(p.highlight_tint, p.surface),
                p.primary.alpha(0.45),
                None,
                words.as_deref(),
                scale,
            );
            return;
        }
        ModelStatus::Unreadable => {
            let tip = cat::UNREADABLE.to_string();
            draw_slot1_pill(
                ui,
                theme,
                &mut count,
                &cat::badge::UNREADABLE.to_string(),
                p.state_failed,
                tint_over(p.failed_tint, p.surface),
                p.state_failed.alpha(0.45),
                None,
                Some(&tip),
                scale,
            );
            return;
        }
        _ => {}
    }

    if let Some(j) = job.filter(|j| j.phase == "failed") {
        let tip = j
            .error_words()
            .unwrap_or_else(|| j.words());
        draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &cat::badge::FAILED.to_string(),
            p.state_failed,
            tint_over(p.failed_tint, p.surface),
            p.state_failed.alpha(0.45),
            None,
            Some(&tip),
            scale,
        );
    }

    // PDD2 short-text constraint badge.
    if model.id == "irodori-v5-pdd2-q8" {
        let tip = dl::summary::IRODORI_V5_PDD2.to_string();
        draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &cat::badge::SHORT_TEXT.to_string(),
            p.state_warning,
            tint_over(p.warning_tint, p.surface),
            p.state_warning.alpha(0.40),
            None,
            Some(&tip),
            scale,
        );
    }

    // Hardware warning pill (takes precedence over recommendation badge when heavy).
    if let Some(w) = warning {
        let mut full_note = warning_words(w);
        if let Some(p_pick) = pick {
            full_note.push_str("\n\n");
            full_note.push_str(&picks.card_reason(p_pick));
        }
        let tip = format!(
            "{}\n\n{full_note}",
            cat::PERF_TOOLTIP_TITLE
        );
        let badge_label = cat::badge::PERF_CAUTION.to_string();
        let (_, resp) = ui
            .row()
            .h(18.0 * scale)
            .px(7.0 * scale)
            .gap(4.0 * scale)
            .items_center()
            .bg(tint_over(p.warning_tint, p.surface))
            .border(1.0, p.state_warning.alpha(0.45))
            .rounded_full()
            .children_with_response(|ui| {
                ui.icon(IconName::Warning)
                    .size(10.5 * scale)
                    .text_color(p.state_warning);
                ui.text(&badge_label)
                    .text_size(10.5 * scale)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.state_warning)
                    .truncate();
                crate::resources_page::info(
                    ui,
                    theme,
                    &cat::hardware_warning::BADGE.to_string(),
                    &full_note,
                );
            });
        ui.tooltip(&resp, &tip);
        count += 1;
    } else if let Some(pick) = pick {
        // Recommendation pill (separate from title, with reason tooltip).
        let (badge_key, title_key) = if model.target == "asr" && picks.listening.is_some() {
            if picks.only_for_listening(model) {
                (
                    cat::badge::RECOMMENDED_LISTENING,
                    cat::RECOMMENDED_TOOLTIP_TITLE_LISTENING,
                )
            } else {
                (
                    cat::badge::RECOMMENDED_MIC,
                    cat::RECOMMENDED_TOOLTIP_TITLE_MIC,
                )
            }
        } else {
            (cat::badge::RECOMMENDED, cat::RECOMMENDED_TOOLTIP_TITLE)
        };
        let reason = picks.card_reason(pick);
        let (_, quant) = split_model_name(model);
        let mut tip = format!("{}\n\n{reason}", title_key);
        if let Some(q) = quant {
            tip.push('\n');
            tip.push_str(&tr!(cat::RECOMMENDED_TOOLTIP_DEFAULT, quant = &q).to_string());
        }
        tip.push_str(&format!("\n\n{}", recommended::ADVICE));
        draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &badge_key.to_string(),
            p.primary,
            tint_over(p.highlight_tint, p.surface),
            p.primary.alpha(0.45),
            None,
            Some(&tip),
            scale,
        );
    }

    // Status pill (in use / downloaded).
    match status {
        ModelStatus::InUse => draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &cat::badge::IN_USE.to_string(),
            p.success,
            p.success.alpha(0.14),
            p.success.alpha(0.40),
            Some(IconName::Check),
            None,
            scale,
        ),
        ModelStatus::InUseMic => draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &cat::badge::IN_USE_MIC.to_string(),
            p.success,
            p.success.alpha(0.14),
            p.success.alpha(0.40),
            Some(IconName::Check),
            None,
            scale,
        ),
        ModelStatus::InUseSpeaker => draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &cat::badge::IN_USE_SPEAKER.to_string(),
            p.success,
            p.success.alpha(0.14),
            p.success.alpha(0.40),
            Some(IconName::Check),
            None,
            scale,
        ),
        ModelStatus::InUseBoth => draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &cat::badge::IN_USE_BOTH.to_string(),
            p.success,
            p.success.alpha(0.14),
            p.success.alpha(0.40),
            Some(IconName::Check),
            None,
            scale,
        ),
        ModelStatus::Ready | ModelStatus::Downloaded => draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &cat::badge::DOWNLOADED.to_string(),
            p.secondary_text,
            p.surface_elevated,
            p.border,
            None,
            None,
            scale,
        ),
        _ => {}
    }

    // Restriction badge (non-commercial / VOICEVOX character terms).
    if !model.restrictions.is_empty() && count < 2 {
        let non_commercial = model
            .restrictions
            .iter()
            .any(|r| r == "non_commercial");
        let label = if non_commercial {
            cat::badge::NON_COMMERCIAL.to_string()
        } else {
            cat::badge::TERMS_APPLY.to_string()
        };
        let tip = restriction_tooltip(model);
        draw_slot1_pill(
            ui,
            theme,
            &mut count,
            &label,
            p.state_warning,
            tint_over(p.warning_tint, p.surface),
            p.state_warning.alpha(0.40),
            None,
            Some(&tip),
            scale,
        );
    }
}

fn restriction_tooltip(model: &CatalogModel) -> String {
    let mut lines = Vec::new();
    for kind in &model.restrictions {
        let known = if super::RESTRICTIONS.contains(&kind.as_str()) {
            kind.as_str()
        } else {
            "other"
        };
        if let Some(title) = model.restriction_words(known, "title") {
            lines.push(title);
        }
    }
    if lines.is_empty() {
        model.license.clone()
    } else {
        lines.join("\n")
    }
}

fn show_quant_chip(ui: &mut Ui<'_>, theme: &SegalTheme, chip: &str, scale: f32) {
    let p = theme.palette;
    ui.row()
        .bg(p.canvas)
        .border(1.0, p.border)
        .rounded(4.0 * scale)
        .px(5.0 * scale)
        .py(1.0 * scale)
        .items_center()
        .children(|ui| {
            ui.text(chip)
                .mono()
                .text_size(10.5 * scale)
                .text_color(p.secondary_text);
        });
}

fn show_license_pill(ui: &mut Ui<'_>, theme: &SegalTheme, model: &CatalogModel, scale: f32) {
    if model.license.is_empty() {
        return;
    }
    let p = theme.palette;
    let restricted = !model.restrictions.is_empty() || !is_commercial_ok(model);
    let fg = if restricted {
        p.state_warning
    } else {
        p.secondary_text
    };
    let bg = if restricted {
        tint_over(p.warning_tint, p.surface)
    } else {
        p.canvas
    };
    let border = if restricted {
        p.state_warning.alpha(0.35)
    } else {
        p.border
    };
    let (_, resp) = ui
        .row()
        .max_w(136.0 * scale)
        .bg(bg)
        .border(1.0, border)
        .rounded(4.0 * scale)
        .px(6.0 * scale)
        .py(2.0 * scale)
        .items_center()
        .children_with_response(|ui| {
            ui.text(&model.license)
                .truncate()
                .text_size(10.5 * scale)
                .text_color(fg);
        });
    ui.tooltip(&resp, &model.license);
}

#[allow(clippy::too_many_arguments)]
fn show_card_actions(
    downloads: &ModelDownloads,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: Option<&Config>,
    link: Option<&CoreLink>,
    picks: &Picks<'_>,
    model: &CatalogModel,
    status: ModelStatus,
    job: Option<&Job>,
    files_changed: bool,
    action: &mut RowAction,
    stops: &mut dyn FnMut(&cpui::Response),
    compact_icon_only: bool,
    suppress_active_cancel: bool,
) {
    let busy = downloads.is_busy();
    let reviewable = matches!(status, ModelStatus::NotDownloaded | ModelStatus::Unreadable)
        || files_changed;
    if status == ModelStatus::Working {
        if suppress_active_cancel {
            return;
        }
        let cancelling = job.is_some_and(|j| j.phase == "cancelling");
        let off = link.is_none() || cancelling || downloads.cancellation.is_pending();
        let label = tr!(dl::CANCEL_NAMED, name = &model.name).to_string();
        let stop = ui.key(("card-cancel", &model.id), |ui| {
            ui.button(dl::CANCEL.to_string())
                .small()
                .outline()
                .disabled(off)
                .aria_label(&label)
                .response()
        });
        if !off {
            stops(&stop);
        }
        if stop.clicked() {
            action.cancel = Some(model.id.clone());
        }
        return;
    }

    if reviewable {
        let label = tr!(cat::REVIEW_NAMED, name = &model.name).to_string();
        let is_retry =
            status == ModelStatus::Unreadable || job.is_some_and(|j| j.phase == "failed");
        let open = ui.key(("card-review", &model.id), |ui| {
            let btn = if compact_icon_only {
                ui.button("")
                    .icon(IconName::Download)
                    .icon_only()
                    .tooltip(&label)
            } else {
                let words = if is_retry {
                    cat::action::RETRY
                } else {
                    cat::action::REVIEW
                };
                ui.button(words.to_string()).icon(IconName::Download)
            };
            btn.small().outline().disabled(busy).aria_label(&label).response()
        });
        if !busy {
            stops(&open);
        }
        if open.clicked() {
            action.review = Some(model.id.clone());
        }
        return;
    }

    if config.is_none() {
        return;
    }
    let target_busy =
        link.is_some_and(|l| l.backend().core().model_target_busy(&model.target));
    let can_apply = link.is_some_and(CoreLink::is_ready) && !busy && !target_busy;
    let busy_reason = target_busy.then(|| error_words("model_target_busy"));
    let show_apply_btn = |ui: &mut Ui<'_>, text: Key, primary: bool, label: &str| -> cpui::Response {
        let tip = match &busy_reason {
            Some(reason) => format!("{label}\n{reason}"),
            None => label.to_owned(),
        };
        // Disabled widgets cannot receive pointer hover events directly; wrap so hovering a
        // target_busy button still reveals why switching is blocked.
        let (btn, wrap) = ui.row().children_with_response(|ui| {
            let btn = ui.button(text.to_string()).small();
            let btn = if primary { btn.primary() } else { btn.outline() };
            let btn = btn.disabled(!can_apply).aria_label(label);
            let btn = match &busy_reason {
                Some(reason) => btn.aria_description(reason),
                None => btn.tooltip(&tip),
            };
            btn.response()
        });
        if busy_reason.is_some() {
            ui.tooltip(&wrap, &tip);
        }
        btn
    };
    if model.target == "asr" {
        let need_mic = !matches!(status, ModelStatus::InUseMic | ModelStatus::InUseBoth);
        let need_speaker = !matches!(status, ModelStatus::InUseSpeaker | ModelStatus::InUseBoth);
        if need_mic || need_speaker {
            let for_speaker = !need_mic || picks.only_for_listening(model);
            let both_needed = need_mic && need_speaker;
            ui.key(("card-use-asr", &model.id), |ui| {
                ui.row().gap(theme.spacing.xsmall).items_center().children(|ui| {
                    if need_mic {
                        let label = tr!(cat::use_for::MIC_NAMED, name = &model.name).to_string();
                        let text = if both_needed || compact_icon_only {
                            cat::action::MIC_SHORT
                        } else {
                            cat::action::MIC_USE
                        };
                        let btn = show_apply_btn(ui, text, !for_speaker, &label);
                        if can_apply {
                            stops(&btn);
                        }
                        if btn.clicked() && can_apply {
                            action.apply = Some((model.id.clone(), false));
                        }
                    }
                    if need_speaker {
                        let label = tr!(cat::use_for::SPEAKER_NAMED, name = &model.name).to_string();
                        let text = if both_needed || compact_icon_only {
                            cat::action::SPEAKER_SHORT
                        } else {
                            cat::action::SPEAKER_USE
                        };
                        let btn = show_apply_btn(ui, text, for_speaker, &label);
                        if can_apply {
                            stops(&btn);
                        }
                        if btn.clicked() && can_apply {
                            action.apply = Some((model.id.clone(), true));
                        }
                    }
                });
            });
        }
    } else if !status.is_in_use()
        && matches!(
            model.target.as_str(),
            "vad" | "diarization" | "japanese" | "multilingual"
        )
    {
        let label = tr!(cat::USE_NAMED, name = &model.name).to_string();
        let btn = ui.key(("card-use", &model.id), |ui| {
            show_apply_btn(ui, cat::action::USE_SHORT, true, &label)
        });
        if can_apply {
            stops(&btn);
        }
        if btn.clicked() && can_apply {
            action.apply = Some((model.id.clone(), false));
        }
    }
}

/// Renders Slot 4 (height = 28px * scale) at the foot of every card.
/// Returns a trigger `Response` when Slot 4 opens a popover (other quantizations or VOICEVOX voices).
#[allow(clippy::too_many_arguments)]
fn show_slot4_band(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    family: &ModelFamily<'_>,
    status: ModelStatus,
    job: Option<&Job>,
    apply_failure: Option<&str>,
    companion_err: Option<&str>,
    pinned_bar_shown: bool,
    scale: f32,
    stops: &mut dyn FnMut(&cpui::Response),
) -> Option<cpui::Response> {
    let p = theme.palette;
    let model = family.representative;
    let band_bg = p.canvas.alpha(0.55);

    // 1. Working: full-width horizontal progress bar + percentage.
    if status == ModelStatus::Working {
        let fraction = job
            .filter(|j| j.total_bytes > 0)
            .map(|j| (j.received_bytes as f32 / j.total_bytes as f32).clamp(0.0, 1.0));
        let pct_text = fraction.map_or_else(
            || "…".to_owned(),
            |f| format!("{:.0}%", (f * 100.0).min(100.0)),
        );
        ui.row()
            .w_fill()
            .h(SLOT4_HEIGHT * scale)
            .bg(band_bg)
            .border_t(1.0, p.border)
            .px(13.0 * scale)
            .gap(8.0 * scale)
            .items_center()
            .children(|ui| {
                let words = job.map(Job::words);
                draw_progress_bar(
                    ui,
                    theme,
                    fraction,
                    5.0 * scale,
                    words.as_deref(),
                    !pinned_bar_shown,
                );
                ui.text(&pct_text)
                    .text_size(11.0 * scale)
                    .text_color(p.primary)
                    .tabular_nums(true);
            });
        return None;
    }

    // 2. Failure / unreadable: soft red band (NO left colored bar) + 1-line summary + Details (i).
    let failed_job = job.filter(|j| j.phase == "failed");
    if status == ModelStatus::Unreadable
        || failed_job.is_some()
        || apply_failure.is_some()
        || companion_err.is_some()
    {
        let (summary, detail_tip) = if status == ModelStatus::Unreadable {
            let mut detail = cat::UNREADABLE.to_string();
            if let Some(err) = failed_job.and_then(Job::error_words) {
                detail = format!("{err}\n\n{detail}");
            }
            (cat::slot4::UNREADABLE_SUMMARY.to_string(), detail)
        } else if let Some(code) = apply_failure {
            let err = error_words(code);
            (err.clone(), err)
        } else if let Some(err) = companion_err {
            (err.to_owned(), err.to_owned())
        } else if let Some(j) = failed_job {
            let cause = j.error_words().unwrap_or_else(|| j.words());
            let mut detail = format!("{}: {cause}", j.words());
            if j.action == "download" && j.error_code.is_none() {
                detail.push_str(&format!("\n\n{}", dl::SETTINGS_UNCHANGED));
            }
            (cat::slot4::FAILED_SUMMARY.to_string(), detail)
        } else {
            (cat::slot4::FAILED_SUMMARY.to_string(), String::new())
        };
        let details_label = cat::slot4::DETAILS.to_string();
        let others = family.other_variants();
        let mut alt_trigger = None;
        ui.row()
            .w_fill()
            .h(SLOT4_HEIGHT * scale)
            .bg(tint_over(p.failed_tint, p.surface))
            .border_t(1.0, p.state_failed.alpha(0.35))
            .px(13.0 * scale)
            .gap(6.0 * scale)
            .items_center()
            .children(|ui| {
                ui.text(&summary)
                    .w_fill()
                    .truncate()
                    .text_size(11.0 * scale)
                    .text_color(p.state_failed);
                ui.row()
                    .gap(3.0 * scale)
                    .items_center()
                    .children(|ui| {
                        ui.text(&details_label)
                            .text_size(11.0 * scale)
                            .text_color(p.state_failed);
                        crate::resources_page::info(ui, theme, &details_label, &detail_tip);
                    });
                if !others.is_empty() {
                    let preview_labels: Vec<String> = others
                        .iter()
                        .take(3)
                        .map(|v| variant_label(v, &family.base_name))
                        .collect();
                    let preview = preview_labels.join(" / ");
                    let aria = tr!(
                        cat::slot4::OTHER_QUANTS,
                        count = others.len(),
                        preview = &preview
                    )
                    .to_string();
                    let short = format!("+{}", others.len());
                    let btn = ui
                        .button(&short)
                        .small()
                        .ghost()
                        .aria_label(&aria)
                        .tooltip(&aria)
                        .response();
                    stops(&btn);
                    alt_trigger = Some(btn);
                }
            });
        return alt_trigger;
    }

    // 3. Internal search hit (VOICEVOX character or non-rep quantization) -> highlight + popover trigger.
    let others = family.other_variants();
    if let Some(hit) = &family.internal_match {
        let trigger = ui.key(("slot4-hit", &family.key), |ui| {
            let (before, matched, after, suffix, aria) = match hit {
                InternalMatch::Voice {
                    name,
                    token,
                    other_count,
                } => {
                    let (b, m, a) = split_highlight(name, token);
                    let suf = if *other_count > 0 {
                        tr!(cat::slot4::MATCH_OTHERS_VOICES, count = *other_count).to_string()
                    } else {
                        String::new()
                    };
                    let aria = format!("{}{name}{suf}", cat::slot4::MATCH_PREFIX);
                    (b.to_owned(), m.to_owned(), a.to_owned(), suf, aria)
                }
                InternalMatch::Variant {
                    label,
                    size_bytes,
                    token,
                    other_count,
                    ..
                } => {
                    let (b, m, a) = split_highlight(label, token);
                    let sz = file_size(*size_bytes);
                    let suf = if *other_count > 0 {
                        tr!(
                            cat::slot4::MATCH_OTHERS_QUANTS,
                            size = &sz,
                            count = *other_count
                        )
                        .to_string()
                    } else {
                        tr!(cat::slot4::MATCH_QUANT_ONLY, size = &sz).to_string()
                    };
                    let aria = format!("{}{label}{suf}", cat::slot4::MATCH_PREFIX);
                    (b.to_owned(), m.to_owned(), a.to_owned(), suf, aria)
                }
            };
            slot4_clickable_strip(
                ui,
                theme,
                p.primary.alpha(0.10),
                p.primary.alpha(0.30),
                scale,
                &aria,
                |ui| {
                    ui.text(cat::slot4::MATCH_PREFIX.to_string())
                        .text_size(11.0 * scale)
                        .text_color(p.secondary_text);
                    ui.row().items_center().gap(0.0).children(|ui| {
                        if !before.is_empty() {
                            ui.text(&before)
                                .text_size(11.0 * scale)
                                .text_color(p.text);
                        }
                        if !matched.is_empty() {
                            ui.row()
                                .bg(p.primary.alpha(0.28))
                                .rounded(3.0 * scale)
                                .px(2.0 * scale)
                                .children(|ui| {
                                    ui.text(&matched)
                                        .text_size(11.0 * scale)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text);
                                });
                        }
                        if !after.is_empty() {
                            ui.text(&after)
                                .text_size(11.0 * scale)
                                .text_color(p.text);
                        }
                    });
                    if !suffix.is_empty() {
                        ui.text(&suffix)
                            .w_fill()
                            .truncate()
                            .text_size(11.0 * scale)
                            .text_color(p.secondary_text);
                    } else {
                        ui.spacer();
                    }
                    ui.icon(IconName::ChevronDown)
                        .size(12.0 * scale)
                        .text_color(p.secondary_text);
                },
            )
        });
        stops(&trigger);
        return Some(trigger);
    }

    // 4. Multi-quantization / multi-variant family -> interactive popover trigger.
    if !others.is_empty() {
        let labels: Vec<String> = others
            .iter()
            .take(2)
            .map(|v| variant_label(v, &family.base_name))
            .collect();
        let mut preview = labels.join(" · ");
        if others.len() > 2 {
            preview = tr!(cat::slot4::OTHER_QUANTS_MORE, preview = &preview).to_string();
        }
        let left_text = tr!(
            cat::slot4::OTHER_QUANTS,
            count = others.len(),
            preview = &preview
        )
        .to_string();
        let min_sz = family
            .min_other_bytes()
            .map(|b| tr!(cat::slot4::SIZE_FROM, size = file_size(b)).to_string())
            .unwrap_or_default();
        let trigger = ui.key(("slot4-quants", &family.key), |ui| {
            slot4_clickable_strip(
                ui,
                theme,
                band_bg,
                p.border,
                scale,
                &left_text,
                |ui| {
                    ui.text(&left_text)
                        .w_fill()
                        .truncate()
                        .text_size(11.0 * scale)
                        .text_color(p.secondary_text);
                    if !min_sz.is_empty() {
                        ui.text(&min_sz)
                            .text_size(11.0 * scale)
                            .text_color(p.description_text)
                            .tabular_nums(true);
                    }
                    ui.icon(IconName::ChevronDown)
                        .size(12.0 * scale)
                        .text_color(p.secondary_text);
                },
            )
        });
        stops(&trigger);
        return Some(trigger);
    }

    // 5. VOICEVOX voice pack -> interactive popover trigger showing included characters.
    if !model.voices.is_empty() {
        let sep = astarot_i18n::keys::companion::LIST_SEPARATOR.to_string();
        let names: Vec<&str> = model.voices.iter().take(2).map(|v| v.name.as_str()).collect();
        let mut preview = names.join(&sep);
        if model.voices.len() > 2 {
            preview = tr!(cat::slot4::OTHER_QUANTS_MORE, preview = &preview).to_string();
        }
        let left_text = tr!(
            cat::slot4::VOICES_SUMMARY,
            count = model.voices.len(),
            preview = &preview
        )
        .to_string();
        let trigger = ui.key(("slot4-voices", &family.key), |ui| {
            slot4_clickable_strip(
                ui,
                theme,
                band_bg,
                p.border,
                scale,
                &left_text,
                |ui| {
                    ui.text(&left_text)
                        .w_fill()
                        .truncate()
                        .text_size(11.0 * scale)
                        .text_color(p.secondary_text);
                    ui.icon(IconName::ChevronDown)
                        .size(12.0 * scale)
                        .text_color(p.secondary_text);
                },
            )
        });
        stops(&trigger);
        return Some(trigger);
    }

    // 6. Single-package model: quiet 1-line descriptor so every card stays balanced at 136px.
    let single_text = single_package_summary(model);
    ui.row()
        .w_fill()
        .h(SLOT4_HEIGHT * scale)
        .bg(band_bg)
        .border_t(1.0, p.border)
        .px(13.0 * scale)
        .items_center()
        .children(|ui| {
            ui.text(&single_text)
                .w_fill()
                .truncate()
                .text_size(11.0 * scale)
                .text_color(p.description_text);
        });
    None
}

fn slot4_clickable_strip(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    bg: Color,
    border_top: Color,
    scale: f32,
    aria_label: &str,
    content: impl FnOnce(&mut Ui<'_>),
) -> cpui::Response {
    let hover = theme.palette.secondary_hover.alpha(0.35);
    ui.stack()
        .w_fill()
        .h(SLOT4_HEIGHT * scale)
        .bg(bg)
        .border_t(1.0, border_top)
        .hover(|s| s.bg(hover))
        .children(|ui| {
            ui.row()
                .w_fill()
                .h(SLOT4_HEIGHT * scale)
                .px(13.0 * scale)
                .gap(4.0 * scale)
                .items_center()
                .children(content);
            ui.button("")
                .ghost()
                .small()
                .w_fill()
                .aria_label(aria_label)
                .response()
        })
}

fn single_package_summary(model: &CatalogModel) -> String {
    if model.id == "irodori-v5-pdd2-q8" {
        return cat::slot4::SINGLE_PDD2.to_string();
    }
    if model.target == "vad" {
        return cat::slot4::SINGLE_CPU.to_string();
    }
    if model.artifacts.len() == 2 {
        let files = format!("{} + {}", model.artifacts[0].0, model.artifacts[1].0);
        return tr!(cat::slot4::SINGLE_FILES, files = &files).to_string();
    }
    if model.artifacts.len() > 2 {
        return tr!(cat::slot4::SINGLE_FILE_COUNT, count = model.artifacts.len()).to_string();
    }
    cat::slot4::SINGLE_FILE.to_string()
}

fn show_variant_badges(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    warning: Option<&Warning>,
    status: ModelStatus,
    scale: f32,
) {
    let p = theme.palette;
    if let Some(w) = warning {
        let tip = warning_words(w);
        let (_, r) = ui
            .row()
            .bg(tint_over(p.warning_tint, p.surface))
            .rounded_full()
            .px(5.0 * scale)
            .py(1.0 * scale)
            .items_center()
            .children_with_response(|ui| {
                ui.icon(IconName::Warning)
                    .size(10.5 * scale)
                    .text_color(p.state_warning);
            });
        ui.tooltip(&r, &tip);
    }
    if status.is_in_use() {
        ui.text(cat::badge::IN_USE.to_string())
            .text_size(10.5 * scale)
            .text_color(p.success);
    } else if status.is_obtained() {
        ui.text(cat::badge::DOWNLOADED.to_string())
            .text_size(10.5 * scale)
            .text_color(p.secondary_text);
    }
}

fn variant_failure_reason(
    downloads: &ModelDownloads,
    model: &CatalogModel,
    status: ModelStatus,
    job: Option<&Job>,
) -> Option<String> {
    let failed_job = job.filter(|j| j.phase == "failed");
    let apply_failure = downloads
        .apply_results
        .values()
        .filter_map(|r| r.failure.as_ref())
        .find(|(id, _)| id == &model.id)
        .map(|(_, code)| error_words(code));
    let companion_err = downloads
        .companion_error
        .as_ref()
        .filter(|(id, _)| id == &model.id)
        .and_then(|_| downloads.companion_error());

    if status == ModelStatus::Unreadable {
        let base = cat::UNREADABLE.to_string();
        return Some(match failed_job.and_then(Job::error_words) {
            Some(err) => format!("{err} ({base})"),
            None => base,
        });
    }
    if let Some(err) = apply_failure {
        return Some(err);
    }
    if let Some(err) = companion_err {
        return Some(err);
    }
    failed_job.map(|j| j.error_words().unwrap_or_else(|| j.words()))
}

#[allow(clippy::too_many_arguments)]
fn show_variants_popover(
    downloads: &ModelDownloads,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: Option<&Config>,
    link: Option<&CoreLink>,
    picks: &Picks<'_>,
    family: &ModelFamily<'_>,
    others: &[&CatalogModel],
    action: &mut RowAction,
) {
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let p = theme.palette;
    let matched_id = match &family.internal_match {
        Some(InternalMatch::Variant { model_id, .. }) => Some(model_id.as_str()),
        _ => None,
    };
    ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
        ui.row().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
            ui.text(tr!(cat::slot4::OTHER_QUANTS_TITLE, name = &family.base_name).to_string())
                .w_fill()
                .truncate()
                .text_size(theme.typography.description)
                .font_weight(FontWeight::SEMIBOLD);
            ui.text(cat::slot4::OTHER_QUANTS_HINT.to_string())
                .text_size(11.0 * scale)
                .text_color(p.description_text);
        });
        for variant in others {
            let v_label = variant_label(variant, &family.base_name);
            let v_status = downloads.status_of(variant, config);
            let v_job = downloads.job(&variant.id);
            let v_warning = downloads.warning_of(variant);
            let v_files_changed = v_job.is_some_and(|j| {
                j.phase == "failed"
                    && matches!(
                        j.error_code.as_deref(),
                        Some("model_files_changed" | "model_not_downloaded")
                    )
            });
            let is_hit = matched_id == Some(variant.id.as_str());
            let row_bg = if is_hit {
                p.primary.alpha(0.14)
            } else {
                p.surface
            };
            let v_error = variant_failure_reason(downloads, variant, v_status, v_job);
            ui.key(("pop-variant", &variant.id), |ui| {
                ui.column()
                    .w_fill()
                    .bg(row_bg)
                    .border(
                        1.0,
                        if v_error.is_some() {
                            p.state_failed.alpha(0.45)
                        } else if is_hit {
                            p.primary.alpha(0.45)
                        } else {
                            p.border
                        },
                    )
                    .rounded(6.0 * scale)
                    .px(8.0 * scale)
                    .py(5.0 * scale)
                    .gap(3.0 * scale)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .gap(8.0 * scale)
                            .items_center()
                            .children(|ui| {
                                show_quant_chip(ui, theme, &v_label, scale);
                                ui.text(file_size(variant.total_bytes))
                                    .text_size(theme.typography.description)
                                    .text_color(p.secondary_text)
                                    .tabular_nums(true);
                                show_variant_badges(ui, theme, v_warning.as_ref(), v_status, scale);
                                ui.spacer();
                                let mut noop = |_: &cpui::Response| {};
                                show_card_actions(
                                    downloads,
                                    ui,
                                    theme,
                                    config,
                                    link,
                                    picks,
                                    variant,
                                    v_status,
                                    v_job,
                                    v_files_changed,
                                    action,
                                    &mut noop,
                                    true,
                                    false,
                                );
                            });
                        if let Some(err) = &v_error {
                            ui.text(err)
                                .w_fill()
                                .text_size(11.0 * scale)
                                .text_color(p.state_failed);
                        }
                    });
            });
        }
    });
}

fn show_voices_popover(ui: &mut Ui<'_>, theme: &SegalTheme, family: &ModelFamily<'_>) {
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let p = theme.palette;
    let model = family.representative;
    let matched_voice = match &family.internal_match {
        Some(InternalMatch::Voice { name, .. }) => Some(name.as_str()),
        _ => None,
    };
    ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
        ui.text(
            tr!(
                cat::slot4::VOICES_TITLE,
                name = &family.base_name,
                count = model.voices.len()
            )
            .to_string(),
        )
        .text_size(theme.typography.description)
        .font_weight(FontWeight::SEMIBOLD);
        for voice in &model.voices {
            let is_hit = matched_voice == Some(voice.name.as_str());
            ui.row()
                .w_fill()
                .bg(if is_hit { p.primary.alpha(0.14) } else { p.surface })
                .border(1.0, if is_hit { p.primary.alpha(0.45) } else { p.border })
                .rounded(6.0 * scale)
                .px(8.0 * scale)
                .py(4.0 * scale)
                .gap(6.0 * scale)
                .items_center()
                .children(|ui| {
                    ui.text(&voice.name)
                        .w_fill()
                        .text_size(theme.typography.description)
                        .font_weight(if is_hit {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        });
                    if !voice.restrictions.is_empty() {
                        let tip: String = voice
                            .restrictions
                            .iter()
                            .filter_map(|kind| model.restriction_words(kind, "title"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        let (_, r) = ui
                            .row()
                            .bg(tint_over(p.warning_tint, p.surface))
                            .rounded_full()
                            .px(6.0 * scale)
                            .py(1.0 * scale)
                            .children_with_response(|ui| {
                                ui.text(cat::slot4::VOICE_TERMS_MARK.to_string())
                                    .text_size(10.5 * scale)
                                    .text_color(p.state_warning);
                            });
                        if !tip.is_empty() {
                            ui.tooltip(&r, &tip);
                        }
                    }
                });
        }
    });
}

/// Fixed column header for Comparison List mode.
fn show_list_header(ui: &mut Ui<'_>, theme: &SegalTheme, scale: f32) {
    let p = theme.palette;
    let sz = theme.typography.description;
    ui.row()
        .w_fill()
        .pl(theme.spacing.small)
        .pr(theme.spacing.small * 2.0)
        .py(4.0 * scale)
        .border_b(1.0, p.border)
        .gap(8.0 * scale)
        .items_center()
        .children(|ui| {
            ui.text(cat::COMPARE_NAME.to_string())
                .w_fill()
                .text_size(sz)
                .text_color(p.secondary_text);
            ui.text(cat::COMPARE_LICENSE.to_string())
                .w(126.0 * scale)
                .text_size(sz)
                .text_color(p.secondary_text);
            ui.text(cat::COMPARE_SIZE.to_string())
                .w(96.0 * scale)
                .text_size(sz)
                .text_color(p.secondary_text);
            ui.text(cat::COMPARE_STATUS.to_string())
                .w(116.0 * scale)
                .text_size(sz)
                .text_color(p.secondary_text);
            ui.row()
                .w(118.0 * scale)
                .justify_end()
                .children(|ui| {
                    ui.text(cat::COMPARE_ACTION.to_string())
                        .text_size(sz)
                        .text_color(p.secondary_text);
                });
        });
}

/// Draws one family row in Comparison List mode, with expandable sub-rows for other variants/voices.
#[allow(clippy::too_many_arguments)]
fn show_list_row(
    downloads: &ModelDownloads,
    expanded_list_rows: &mut BTreeSet<String>,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: Option<&Config>,
    link: Option<&CoreLink>,
    picks: &Picks<'_>,
    family: &ModelFamily<'_>,
    max_bytes: u64,
    avail_w: f32,
    pinned_bar_shown: bool,
    action: &mut RowAction,
    stops: &mut dyn FnMut(&cpui::Response),
) -> (cpui::Response, Option<cpui::Response>, bool) {
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let p = theme.palette;
    let wide = avail_w >= 580.0 * scale;
    let model = family.representative;
    let job = downloads.job(&model.id);
    let status = downloads.status_of(model, config);
    let warning = downloads.warning_of(model);
    let target_has_downloaded = downloads
        .models
        .iter()
        .any(|other| other.target == model.target && downloads.is_downloaded(&other.id));
    let pick = picks.for_model(model).filter(|_| !target_has_downloaded);
    let files_changed = job.is_some_and(|j| {
        j.phase == "failed"
            && matches!(
                j.error_code.as_deref(),
                Some("model_files_changed" | "model_not_downloaded")
            )
    });
    let others = family.other_variants();
    let expandable_count = if !others.is_empty() {
        others.len()
    } else {
        model.voices.len()
    };
    let expanded = expanded_list_rows.contains(&family.key);
    let mut toggle_expand = false;
    let mut focused = None;
    let mut track_stop = |resp: &cpui::Response| {
        if resp.focused() {
            focused = Some(*resp);
        }
        stops(resp);
    };

    let (_, row_resp) = ui
        .column()
        .w_fill()
        .border_b(1.0, p.border)
        .py(6.0 * scale)
        .px(theme.spacing.small)
        .gap(4.0 * scale)
        .children_with_response(|ui| {
            let main_line = if wide {
                ui.row().w_fill().items_center().gap(8.0 * scale)
            } else {
                ui.column().w_fill().gap(4.0 * scale)
            };
            main_line.children(|ui| {
                // Col 1: dot + model name + quant chip + expand toggle.
                ui.row()
                    .w_fill()
                    .items_center()
                    .gap(6.0 * scale)
                    .children(|ui| {
                        draw_dot(ui, 6.0 * scale, family.category.dot_color(theme));
                        ui.text(&family.base_name)
                            .truncate()
                            .text_size(13.0 * scale)
                            .font_weight(FontWeight::SEMIBOLD)
                            .tooltip(&model.name);
                        if let Some(chip) = &family.quant_chip {
                            show_quant_chip(ui, theme, chip, scale);
                        }
                        if expandable_count > 0 {
                            let icon = if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            };
                            let label = format!("+{expandable_count}");
                            let btn = ui
                                .button(&label)
                                .icon(icon)
                                .small()
                                .ghost()
                                .response();
                            track_stop(&btn);
                            if btn.clicked() {
                                toggle_expand = true;
                            }
                        }
                    });

                // Col 2: license.
                let lic_box = if wide {
                    ui.row().w(126.0 * scale).items_center()
                } else {
                    ui.row().items_center()
                };
                lic_box.children(|ui| {
                    show_license_pill(ui, theme, model, scale);
                });

                // Col 3: size + relative bar.
                let fraction = (model.total_bytes as f32 / max_bytes as f32).clamp(0.0, 1.0);
                let sz_col = if wide {
                    ui.column().w(96.0 * scale).gap(3.0 * scale)
                } else {
                    ui.column().w_fill().gap(3.0 * scale)
                };
                sz_col.children(|ui| {
                    ui.text(file_size(model.total_bytes))
                        .text_size(theme.typography.description)
                        .tabular_nums(true);
                    ui.canvas(Sizing::FILL, 4.0 * scale)
                        .pointer_events_none()
                        .paint(move |draw| {
                            let (w, h) = draw.size();
                            let color = if fraction < 0.4 {
                                p.state_active
                            } else if fraction < 0.95 {
                                p.primary
                            } else {
                                p.state_warning
                            };
                            draw.rounded(Rect::new(0.0, 0.0, w, h), 2.0, p.track);
                            draw.rounded(Rect::new(0.0, 0.0, fraction * w, h), 2.0, color);
                        });
                });

                // Col 4: status / recommendation / warning pill.
                let st_box = if wide {
                    ui.row().w(116.0 * scale).items_center().gap(4.0 * scale)
                } else {
                    ui.row().items_center().gap(4.0 * scale)
                };
                st_box.children(|ui| {
                    show_slot1_pills(
                        ui,
                        theme,
                        model,
                        status,
                        job,
                        pick,
                        picks,
                        warning.as_ref(),
                        scale,
                    );
                });

                // Col 5: right-aligned action.
                let act_box = if wide {
                    ui.row().w(118.0 * scale).items_center().justify_end()
                } else {
                    ui.row().w_fill().items_center().justify_end()
                };
                act_box.children(|ui| {
                    show_card_actions(
                        downloads,
                        ui,
                        theme,
                        config,
                        link,
                        picks,
                        model,
                        status,
                        job,
                        files_changed,
                        action,
                        &mut track_stop,
                        false,
                        pinned_bar_shown,
                    );
                });
            });

            // Working progress bar underneath list row.
            if status == ModelStatus::Working {
                let fraction = job
                    .filter(|j| j.total_bytes > 0)
                    .map(|j| (j.received_bytes as f32 / j.total_bytes as f32).clamp(0.0, 1.0));
                let words = job.map(Job::words);
                draw_progress_bar(
                    ui,
                    theme,
                    fraction,
                    4.0 * scale,
                    words.as_deref(),
                    !pinned_bar_shown,
                );
            }

            // Failure readout for representative row (download/unreadable, apply_results, companion VAD).
            if let Some(err) = variant_failure_reason(downloads, model, status, job) {
                ui.text(err)
                    .w_fill()
                    .text_size(11.0 * scale)
                    .text_color(p.state_failed);
            }

            // Expanded sub-rows (other quantizations or VOICEVOX voices).
            if expanded && !others.is_empty() {
                ui.column()
                    .w_fill()
                    .pl(18.0 * scale)
                    .pt(4.0 * scale)
                    .gap(4.0 * scale)
                    .children(|ui| {
                        for variant in &others {
                            let v_label = variant_label(variant, &family.base_name);
                            let v_status = downloads.status_of(variant, config);
                            let v_job = downloads.job(&variant.id);
                            let v_warning = downloads.warning_of(variant);
                            let v_files_changed = v_job.is_some_and(|j| {
                                j.phase == "failed"
                                    && matches!(
                                        j.error_code.as_deref(),
                                        Some("model_files_changed" | "model_not_downloaded")
                                    )
                            });
                            let v_error = variant_failure_reason(downloads, variant, v_status, v_job);
                            ui.column().w_fill().gap(2.0 * scale).children(|ui| {
                                ui.row()
                                    .w_fill()
                                    .items_center()
                                    .gap(8.0 * scale)
                                    .children(|ui| {
                                        ui.text("└")
                                            .text_size(theme.typography.description)
                                            .text_color(p.description_text);
                                        show_quant_chip(ui, theme, &v_label, scale);
                                        ui.text(file_size(variant.total_bytes))
                                            .text_size(theme.typography.description)
                                            .text_color(p.secondary_text)
                                            .tabular_nums(true);
                                        show_variant_badges(ui, theme, v_warning.as_ref(), v_status, scale);
                                        ui.spacer();
                                        show_card_actions(
                                            downloads,
                                            ui,
                                            theme,
                                            config,
                                            link,
                                            picks,
                                            variant,
                                            v_status,
                                            v_job,
                                            v_files_changed,
                                            action,
                                            &mut track_stop,
                                            true,
                                            false,
                                        );
                                    });
                                if let Some(err) = &v_error {
                                    ui.text(err)
                                        .w_fill()
                                        .ml(14.0 * scale)
                                        .text_size(11.0 * scale)
                                        .text_color(p.state_failed);
                                }
                            });
                        }
                    });
            } else if expanded && !model.voices.is_empty() {
                let sep = astarot_i18n::keys::companion::LIST_SEPARATOR.to_string();
                let all_names: Vec<String> = model
                    .voices
                    .iter()
                    .map(|v| {
                        if v.restrictions.is_empty() {
                            v.name.clone()
                        } else {
                            format!("{} ({})", v.name, cat::slot4::VOICE_TERMS_MARK)
                        }
                    })
                    .collect();
                ui.row()
                    .w_fill()
                    .pl(18.0 * scale)
                    .pt(2.0 * scale)
                    .gap(6.0 * scale)
                    .children(|ui| {
                        ui.text(format!(
                            "└ {} {}",
                            cat::LIST_VOICES,
                            all_names.join(&sep)
                        ))
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(p.secondary_text);
                    });
            }
        });

    if toggle_expand {
        if expanded {
            expanded_list_rows.remove(&family.key);
        } else {
            expanded_list_rows.insert(family.key.clone());
        }
        ui.request_repaint();
    }

    (row_resp, focused, false)
}

fn draw_dot(ui: &mut Ui<'_>, diameter: f32, color: Color) {
    ui.canvas(diameter, diameter)
        .pointer_events_none()
        .paint(move |draw| {
            let (w, h) = draw.size();
            let r = w.min(h) * 0.5;
            draw.rounded(Rect::new(0.0, 0.0, w, h), r, color);
        });
}

fn draw_progress_bar(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    fraction: Option<f32>,
    height: f32,
    description: Option<&str>,
    expose_role: bool,
) {
    let p = theme.palette;
    let label = dl::PROGRESS.to_string();
    let frac = fraction.unwrap_or(0.35);
    let mut canvas = ui.canvas(Sizing::FILL, height);
    if expose_role {
        canvas = canvas.aria_role(Role::ProgressIndicator).aria_label(&label);
        if let Some(desc) = description {
            canvas = canvas.aria_description(desc);
        }
    } else {
        canvas = canvas.pointer_events_none();
    }
    canvas.paint(move |draw| {
        let (w, h) = draw.size();
        let r = h * 0.5;
        draw.rounded(Rect::new(0.0, 0.0, w, h), r, p.track);
        draw.rounded(Rect::new(0.0, 0.0, (w * frac).max(h), h), r, p.primary);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn real_catalog() -> ModelDownloads {
        let payload: Value =
            serde_json::from_str(include_str!("../../../../tests/contracts/core_payloads.json"))
                .unwrap();
        let catalog = payload["answers"]["/get/data/model_download_catalog"].clone();
        let mut dl = ModelDownloads::new();
        dl.set_for_test(&catalog, &json!({}));
        dl
    }

    #[test]
    fn real_catalog_groups_quantizations_into_families() {
        let dl = real_catalog();
        let picks = dl.recommendations(None);
        let families = build_families(&dl, None, &picks);
        // 108 files in core_payloads.json collapse to 60 families (12 ASR, 7 JP TTS, 2 Multi TTS,
        // 1 RVC, 2 Translation, 26 VOICEVOX, 10 Other).
        assert_eq!(dl.models().len(), 108);
        assert_eq!(families.len(), 60);
        let count_cat = |c: CatalogCategory| families.iter().filter(|f| f.category == c).count();
        assert_eq!(count_cat(CatalogCategory::Asr), 12);
        assert_eq!(count_cat(CatalogCategory::JapaneseTts), 7);
        assert_eq!(count_cat(CatalogCategory::MultilingualTts), 2);
        assert_eq!(count_cat(CatalogCategory::Rvc), 1);
        assert_eq!(count_cat(CatalogCategory::Translation), 2);
        assert_eq!(count_cat(CatalogCategory::Voicevox), 26);
        assert_eq!(count_cat(CatalogCategory::Other), 10);

        // Translation picks the smaller default variant first (M2M100 418M, NLLB-200 600M).
        let m2m = families.iter().find(|f| f.key == "translation:m2m100").unwrap();
        assert_eq!(m2m.representative.id, "m2m100-418m-onnx-int8");
        assert_eq!(m2m.variants.len(), 2);
        let nllb = families.iter().find(|f| f.key == "translation:nllb-200").unwrap();
        assert_eq!(nllb.representative.id, "nllb-200-distilled-600m-onnx-int8");
        assert_eq!(nllb.variants.len(), 2);
    }

    #[test]
    fn representative_prioritizes_working_then_in_use_then_recommended_then_obtained() {
        let mut dl = real_catalog();
        // Qwen3-ASR 0.6B default is q8_0; downloading q4_k promotes q4_k to representative.
        dl.apply_state(&json!({
            "jobs": {
                "qwen3-asr-06b-q4": { "job_id": "j1", "action": "download", "phase": "downloading", "received_bytes": 100, "total_bytes": 1000 }
            }
        }));
        let picks = dl.recommendations(None);
        let families = build_families(&dl, None, &picks);
        let qwen = families.iter().find(|f| f.key == "asr:qwen3-asr-0.6b").unwrap();
        assert_eq!(qwen.representative.id, "qwen3-asr-06b-q4");

        // Downloaded q6_k (not working) promotes q6_k over default q8_0 when neither is recommended.
        dl.apply_state(&json!({
            "jobs": {},
            "downloaded": { "reazonspeech-v2-q6": { "model": "reazon_q6.gguf" } }
        }));
        let picks = dl.recommendations(None);
        let families = build_families(&dl, None, &picks);
        let reazon = families.iter().find(|f| f.key == "asr:reazonspeech-v2").unwrap();
        assert_eq!(reazon.representative.id, "reazonspeech-v2-q6");
    }

    #[test]
    fn search_finds_voicevox_characters_and_internal_quantizations_with_nfkc() {
        let dl = real_catalog();
        let picks = dl.recommendations(None);
        let families = build_families(&dl, None, &picks);

        // Search VOICEVOX character "ずんだ".
        let mut state = CatalogViewState {
            query: "ずんだ".into(),
            ..Default::default()
        };
        let (_, hits) = filter_families(&dl, None, &picks, families.clone(), &state);
        assert!(hits.iter().any(|f| f.representative.id == "voicevox-vvm-0"));
        let pack0 = hits.iter().find(|f| f.representative.id == "voicevox-vvm-0").unwrap();
        assert!(matches!(
            &pack0.internal_match,
            Some(InternalMatch::Voice { name, .. }) if name == "ずんだもん"
        ));

        // Full-width NFKC search "Ｑ４" finds Q4_K internal quantizations.
        state.query = "Ｑ４".into();
        let (_, q4_hits) = filter_families(&dl, None, &picks, families.clone(), &state);
        assert!(!q4_hits.is_empty());
        let qwen = q4_hits.iter().find(|f| f.key == "asr:qwen3-asr-0.6b").unwrap();
        assert!(matches!(
            &qwen.internal_match,
            Some(InternalMatch::Variant { label, .. }) if label == "Q4_K"
        ));
    }

    #[test]
    fn layer2_tags_combine_with_and_logic() {
        let dl = real_catalog();
        let picks = dl.recommendations(None);
        let families = build_families(&dl, None, &picks);
        let mut state = CatalogViewState::default();
        state.tags.insert(CatalogTag::CommercialOk);
        state.tags.insert(CatalogTag::Lightweight);
        state.tags.insert(CatalogTag::AutoLanguage);
        let (_, hits) = filter_families(&dl, None, &picks, families, &state);
        assert!(!hits.is_empty());
        for f in &hits {
            assert!(is_commercial_ok(f.representative));
            assert!(f.variants.iter().any(|m| m.total_bytes < LIGHTWEIGHT_BYTES));
            assert!(f.variants.iter().any(|m| m.detects));
        }
    }

    #[test]
    fn fits_pc_requires_completed_hardware_measurement() {
        let mut dl = real_catalog();
        let mut state = CatalogViewState::default();
        state.tags.insert(CatalogTag::FitsPc);

        // Unmeasured hardware must NOT match FitsPc.
        {
            let picks = dl.recommendations(None);
            let families = build_families(&dl, None, &picks);
            let (_, unmeasured_hits) = filter_families(&dl, None, &picks, families, &state);
            assert!(unmeasured_hits.is_empty(), "unmeasured hardware must not match FitsPc");
        }

        // Measured GPU with 16 GiB VRAM matches models with known memory requirements that fit.
        dl.set_hardware_for_test(&json!({
            "phase": "ready",
            "devices": [
                { "kind": "gpu", "name": "GPU0", "description": "RTX 4080", "memory_total": 16_000_000_000u64 },
                { "kind": "cpu", "name": "CPU0", "description": "CPU", "memory_total": 32_000_000_000u64 }
            ]
        }));
        let picks = dl.recommendations(None);
        let families = build_families(&dl, None, &picks);
        let (_, measured_hits) = filter_families(&dl, None, &picks, families, &state);
        assert!(!measured_hits.is_empty(), "measured 16 GiB GPU should match fitting models");
    }

    #[test]
    fn multi_token_search_highlights_variant_matching_all_remaining_tokens() {
        let dl = real_catalog();
        let picks = dl.recommendations(None);
        let families = build_families(&dl, None, &picks);

        // On Qwen3-ASR 0.6B (rep Q8_0, others Q6_K and Q4_K), searching "Q4 _K" must highlight
        // Q4_K (matches both tokens) rather than Q6_K (which only matches "_K").
        let state = CatalogViewState {
            query: "Q4 _K".into(),
            ..Default::default()
        };
        let (_, hits) = filter_families(&dl, None, &picks, families, &state);
        let qwen = hits.iter().find(|f| f.key == "asr:qwen3-asr-0.6b").unwrap();
        assert!(matches!(
            &qwen.internal_match,
            Some(InternalMatch::Variant { label, .. }) if label == "Q4_K"
        ));
    }
}
