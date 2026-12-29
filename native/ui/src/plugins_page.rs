//! The dedicated Plugins page in Settings (`PageId::Plugins`).
//!
//! Registering, listing, inspecting status, updating, removing and installing the bundled example
//! all live here (ADR-023, Decision 2). Permission is asked once before anything is copied, with
//! every declared node name and functional type listed in the dialog (Decision 3).
//!
//! Listing and SHA-256 verification run on a background thread so the UI thread never blocks on
//! disk I/O or hashing. Leaving the page invalidates the revisit flag so returning to the page
//! reloads once and resumes any pending old-copy cleanup.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::controller::Core;
use astarot_core::plugin::{
    ARCHIVE_EXTENSION, Candidate, CatalogSnapshot, Entry, ExternalCatalogSource,
    InstalledPluginAdvisory, Installation, OFFICIAL_PACKAGE_HOSTS, OFFICIAL_REGISTRY_PUBLIC_KEY,
    OfferSourceKind, OfficialRegistryCheckResult, OfficialRegistryError, PluginCancel,
    PluginCatalogError, PluginDownloadRequest, PluginFetcher, PluginOffer, PublicSsrfSafeFetcher,
    Refusal, RevocationSeverity,
};
use astarot_i18n::keys::node_graph::stage2 as t;
use astarot_i18n::tr;
use astarot_platform::{DialogKey, DialogOutcome, DialogService, FileFilter, PickKind, PickRequest};
use cpui::{FontWeight, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, dialog, setting_group, status_readout};

use crate::node_graph::catalog::{
    PluginConsent, plugin_declared_action_lines, plugin_declared_capabilities_line,
    plugin_declared_node_lines, show_plugin_consent_body,
};
use crate::settings_frame::{PageUi, sections};

/// Modal dialog key for confirming registration, update, or legacy copy permission.
pub const CONSENT_DIALOG: &str = "plugins-consent";
const PICKER_KEY: &str = "settings-plugins";
const EXAMPLE_ID: &str = "org.astarot.prefix";
const FAILED_RETRY_INTERVAL: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

type LoadOutput = io::Result<(
    Vec<Entry>,
    HashMap<String, Result<(), Refusal>>,
    Vec<ExternalCatalogSource>,
    HashMap<String, InstalledPluginAdvisory>,
    bool,
)>;
type RefreshOutput = (String, Result<CatalogSnapshot, PluginCatalogError>);
type OfficialCheckOutput = Result<OfficialRegistryCheckResult, OfficialRegistryError>;
type DownloadOutput = (bool, Result<Installation, PluginCatalogError>);

/// Change committed by [`PluginsPage`] that the node graph workspace should synchronize with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginsEvent {
    Registered(Entry),
    Updated {
        entry: Entry,
        cleanup_error: Option<ErrorKind>,
    },
    Allowed(Entry),
    Removed(Entry),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickerMode {
    Package,
    Folder,
}

#[derive(Debug, Clone)]
struct PendingPluginConsent {
    asked: PluginConsent,
    checks: Vec<bool>,
}

#[derive(Debug, Default)]
enum ListState {
    /// No completed load yet; the next poll starts one asynchronously.
    #[default]
    Unloaded,
    /// Last load succeeded with these registered entries and their verification status.
    Loaded {
        entries: Vec<Entry>,
        statuses: HashMap<String, Result<(), Refusal>>,
        external_catalogs: Vec<ExternalCatalogSource>,
        advisories: HashMap<String, InstalledPluginAdvisory>,
        official_metadata_expired: bool,
    },
    /// Last load failed (e.g. unreadable `registry.json`), kept distinct from an empty list.
    Failed { at: Instant },
}

/// State of the Plugins management page in Settings.
pub struct PluginsPage {
    region: String,
    media: HashMap<String, astarot_core::plugin::stream::DisplaySession>,
    state: ListState,
    generation: u64,
    loading: Option<(u64, std::thread::JoinHandle<LoadOutput>)>,
    /// True while `PageId::Plugins` is the active page; leaving flips it to false and requests
    /// one fresh reload on the next visit.
    in_page: bool,
    needs_revisit_reload: bool,
    picker: Option<(PickerMode, Option<Entry>)>,
    pending_consent: Option<PendingPluginConsent>,
    deleting: Option<Entry>,
    notice: Option<(ReadoutTone, String)>,
    events: Vec<PluginsEvent>,
    catalog_name_input: String,
    catalog_url_input: String,
    catalog_form: bool,
    catalog_snapshots: HashMap<String, CatalogSnapshot>,
    catalog_refresh: Option<(String, PluginCancel, std::thread::JoinHandle<RefreshOutput>)>,
    official_result: Option<OfficialRegistryCheckResult>,
    official_check: Option<(PluginCancel, std::thread::JoinHandle<OfficialCheckOutput>)>,
    official_public_key: String,
    active_download: Option<(PluginCancel, std::thread::JoinHandle<DownloadOutput>)>,
    fetcher: Arc<dyn PluginFetcher>,
}

impl std::fmt::Debug for PluginsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginsPage")
            .field("state", &self.state)
            .field("generation", &self.generation)
            .field("in_page", &self.in_page)
            .field("catalog_snapshots", &self.catalog_snapshots.len())
            .field("downloading", &self.active_download.is_some())
            .finish()
    }
}

impl Default for PluginsPage {
    fn default() -> Self {
        Self {
            region: String::new(),
            media: HashMap::new(),
            state: ListState::default(),
            generation: 0,
            loading: None,
            in_page: false,
            needs_revisit_reload: false,
            picker: None,
            pending_consent: None,
            deleting: None,
            notice: None,
            events: Vec::new(),
            catalog_name_input: String::new(),
            catalog_url_input: String::new(),
            catalog_form: false,
            catalog_snapshots: HashMap::new(),
            catalog_refresh: None,
            official_result: None,
            official_check: None,
            official_public_key: OFFICIAL_REGISTRY_PUBLIC_KEY.to_owned(),
            active_download: None,
            fetcher: Arc::new(PublicSsrfSafeFetcher),
        }
    }
}

impl PluginsPage {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub(crate) fn with_fetcher(fetcher: Arc<dyn PluginFetcher>) -> Self {
        Self {
            fetcher,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(crate) fn with_fetcher_and_key(fetcher: Arc<dyn PluginFetcher>, public_key: String) -> Self {
        Self {
            fetcher,
            official_public_key: public_key,
            ..Self::default()
        }
    }

    /// Invalidates the cached list so the next frame reloads asynchronously from the core.
    pub fn refresh(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.state = ListState::Unloaded;
        self.needs_revisit_reload = false;
    }

    /// Whether a background listing/verification scan, catalog refresh, official check, or download is running.
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
            || self.catalog_refresh.is_some()
            || self.official_check.is_some()
            || self.active_download.is_some()
    }

    pub(crate) fn menu_count(&mut self, ui: &mut Ui<'_>, core: Option<&Arc<Core>>) -> usize {
        let count = self.registered_count(core);
        // Only the listing can update the menu here. The page collects catalog
        // and download results in show(), and schedules its own frames there.
        if self.loading.is_some() {
            ui.request_repaint_after(POLL_INTERVAL);
        }
        count
    }

    /// Number of currently registered plugins, for the Settings menu summary.
    /// Never blocks the UI thread: kicks off an asynchronous scan when needed.
    pub fn registered_count(&mut self, core: Option<&Arc<Core>>) -> usize {
        self.poll_load();
        if let Some(core) = core
            && self.loading.is_none()
        {
            let should_load = match self.state {
                ListState::Unloaded => true,
                ListState::Failed { at } => at.elapsed() >= FAILED_RETRY_INTERVAL,
                ListState::Loaded { .. } => false,
            };
            if should_load {
                self.start_load(core);
            }
        }
        match &self.state {
            ListState::Loaded { entries, .. } => entries.len(),
            ListState::Unloaded | ListState::Failed { .. } => 0,
        }
    }

    /// Drains committed plugin events so `SettingsApp` can synchronize open workflows.
    pub fn take_events(&mut self) -> Vec<PluginsEvent> {
        std::mem::take(&mut self.events)
    }

    /// Whether the page currently has a consent confirmation pending.
    pub fn has_pending_consent(&self) -> bool {
        self.pending_consent.is_some()
    }

    /// Resets transient confirmation state when leaving the page and marks the list to reload
    /// once when the user revisits (so pending old-copy cleanup in `registry::list` resumes).
    pub fn left(&mut self) {
        self.media.clear();
        self.region.clear();
        self.deleting = None;
        if std::mem::take(&mut self.in_page) {
            self.needs_revisit_reload = true;
        }
    }

    fn poll_load(&mut self) -> bool {
        let finished = self
            .loading
            .as_ref()
            .is_some_and(|(_, job)| job.is_finished());
        if !finished {
            return false;
        }
        let (job_gen, job) = self.loading.take().unwrap();
        if job_gen != self.generation {
            return true;
        }
        match job.join() {
            Ok(Ok((entries, statuses, external_catalogs, advisories, official_metadata_expired))) => {
                self.state = ListState::Loaded {
                    entries,
                    statuses,
                    external_catalogs,
                    advisories,
                    official_metadata_expired,
                };
            }
            Ok(Err(_)) | Err(_) => {
                self.state = ListState::Failed { at: Instant::now() };
            }
        }
        true
    }

    fn poll_catalog_jobs(&mut self, core: Option<&Arc<Core>>) -> bool {
        let mut changed = false;
        if self
            .official_check
            .as_ref()
            .is_some_and(|(_, h)| h.is_finished())
        {
            let (_cancel, handle) = self.official_check.take().unwrap();
            match handle.join() {
                Ok(Ok(result)) => {
                    self.official_result = Some(result);
                    self.notice = None;
                    if let Some(core) = core {
                        self.start_load(core);
                    }
                }
                Ok(Err(OfficialRegistryError::Cancelled)) => {}
                Ok(Err(err)) => {
                    self.notice = Some((
                        ReadoutTone::Warning,
                        tr!(t::PLUGIN_OFFICIAL_CHECK_FAILED, code = err.code()).to_string(),
                    ));
                }
                Err(_) => {
                    self.notice = Some((
                        ReadoutTone::Warning,
                        tr!(
                            t::PLUGIN_OFFICIAL_CHECK_FAILED,
                            code = "official_registry_network_error"
                        )
                        .to_string(),
                    ));
                }
            }
            changed = true;
        }
        if self
            .catalog_refresh
            .as_ref()
            .is_some_and(|(_, _, h)| h.is_finished())
        {
            let (_id, _cancel, handle) = self.catalog_refresh.take().unwrap();
            match handle.join() {
                Ok((cat_id, Ok(snapshot))) => {
                    self.catalog_snapshots.insert(cat_id, snapshot);
                    self.notice = None;
                }
                Ok((_, Err(PluginCatalogError::Cancelled))) => {}
                Ok((_, Err(_))) | Err(_) => {
                    self.notice = Some((
                        ReadoutTone::Warning,
                        t::PLUGIN_CATALOG_FETCH_FAILED.to_string(),
                    ));
                }
            }
            changed = true;
        }
        if self
            .active_download
            .as_ref()
            .is_some_and(|(_, h)| h.is_finished())
        {
            let (_cancel, handle) = self.active_download.take().unwrap();
            match handle.join() {
                Ok((is_update, Ok(installed))) => {
                    self.upsert_cached_entry(installed.entry.clone());
                    if let Some(core) = core {
                        self.start_load(core);
                    }
                    if installed.cleanup_error.is_some() {
                        self.notice = Some((
                            ReadoutTone::Warning,
                            t::PLUGIN_CLEANUP_PENDING.to_string(),
                        ));
                    } else {
                        self.notice = None;
                    }
                    if is_update {
                        self.events.push(PluginsEvent::Updated {
                            entry: installed.entry,
                            cleanup_error: installed.cleanup_error,
                        });
                    } else {
                        self.events.push(PluginsEvent::Registered(installed.entry));
                    }
                }
                Ok((_, Err(PluginCatalogError::Cancelled))) => {}
                Ok((_, Err(err))) => {
                    self.notice = Some((
                        ReadoutTone::Warning,
                        tr!(t::PLUGIN_CATALOG_DOWNLOAD_FAILED, code = err.code()).to_string(),
                    ));
                }
                Err(_) => {
                    self.notice = Some((
                        ReadoutTone::Warning,
                        tr!(t::PLUGIN_CATALOG_DOWNLOAD_FAILED, code = "download_failed")
                            .to_string(),
                    ));
                }
            }
            changed = true;
        }
        changed
    }

    fn start_load(&mut self, core: &Arc<Core>) {
        self.generation = self.generation.wrapping_add(1);
        let job_gen = self.generation;
        let core = Arc::clone(core);
        self.loading = std::thread::Builder::new()
            .spawn(move || {
                let entries = core.plugins()?;
                let statuses = entries
                    .iter()
                    .map(|entry| (entry.manifest.id.clone(), core.check_plugin(entry)))
                    .collect();
                let external_catalogs = core.external_plugin_catalogs()?;
                let advisories = core
                    .installed_plugin_advisories()
                    .into_iter()
                    .map(|a| (a.plugin_id.clone(), a))
                    .collect();
                let official_metadata_expired = core.official_registry_metadata_expired();
                Ok((
                    entries,
                    statuses,
                    external_catalogs,
                    advisories,
                    official_metadata_expired,
                ))
            })
            .ok()
            .map(|handle| (job_gen, handle));
    }

    fn find_existing_entry(&self, core: Option<&Arc<Core>>, id: &str) -> Option<Entry> {
        match &self.state {
            ListState::Loaded { entries, .. } => {
                entries.iter().find(|entry| entry.manifest.id == id).cloned()
            }
            ListState::Unloaded | ListState::Failed { .. } => core
                .and_then(|c| c.plugins().ok())
                .and_then(|entries| entries.into_iter().find(|entry| entry.manifest.id == id)),
        }
    }

    fn inspect_and_open_consent(
        &mut self,
        ui: &mut Ui<'_>,
        core: Option<&Arc<Core>>,
        path: &Path,
        explicit_replace: Option<Entry>,
    ) {
        let Ok(program) = Candidate::validate_path(path) else {
            self.notice = Some((ReadoutTone::Warning, t::PLUGIN_INVALID_PACKAGE.to_string()));
            ui.request_repaint();
            return;
        };
        let replace = match explicit_replace {
            Some(old) => {
                if old.manifest.id != program.manifest.id {
                    self.notice = Some((ReadoutTone::Warning, t::PLUGIN_ID_MISMATCH.to_string()));
                    ui.request_repaint();
                    return;
                }
                Some(old)
            }
            None => self.find_existing_entry(core, &program.manifest.id),
        };
        self.notice = None;
        self.open_consent(ui, PluginConsent::Register { program, replace });
    }

    fn poll_picker(&mut self, ui: &mut Ui<'_>, core: Option<&Arc<Core>>, dialogs: &dyn DialogService) {
        let key = DialogKey::new(PICKER_KEY);
        let Some(outcome) = dialogs.take_outcome(&key) else {
            return;
        };
        let Some((_mode, replace)) = self.picker.take() else {
            return;
        };
        match outcome {
            DialogOutcome::Cancelled => {}
            DialogOutcome::Picked(paths) if paths.len() == 1 => {
                self.inspect_and_open_consent(ui, core, &paths[0], replace);
            }
            _ => {
                self.notice = Some((ReadoutTone::Warning, t::PLUGIN_INVALID_PACKAGE.to_string()));
            }
        }
    }

    fn open_consent(&mut self, ui: &mut Ui<'_>, asked: PluginConsent) {
        self.pending_consent = Some(PendingPluginConsent {
            asked,
            checks: Vec::new(),
        });
        ui.open_dialog(CONSENT_DIALOG);
        ui.request_repaint();
    }

    /// Draws the Plugins settings page and its consent modal.
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        core: Option<&Arc<Core>>,
        dialogs: &dyn DialogService,
    ) {
        let entered = !std::mem::replace(&mut self.in_page, true);
        self.poll_picker(ui, core, dialogs);
        if self.poll_load() | self.poll_catalog_jobs(core) {
            ui.request_repaint();
        }

        if let Some(core) = core {
            let need_reload = self.needs_revisit_reload
                || matches!(self.state, ListState::Unloaded)
                || (entered && matches!(self.state, ListState::Failed { .. }));
            if need_reload && self.loading.is_none() {
                self.needs_revisit_reload = false;
                self.start_load(core);
            }
        }
        if self.is_loading() {
            ui.request_repaint_after(POLL_INTERVAL);
        }

        let download_stopping = self.active_download.as_ref().map(|(cancel, _)| cancel.is_cancelled());
        let locked = core.is_none() || self.picker.is_some() || download_stopping.is_some();
        let refreshing_catalog_id = self.catalog_refresh.as_ref().map(|(id, _, _)| id.clone());
        let can_drop = !locked && !self.has_pending_consent() && !ui.is_dialog_open(CONSENT_DIALOG);
        let file_hover = can_drop && ui.input().file_hover;
        if can_drop && !ui.input().dropped.is_empty() {
            let dropped = ui.input().dropped.clone();
            if dropped.len() > 1 {
                self.notice = Some((ReadoutTone::Warning, t::PLUGIN_DROP_MULTIPLE.to_string()));
                ui.request_repaint();
            } else {
                self.inspect_and_open_consent(ui, core, &dropped[0], None);
            }
        }

        let checking = self.loading.is_some();
        let checking_official = self.official_check.is_some();
        let load_failed = matches!(self.state, ListState::Failed { .. });
        let (entries, statuses, external_catalogs, advisories, official_metadata_expired) =
            match &self.state {
                ListState::Loaded {
                    entries,
                    statuses,
                    external_catalogs,
                    advisories,
                    official_metadata_expired,
                } => (
                    Some(entries.clone()),
                    statuses.clone(),
                    external_catalogs.clone(),
                    advisories.clone(),
                    *official_metadata_expired,
                ),
                ListState::Unloaded | ListState::Failed { .. } => {
                    (None, HashMap::new(), Vec::new(), HashMap::new(), false)
                }
            };
        let deleting = self.deleting.clone();
        let official_result = self.official_result.clone();
        let catalog_snapshots = self.catalog_snapshots.clone();
        let mut catalog_name_input = self.catalog_name_input.clone();
        let mut catalog_url_input = self.catalog_url_input.clone();

        let mut pick: Option<(PickerMode, Option<Entry>)> = None;
        let mut register_example = false;
        let mut retry_load = false;
        let mut allow_existing: Option<Entry> = None;
        let mut ask_delete: Option<Entry> = None;
        let mut cancel_delete = false;
        let mut confirm_delete: Option<Entry> = None;
        let mut add_catalog = false;
        let mut refresh_catalog: Option<String> = None;
        let mut remove_catalog: Option<String> = None;
        let mut check_official = false;
        let mut request_offer: Option<(PluginOffer, Option<Entry>)> = None;
        let mut cancel_download = false;

        page.section(ui, sections::PLUGINS, |ui, page| {
            if let Some((tone, message)) = &self.notice {
                status_readout(ui, theme, *tone, message);
            }

            if let Some(core) = core {
                self.media.retain(|_, session| session.visible());
                for choice in core.media_choices() {
                    ui.key(("media", &choice.id), |ui| {
                        let running = self.media.contains_key(&choice.id);
                        let label = if running { t::PLUGIN_MEDIA_STOP } else { t::PLUGIN_MEDIA_START };
                        let access = if choice.network || choice.gpu { t::PLUGIN_MEDIA_OPEN } else { t::PLUGIN_MEDIA_OFFLINE };
                        let route = if matches!(choice.kind.as_str(),"audio.mic"|"audio.convert"|"audio.recognize") { t::PLUGIN_MEDIA_MIC } else if choice.virtual_mic { t::PLUGIN_MEDIA_VIRTUAL } else { t::PLUGIN_MEDIA_LOCAL };
                        let summary = format!("{} · {} · {} · {}", choice.name, choice.kind, access, route);
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Warning} message={&summary} />
                        });
                        if choice.kind == "screen.region" {
                            let prompt = t::PLUGIN_MEDIA_REGION.to_string();
                            segal_cpui::view!(ui, theme, {
                                <text class="w-full">{&prompt}</text>
                            });
                            let field = ui.text_input(&mut self.region).aria_label(&prompt).disabled(running).w_fill().response();
                            page.tab_stop(&field);
                        }
                        let button = ui.button(label.to_string()).small().outline().response();
                        page.tab_stop(&button);
                        if button.clicked() {
                            if running {
                                self.media.remove(&choice.id);
                                if choice.kind == "screen.region" { self.region.clear(); }
                            } else {
                                match core.start_display_session(&choice, &self.region) {
                                    Ok(session) => { self.media.insert(choice.id.clone(), session); }
                                    Err(_) => self.notice = Some((ReadoutTone::Warning, t::PLUGIN_MEDIA_REFUSED.to_string())),
                                }
                            }
                        }
                    });
                }
                if !self.media.is_empty() { ui.request_repaint_after(Duration::from_millis(200)); }
            }
            if let Some(stopping) = download_stopping {
                let status = if stopping {
                    astarot_i18n::keys::cpui::settings::STOPPING_DOWNLOAD
                } else {
                    t::PLUGIN_CATALOG_DOWNLOADING
                };
                ui.row()
                    .w_fill()
                    .flex_wrap()
                    .gap(theme.spacing.small)
                    .items_center()
                    .children(|ui| {
                        status_readout(ui, theme, ReadoutTone::Info, &status.to_string());
                        let stop = ui
                            .button(t::PLUGIN_CATALOG_CANCEL_DOWNLOAD.to_string())
                            .small()
                            .outline()
                            .disabled(stopping)
                            .response();
                        if !stopping {
                            page.tab_stop(&stop);
                            cancel_download = stop.clicked();
                        }
                    });
            }

            let border = if file_hover { theme.palette.primary } else { theme.palette.border };
            ui.row().w_fill().items_center().flex_wrap().gap(theme.spacing.small)
                .border(1., border).border_dashed().rounded(theme.radii.group).p(theme.spacing.small)
                .children(|ui| {
                    ui.icon(cpui::IconName::Plus).size(theme.typography.title).text_color(theme.palette.primary);
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full">
                            {
                                let info = crate::resources_page::quiet_line_with_hint(ui, theme, &t::PLUGIN_ADD_SOURCE.to_string(), &t::PLUGIN_MANAGE_DESC.to_string());
                                page.tab_stop(&info);
                                let hint = if file_hover { t::PLUGIN_DROP_ACTIVE } else { t::PLUGIN_DROP_SHORT };
                                segal_cpui::view!(ui, theme, {
                                    <text class="w-full text-description text-secondary">{hint.to_string()}</text>
                                });
                            }
                        </col>
                    });
                    let choose_pkg = ui
                        .button(t::PLUGIN_PACKAGE.to_string()).aria_label(t::PLUGIN_CHOOSE_PACKAGE.to_string())
                        .small()
                        .primary()
                        .disabled(locked)
                        .response();
                    page.tab_stop(&choose_pkg);
                    if choose_pkg.clicked() && !locked {
                        pick = Some((PickerMode::Package, None));
                    }
                    let choose = ui
                        .button(t::PLUGIN_FOLDER.to_string()).aria_label(t::PLUGIN_CHOOSE.to_string())
                        .small()
                        .outline()
                        .disabled(locked)
                        .response();
                    page.tab_stop(&choose);
                    if choose.clicked() && !locked {
                        pick = Some((PickerMode::Folder, None));
                    }
                });

            segal_cpui::view!(ui, theme, {
                <row class="w-full items-center gap-sm">
                    {
                        let registered = t::PLUGIN_REGISTERED_SECTION.to_string();
                        let title = entries.as_ref().map_or_else(|| registered.clone(), |list| format!("{registered} ({})", list.len()));
                        ui.text(title).w_fill().font_weight(cpui::FontWeight::MEDIUM);
                        if !entries.as_ref().is_some_and(|list| list.iter().any(|entry| entry.manifest.id == EXAMPLE_ID)) {
                            let register = ui.button(t::PLUGIN_ADD_EXAMPLE.to_string()).small().link()
                                .aria_label(t::PLUGIN_REGISTER.to_string()).disabled(locked).response();
                            page.tab_stop(&register);
                            register_example = register.clicked() && !locked;
                        }
                    }
                </row>
            });

            ui.column().w_fill().bg(theme.palette.surface).rounded(theme.radii.group).p(theme.spacing.small).children(|ui| {
                if checking {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Info} message={&t::PLUGIN_CHECKING.to_string()} />
                    });
                }
                if load_failed {
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full gap-sm">
                            {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&t::PLUGIN_LOAD_FAILED.to_string()} />
                                });
                                let retry = ui
                                    .button(t::PLUGIN_RETRY.to_string())
                                    .small()
                                    .outline()
                                    .disabled(locked || checking)
                                    .response();
                                page.tab_stop(&retry);
                                if retry.clicked() && !locked && !checking {
                                    retry_load = true;
                                }
                            }
                        </col>
                    });
                } else if let Some(entries) = &entries {
                    if entries.is_empty() {
                        ui.text(tr!(t::PLUGIN_EMPTY_LIST))
                            .w_fill()
                            .text_size(theme.typography.description)
                            .text_color(theme.palette.description_text);
                    } else {
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full gap-md">
                                {
                                    for entry in entries {
                                        let status = statuses.get(&entry.manifest.id);
                                        let is_deleting = deleting.as_ref() == Some(entry);
                                        let declared = plugin_declared_node_lines(&entry.manifest);
                                        ui.key(("settings-plugin-entry", &entry.manifest.id), |ui| {
                                            ui.column()
                                                .w_fill()
                                                .bg(theme.palette.surface)
                                                .rounded(theme.radii.control)
                                                .border(1.0, theme.palette.border)
                                                .p(theme.spacing.small)
                                                .gap(theme.spacing.xsmall)
                                                .children(|ui| {
                                                    let meta = format!(
                                                        "{} {} · {} · {}",
                                                        entry.manifest.id,
                                                        entry.manifest.version,
                                                        entry.manifest.license,
                                                        tr!(t::PLUGIN_PROTOCOL_LABEL, version = entry.manifest.protocol)
                                                    );
                                                    ui.text(&meta)
                                                        .w_fill()
                                                        .font_weight(FontWeight::SEMIBOLD);
                                                    ui.text(&entry.manifest.program)
                                                        .w_fill()
                                                        .mono()
                                                        .text_size(theme.typography.description)
                                                        .text_color(theme.palette.secondary_text);

                                                    match status {
                                                        Some(Ok(())) => {
                                                            segal_cpui::view!(ui, theme, {
                                                                <status_readout tone={ReadoutTone::Info} message={&t::PLUGIN_READY.to_string()} />
                                                            });
                                                        }
                                                        Some(Err(Refusal::Revoked(reason))) => {
                                                            let msg = format!(
                                                                "{} ({reason})",
                                                                t::PLUGIN_STATUS_REVOKED
                                                            );
                                                            segal_cpui::view!(ui, theme, {
                                                                <status_readout tone={ReadoutTone::Failed} message={&msg} />
                                                            });
                                                        }
                                                        Some(Err(Refusal::NotAllowed(_))) | Some(Err(Refusal::Capability)) => {
                                                            segal_cpui::view!(ui, theme, {
                                                                <status_readout tone={ReadoutTone::Warning} message={&t::PLUGIN_MISSING.to_string()} />
                                                            });
                                                        }
                                                        Some(Err(_)) => {
                                                            segal_cpui::view!(ui, theme, {
                                                                <status_readout tone={ReadoutTone::Failed} message={&t::PLUGIN_STATUS_DAMAGED.to_string()} />
                                                            });
                                                        }
                                                        None => {
                                                            segal_cpui::view!(ui, theme, {
                                                                <status_readout tone={ReadoutTone::Info} message={&t::PLUGIN_CHECKING.to_string()} />
                                                            });
                                                        }
                                                    }
                                                    if let Some(adv) = advisories.get(&entry.manifest.id) {
                                                        match adv.severity {
                                                            RevocationSeverity::Yanked => {
                                                                status_readout(
                                                                    ui,
                                                                    theme,
                                                                    ReadoutTone::Warning,
                                                                    &t::PLUGIN_ADVISORY_YANKED.to_string(),
                                                                );
                                                            }
                                                            RevocationSeverity::Deprecated => {
                                                                status_readout(
                                                                    ui,
                                                                    theme,
                                                                    ReadoutTone::Info,
                                                                    &t::PLUGIN_ADVISORY_DEPRECATED.to_string(),
                                                                );
                                                            }
                                                            RevocationSeverity::Revoked => {}
                                                        }
                                                    }

                                                    segal_cpui::view!(ui, theme, {
                                                        <col class="w-full gap-[2.0]">
                                                            {
                                                                ui.text(tr!(t::PLUGIN_DECLARED_NODES))
                                                                    .w_fill()
                                                                    .text_size(theme.typography.description)
                                                                    .font_weight(FontWeight::SEMIBOLD);
                                                                for (idx, (name, kind)) in declared.iter().enumerate() {
                                                                    ui.key(("declared-node", idx), |ui| {
                                                                        let desc = entry
                                                                            .manifest
                                                                            .nodes
                                                                            .get(idx)
                                                                            .map(|n| n.description.trim())
                                                                            .filter(|d| !d.is_empty());
                                                                        let line = match desc {
                                                                            Some(desc) => format!("{name} · {kind} — {desc}"),
                                                                            None => format!("{name} · {kind}"),
                                                                        };
                                                                        ui.text(&line)
                                                                            .w_fill()
                                                                            .text_size(theme.typography.description)
                                                                            .text_color(theme.palette.secondary_text);
                                                                    });
                                                                }
                                                            }
                                                        </col>
                                                    });

                                                    if let Some(cap_line) = plugin_declared_capabilities_line(&entry.manifest) {
                                                        segal_cpui::view!(ui, theme, {
                                                            <col class="w-full gap-[2.0]">
                                                                {
                                                                    ui.text(tr!(t::PLUGIN_DECLARED_CAPABILITIES))
                                                                        .w_fill()
                                                                        .text_size(theme.typography.description)
                                                                        .font_weight(FontWeight::SEMIBOLD);
                                                                    ui.text(&cap_line)
                                                                        .w_fill()
                                                                        .text_size(theme.typography.description)
                                                                        .text_color(theme.palette.secondary_text);
                                                                }
                                                            </col>
                                                        });
                                                    }

                                                    let action_lines = plugin_declared_action_lines(&entry.manifest);
                                                    if !action_lines.is_empty() {
                                                        segal_cpui::view!(ui, theme, {
                                                            <col class="w-full gap-[2.0]">
                                                                {
                                                                    ui.text(tr!(t::PLUGIN_DECLARED_ACTIONS))
                                                                        .w_fill()
                                                                        .text_size(theme.typography.description)
                                                                        .font_weight(FontWeight::SEMIBOLD);
                                                                    for (idx, line) in action_lines.iter().enumerate() {
                                                                        ui.key(("declared-action", idx), |ui| {
                                                                            ui.text(line)
                                                                                .w_fill()
                                                                                .text_size(theme.typography.description)
                                                                                .text_color(theme.palette.secondary_text);
                                                                        });
                                                                    }
                                                                }
                                                            </col>
                                                        });
                                                    }

                                                    if !entry.manifest.files.is_empty() {
                                                        segal_cpui::view!(ui, theme, {
                                                            <col class="w-full gap-[2.0]">
                                                                {
                                                                    ui.text(tr!(t::PLUGIN_BUNDLED_FILES))
                                                                        .w_fill()
                                                                        .text_size(theme.typography.description)
                                                                        .font_weight(FontWeight::SEMIBOLD);
                                                                    for (idx, file) in entry.manifest.files.iter().enumerate() {
                                                                        ui.key(("bundled-file", idx), |ui| {
                                                                            let short = &file.sha256[..file.sha256.len().min(12)];
                                                                            ui.text(&format!("{} · {short}…", file.path))
                                                                                .w_fill()
                                                                                .mono()
                                                                                .text_size(theme.typography.description)
                                                                                .text_color(theme.palette.secondary_text);
                                                                        });
                                                                    }
                                                                }
                                                            </col>
                                                        });
                                                    }

                                                    ui.row()
                                                        .w_fill()
                                                        .flex_wrap()
                                                        .gap(theme.spacing.small)
                                                        .children(|ui| {
                                                            if matches!(status, Some(Err(Refusal::NotAllowed(_))) | Some(Err(Refusal::Capability))) {
                                                                let allow = ui
                                                                    .button(t::PLUGIN_ALLOW_EXISTING.to_string())
                                                                    .small()
                                                                    .primary()
                                                                    .disabled(locked)
                                                                    .response();
                                                                page.tab_stop(&allow);
                                                                if allow.clicked() && !locked {
                                                                    allow_existing = Some(entry.clone());
                                                                }
                                                            }
                                                            if entry.manifest.id != EXAMPLE_ID {
                                                                let update_pkg = ui
                                                                    .button(t::PLUGIN_REPLACE_PACKAGE.to_string())
                                                                    .small()
                                                                    .outline()
                                                                    .disabled(locked)
                                                                    .response();
                                                                page.tab_stop(&update_pkg);
                                                                if update_pkg.clicked() && !locked {
                                                                    pick = Some((PickerMode::Package, Some(entry.clone())));
                                                                }
                                                                let update_dir = ui
                                                                    .button(t::PLUGIN_REPLACE_FOLDER.to_string())
                                                                    .small()
                                                                    .outline()
                                                                    .disabled(locked)
                                                                    .response();
                                                                page.tab_stop(&update_dir);
                                                                if update_dir.clicked() && !locked {
                                                                    pick = Some((PickerMode::Folder, Some(entry.clone())));
                                                                }
                                                            }
                                                            let remove = ui
                                                                .button(
                                                                    if is_deleting {
                                                                        t::PLUGIN_DELETE_CONFIRM
                                                                    } else {
                                                                        t::PLUGIN_REMOVE
                                                                    }
                                                                    .to_string(),
                                                                )
                                                                .small()
                                                                .outline()
                                                                .disabled(locked)
                                                                .response();
                                                            page.tab_stop(&remove);
                                                            if remove.clicked() && !locked {
                                                                if is_deleting {
                                                                    confirm_delete = Some(entry.clone());
                                                                } else {
                                                                    ask_delete = Some(entry.clone());
                                                                }
                                                            }
                                                            if is_deleting {
                                                                let cancel = ui
                                                                    .button(t::CONSENT_CANCEL.to_string())
                                                                    .small()
                                                                    .outline()
                                                                    .response();
                                                                page.tab_stop(&cancel);
                                                                if cancel.clicked() {
                                                                    cancel_delete = true;
                                                                }
                                                            }
                                                        });
                                                });
                                        });
                                    }
                                }
                            </col>
                        });
                    }
                }
            });

            setting_group(
                ui,
                theme,
                &t::PLUGIN_SOURCES.to_string(),
                |ui| {
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full gap-sm">
                            {
                                if checking_official || official_result.is_some() {
                                    segal_cpui::view!(ui, theme, {
                                        <text class="w-full text-description">{t::PLUGIN_OFFICIAL_REGISTRY_DESC.to_string()}</text>
                                    });
                                }
                                if official_metadata_expired {
                                    status_readout(
                                        ui,
                                        theme,
                                        ReadoutTone::Warning,
                                        &t::PLUGIN_OFFICIAL_METADATA_EXPIRED.to_string(),
                                    );
                                }

                                segal_cpui::view!(ui, theme, {
                                    <row class="w-full items-center gap-sm">
                                        {
                                            let info = crate::resources_page::quiet_line_with_hint(ui, theme, &t::PLUGIN_OFFICIAL_REGISTRY_SECTION.to_string(), &t::PLUGIN_OFFICIAL_REGISTRY_DESC.to_string());
                                            page.tab_stop(&info);
                                            let check_btn = ui
                                                .button(
                                                    if checking_official {
                                                        t::PLUGIN_OFFICIAL_CHECKING
                                                    } else {
                                                        t::PLUGIN_OFFICIAL_CHECK
                                                    }
                                                    .to_string(),
                                                )
                                                .small()
                                                .outline()
                                                .disabled(locked || checking_official)
                                                .response();
                                            page.tab_stop(&check_btn);
                                            if check_btn.clicked() && !locked && !checking_official {
                                                check_official = true;
                                            }

                                        }
                                    </row>
                                });
                                if let Some(res) = &official_result {
                                    if !res.updates.is_empty() {
                                        status_readout(
                                            ui,
                                            theme,
                                            ReadoutTone::Info,
                                            &tr!(
                                                t::PLUGIN_OFFICIAL_UPDATES_BANNER,
                                                count = res.updates.len()
                                            )
                                            .to_string(),
                                        );
                                    }
                                    if res.snapshot.offers.is_empty() {
                                        ui.text(tr!(t::PLUGIN_OFFICIAL_EMPTY))
                                            .w_fill()
                                            .text_size(theme.typography.description)
                                            .text_color(theme.palette.description_text);
                                    } else {
                                        for offer in &res.snapshot.offers {
                                            let installed = entries
                                                .as_ref()
                                                .and_then(|list| {
                                                    list.iter()
                                                        .find(|e| e.manifest.id == offer.plugin_id)
                                                })
                                                .cloned();
                                            let installable = offer.is_installable();
                                            ui.key(
                                                ("official-offer", &offer.plugin_id, &offer.version),
                                                |ui| {
                                                    ui.column()
                                                        .w_fill()
                                                        .bg(theme.palette.surface)
                                                        .rounded(theme.radii.control)
                                                        .border(1.0, theme.palette.border)
                                                        .p(theme.spacing.small)
                                                        .gap(2.0)
                                                        .children(|ui| {
                                                            let badge = if offer.official {
                                                                format!("[{}] ", t::PLUGIN_OFFICIAL_BADGE)
                                                            } else {
                                                                String::new()
                                                            };
                                                            let header = format!(
                                                                "{badge}{} ({}) v{} · {} · {} B",
                                                                offer.name,
                                                                offer.plugin_id,
                                                                offer.version,
                                                                offer.license,
                                                                offer.archive_bytes
                                                            );
                                                            ui.text(&header)
                                                                .w_fill()
                                                                .font_weight(FontWeight::SEMIBOLD);
                                                            if !offer.summary.is_empty() {
                                                                ui.text(&offer.summary)
                                                                    .w_fill()
                                                                    .text_size(
                                                                        theme.typography.description,
                                                                    )
                                                                    .text_color(
                                                                        theme.palette.secondary_text,
                                                                    );
                                                            }
                                                            if let Some(existing) = &installed {
                                                                let status_text = if existing
                                                                    .manifest
                                                                    .version
                                                                    != offer.version
                                                                {
                                                                    tr!(
                                                                        t::PLUGIN_CATALOG_UPDATE_AVAILABLE,
                                                                        current = existing
                                                                            .manifest
                                                                            .version
                                                                            .as_str(),
                                                                        next = offer.version.as_str()
                                                                    )
                                                                    .to_string()
                                                                } else {
                                                                    tr!(
                                                                        t::PLUGIN_CATALOG_INSTALLED,
                                                                        version = existing
                                                                            .manifest
                                                                            .version
                                                                            .as_str()
                                                                    )
                                                                    .to_string()
                                                                };
                                                                status_readout(
                                                                    ui,
                                                                    theme,
                                                                    ReadoutTone::Info,
                                                                    &status_text,
                                                                );
                                                            }
                                                            let btn_label = if installed.is_some() {
                                                                t::PLUGIN_CATALOG_UPDATE
                                                            } else {
                                                                t::PLUGIN_CATALOG_GET
                                                            }
                                                            .to_string();
                                                            let action_btn = ui
                                                                .button(btn_label)
                                                                .small()
                                                                .outline()
                                                                .disabled(locked || !installable)
                                                                .response();
                                                            page.tab_stop(&action_btn);
                                                            if action_btn.clicked()
                                                                && !locked
                                                                && installable
                                                            {
                                                                request_offer = Some((
                                                                    offer.clone(),
                                                                    installed.clone(),
                                                                ));
                                                            }
                                                        });
                                                },
                                            );
                                        }
                                    }
                                }
                                segal_cpui::view!(ui, theme, {
                                    <row class="w-full items-center gap-sm">
                                        {
                                            let title = format!("{} ({})", t::PLUGIN_EXTERNAL_CATALOGS_SECTION, external_catalogs.len());
                                            let info = crate::resources_page::quiet_line_with_hint(ui, theme, &title, &t::PLUGIN_EXTERNAL_CATALOGS_DESC.to_string());
                                            page.tab_stop(&info);
                                            let label = if self.catalog_form { t::PLUGIN_HIDE_FORM } else { t::PLUGIN_SHOW_FORM };
                                            let toggle = ui.button(label.to_string()).small().link().disabled(locked).response();
                                            page.tab_stop(&toggle);
                                            if toggle.clicked() && !locked { self.catalog_form = !self.catalog_form; }
                                        }
                                    </row>
                                });
                                if self.catalog_form {
                                    ui.text(tr!(t::PLUGIN_EXTERNAL_CATALOGS_DESC))
                                        .w_fill()
                                        .text_size(theme.typography.description)
                                        .text_color(theme.palette.description_text);

                                    ui.row()
                                        .w_fill()
                                        .flex_wrap()
                                        .gap(theme.spacing.small)
                                        .items_center()
                                        .children(|ui| {
                                            let name_resp = ui
                                                .text_input(&mut catalog_name_input)
                                                .small()
                                                .w_fill()
                                                .placeholder(t::PLUGIN_CATALOG_NAME_PLACEHOLDER.to_string())
                                                .disabled(locked)
                                                .response();
                                            page.tab_stop(&name_resp);
                                            let url_resp = ui
                                                .text_input(&mut catalog_url_input)
                                                .small()
                                                .w_fill()
                                                .placeholder(t::PLUGIN_CATALOG_URL_PLACEHOLDER.to_string())
                                                .disabled(locked)
                                                .response();
                                            page.tab_stop(&url_resp);
                                            let add_btn = ui
                                                .button(t::PLUGIN_CATALOG_ADD.to_string())
                                                .small()
                                                .outline()
                                                .disabled(locked || catalog_url_input.trim().is_empty())
                                                .response();
                                            page.tab_stop(&add_btn);
                                            if add_btn.clicked() && !locked {
                                                add_catalog = true;
                                            }
                                        });

                                }
                                if !external_catalogs.is_empty() {
                                    for cat in &external_catalogs {
                                        let is_refreshing =
                                            refreshing_catalog_id.as_deref() == Some(cat.id.as_str());
                                        let snapshot = catalog_snapshots.get(&cat.id);
                                        ui.key(("external-catalog", &cat.id), |ui| {
                                            ui.column()
                                                .w_fill()
                                                .bg(theme.palette.surface)
                                                .rounded(theme.radii.control)
                                                .border(1.0, theme.palette.border)
                                                .p(theme.spacing.small)
                                                .gap(theme.spacing.xsmall)
                                                .children(|ui| {
                                                    ui.text(&cat.name)
                                                        .w_fill()
                                                        .font_weight(FontWeight::SEMIBOLD);
                                                    ui.text(&cat.url)
                                                        .w_fill()
                                                        .mono()
                                                        .text_size(theme.typography.description)
                                                        .text_color(theme.palette.secondary_text);

                                                    ui.row()
                                                        .w_fill()
                                                        .flex_wrap()
                                                        .gap(theme.spacing.small)
                                                        .children(|ui| {
                                                            let refresh_btn = ui
                                                                .button(
                                                                    if is_refreshing {
                                                                        t::PLUGIN_CATALOG_REFRESHING
                                                                    } else {
                                                                        t::PLUGIN_CATALOG_REFRESH
                                                                    }
                                                                    .to_string(),
                                                                )
                                                                .small()
                                                                .outline()
                                                                .disabled(
                                                                    locked
                                                                        || refreshing_catalog_id.is_some(),
                                                                )
                                                                .response();
                                                            page.tab_stop(&refresh_btn);
                                                            if refresh_btn.clicked()
                                                                && !locked
                                                                && refreshing_catalog_id.is_none()
                                                            {
                                                                refresh_catalog = Some(cat.id.clone());
                                                            }
                                                            let remove_btn = ui
                                                                .button(t::PLUGIN_CATALOG_REMOVE.to_string())
                                                                .small()
                                                                .outline()
                                                                .disabled(locked || is_refreshing)
                                                                .response();
                                                            page.tab_stop(&remove_btn);
                                                            if remove_btn.clicked()
                                                                && !locked
                                                                && !is_refreshing
                                                            {
                                                                remove_catalog = Some(cat.id.clone());
                                                            }
                                                        });

                                                    if let Some(snap) = snapshot {
                                                        if snap.offers.is_empty() {
                                                            ui.text(tr!(t::PLUGIN_CATALOG_NO_PLUGINS))
                                                                .w_fill()
                                                                .text_size(theme.typography.description)
                                                                .text_color(theme.palette.description_text);
                                                        } else {
                                                            for offer in &snap.offers {
                                                                let installed = entries
                                                                    .as_ref()
                                                                    .and_then(|list| {
                                                                        list.iter().find(|e| {
                                                                            e.manifest.id
                                                                                == offer.plugin_id
                                                                        })
                                                                    })
                                                                    .cloned();
                                                                let installable = offer.is_installable();
                                                                ui.key(
                                                                    (
                                                                        "catalog-offer",
                                                                        &offer.plugin_id,
                                                                        &offer.version,
                                                                    ),
                                                                    |ui| {
                                                                        ui.column()
                                                                            .w_fill()
                                                                            .rounded(theme.radii.control)
                                                                            .border(
                                                                                1.0,
                                                                                theme.palette.border,
                                                                            )
                                                                            .p(theme.spacing.xsmall)
                                                                            .gap(2.0)
                                                                            .children(|ui| {
                                                                                let header = format!(
                                                                                    "{} ({}) v{} · {} · {} B",
                                                                                    offer.name,
                                                                                    offer.plugin_id,
                                                                                    offer.version,
                                                                                    offer.license,
                                                                                    offer.archive_bytes
                                                                                );
                                                                                ui.text(&header)
                                                                                    .w_fill()
                                                                                    .font_weight(
                                                                                        FontWeight::SEMIBOLD,
                                                                                    );
                                                                                if !offer.summary.is_empty() {
                                                                                    ui.text(&offer.summary)
                                                                                        .w_fill()
                                                                                        .text_size(
                                                                                            theme
                                                                                                .typography
                                                                                                .description,
                                                                                        )
                                                                                        .text_color(
                                                                                            theme
                                                                                                .palette
                                                                                                .secondary_text,
                                                                                        );
                                                                                }
                                                                                if let Some(existing) =
                                                                                    &installed
                                                                                {
                                                                                    let status_text = if existing
                                                                                        .manifest
                                                                                        .version
                                                                                        != offer.version
                                                                                    {
                                                                                        tr!(
                                                                                            t::PLUGIN_CATALOG_UPDATE_AVAILABLE,
                                                                                            current = existing
                                                                                                .manifest
                                                                                                .version
                                                                                                .as_str(),
                                                                                            next = offer
                                                                                                .version
                                                                                                .as_str()
                                                                                        )
                                                                                        .to_string()
                                                                                    } else {
                                                                                        tr!(
                                                                                            t::PLUGIN_CATALOG_INSTALLED,
                                                                                            version = existing
                                                                                                .manifest
                                                                                                .version
                                                                                                .as_str()
                                                                                        )
                                                                                        .to_string()
                                                                                    };
                                                                                    status_readout(
                                                                                        ui,
                                                                                        theme,
                                                                                        ReadoutTone::Info,
                                                                                        &status_text,
                                                                                    );
                                                                                }
                                                                                if !installable {
                                                                                    status_readout(
                                                                                        ui,
                                                                                        theme,
                                                                                        ReadoutTone::Warning,
                                                                                        &t::PLUGIN_CATALOG_UNSUPPORTED
                                                                                            .to_string(),
                                                                                    );
                                                                                }
                                                                                let btn_label =
                                                                                    if installed.is_some() {
                                                                                        t::PLUGIN_CATALOG_UPDATE
                                                                                    } else {
                                                                                        t::PLUGIN_CATALOG_GET
                                                                                    }
                                                                                    .to_string();
                                                                                let action_btn = ui
                                                                                    .button(btn_label)
                                                                                    .small()
                                                                                    .outline()
                                                                                    .disabled(
                                                                                        locked
                                                                                            || !installable,
                                                                                    )
                                                                                    .response();
                                                                                page.tab_stop(&action_btn);
                                                                                if action_btn.clicked()
                                                                                    && !locked
                                                                                    && installable
                                                                                {
                                                                                    request_offer = Some((
                                                                                        offer.clone(),
                                                                                        installed.clone(),
                                                                                    ));
                                                                                }
                                                                            });
                                                                    },
                                                                );
                                                            }
                                                        }
                                                    }
                                                });
                                        });
                                    }
                                }
                            }
                        </col>
                    });
                },
            );
        });

        self.catalog_name_input = catalog_name_input;
        self.catalog_url_input = catalog_url_input;

        if cancel_download && let Some((cancel, _)) = &self.active_download {
            cancel.cancel();
            ui.request_repaint();
        }
        if add_catalog && let Some(core) = core {
            match core.add_external_plugin_catalog(
                &self.catalog_name_input,
                &self.catalog_url_input,
            ) {
                Ok(_) => {
                    self.catalog_name_input.clear();
                    self.catalog_url_input.clear();
                    self.catalog_form = false;
                    self.notice = None;
                    self.start_load(core);
                }
                Err(PluginCatalogError::DuplicateCatalog) => {
                    self.notice = Some((
                        ReadoutTone::Warning,
                        t::PLUGIN_CATALOG_DUPLICATE.to_string(),
                    ));
                }
                Err(_) => {
                    self.notice = Some((
                        ReadoutTone::Warning,
                        t::PLUGIN_CATALOG_INVALID_URL.to_string(),
                    ));
                }
            }
            ui.request_repaint();
        }
        if let Some(cat_id) = remove_catalog
            && let Some(core) = core
        {
            if core.remove_external_plugin_catalog(&cat_id).is_ok() {
                self.catalog_snapshots.remove(&cat_id);
                self.notice = None;
                self.start_load(core);
            }
            ui.request_repaint();
        }
        if let Some(cat_id) = refresh_catalog
            && let Some(core) = core
            && self.catalog_refresh.is_none()
        {
            let cancel = PluginCancel::new();
            let cancel_bg = cancel.clone();
            let core_bg = Arc::clone(core);
            let fetcher_bg = Arc::clone(&self.fetcher);
            let id_bg = cat_id.clone();
            if let Ok(handle) = std::thread::Builder::new().spawn(move || {
                let res = core_bg.refresh_external_plugin_catalog_with(
                    &id_bg,
                    fetcher_bg.as_ref(),
                    &cancel_bg,
                );
                (id_bg, res)
            }) {
                self.catalog_refresh = Some((cat_id, cancel, handle));
                self.notice = None;
                ui.request_repaint();
            }
        }
        if check_official
            && let Some(core) = core
            && self.official_check.is_none()
        {
            let cancel = PluginCancel::new();
            let cancel_bg = cancel.clone();
            let core_bg = Arc::clone(core);
            let fetcher_bg = Arc::clone(&self.fetcher);
            let pub_key = self.official_public_key.clone();
            if let Ok(handle) = std::thread::Builder::new().spawn(move || {
                core_bg.check_official_plugin_registry_now_with(
                    fetcher_bg.as_ref(),
                    &pub_key,
                    &cancel_bg,
                )
            }) {
                self.official_check = Some((cancel, handle));
                self.notice = None;
                ui.request_repaint();
            }
        }
        if let Some((offer, replace)) = request_offer {
            self.notice = None;
            self.open_consent(
                ui,
                PluginConsent::Download {
                    offer: Box::new(offer),
                    replace,
                },
            );
        }

        if retry_load && let Some(core) = core {
            self.needs_revisit_reload = false;
            self.start_load(core);
            ui.request_repaint();
        }
        if let Some((mode, replace)) = pick {
            let request = match mode {
                PickerMode::Package => PickRequest::new(PickKind::File)
                    .title(t::PLUGIN_CHOOSE_PACKAGE.to_string())
                    .filter(FileFilter::new(
                        t::PLUGIN_PACKAGE_FILTER.to_string(),
                        &[ARCHIVE_EXTENSION],
                    )),
                PickerMode::Folder => PickRequest::new(PickKind::Folder)
                    .title(t::PLUGIN_CHOOSE.to_string()),
            };
            if dialogs
                .request(DialogKey::new(PICKER_KEY), request)
                .is_ok()
            {
                self.picker = Some((mode, replace));
            } else {
                self.notice = Some((ReadoutTone::Warning, t::PLUGIN_INVALID_PACKAGE.to_string()));
            }
            ui.request_repaint();
        }
        if register_example {
            self.notice = None;
            self.open_consent(
                ui,
                PluginConsent::Register {
                    program: Candidate::example(),
                    replace: None,
                },
            );
        }
        if let Some(entry) = allow_existing {
            self.notice = None;
            self.open_consent(
                ui,
                PluginConsent::Allow {
                    entry,
                    turn_on: false,
                    declared_node: None,
                },
            );
        }
        if let Some(entry) = ask_delete {
            self.deleting = Some(entry);
            ui.request_repaint();
        }
        if cancel_delete {
            self.deleting = None;
            ui.request_repaint();
        }
        if let Some(entry) = confirm_delete {
            self.deleting = None;
            if let Some(core) = core {
                match core.remove_plugin(&entry) {
                    Ok(()) => {
                        self.notice = None;
                        self.remove_cached_entry(&entry.manifest.id);
                        self.start_load(core);
                        self.events.push(PluginsEvent::Removed(entry));
                    }
                    Err(_) => {
                        self.notice = Some((ReadoutTone::Warning, t::PLUGIN_INVALID.to_string()));
                    }
                }
            }
            ui.request_repaint();
        }

        // Consent confirmation dialog over the Settings page.
        let mut decision = None;
        if ui.is_dialog_open(CONSENT_DIALOG) {
            if let Some(pending) = self.pending_consent.as_mut() {
                let title = t::PLUGIN_ALLOW_TITLE.to_string();
                dialog(ui, theme, CONSENT_DIALOG, &title, |ui| {
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full gap-sm">
                            {
                                decision = show_plugin_consent_body(
                                    ui,
                                    theme,
                                    None,
                                    &pending.asked,
                                    &mut pending.checks,
                                );
                            }
                        </col>
                    });
                });
            } else {
                ui.close_dialog(CONSENT_DIALOG);
            }
        } else if self.pending_consent.is_some() {
            // Closed externally (e.g. Escape / backdrop).
            self.pending_consent = None;
        }

        if let Some(approved) = decision {
            ui.close_dialog(CONSENT_DIALOG);
            let pending = self.pending_consent.take();
            if approved
                && let (Some(pending), Some(core)) = (pending, core)
            {
                self.commit_consent(core, pending.asked);
            }
            ui.request_repaint();
        }
    }

    fn upsert_cached_entry(&mut self, entry: Entry) {
        let id = entry.manifest.id.clone();
        match &mut self.state {
            ListState::Loaded { entries, statuses, .. } => {
                if let Some(existing) = entries.iter_mut().find(|e| e.manifest.id == id) {
                    *existing = entry;
                } else {
                    entries.push(entry);
                    entries.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
                }
                statuses.insert(id, Ok(()));
            }
            ListState::Unloaded | ListState::Failed { .. } => {
                let mut statuses = HashMap::new();
                statuses.insert(id, Ok(()));
                self.state = ListState::Loaded {
                    entries: vec![entry],
                    statuses,
                    external_catalogs: Vec::new(),
                    advisories: HashMap::new(),
                    official_metadata_expired: false,
                };
            }
        }
    }

    fn remove_cached_entry(&mut self, id: &str) {
        if let ListState::Loaded { entries, statuses, .. } = &mut self.state {
            entries.retain(|e| e.manifest.id != id);
            statuses.remove(id);
        }
    }

    fn commit_consent(&mut self, core: &Arc<Core>, asked: PluginConsent) {
        let grants = asked.program()
            .map(|(manifest, _)| manifest.required_capabilities())
            .unwrap_or_default();
        match asked {
            PluginConsent::Register { program, replace } => {
                let is_update = replace.is_some();
                match core.install_plugin_with_consent(&program, replace.as_ref(), &grants) {
                    Ok(installed) => {
                        self.upsert_cached_entry(installed.entry.clone());
                        self.start_load(core);
                        if installed.cleanup_error.is_some() {
                            self.notice = Some((ReadoutTone::Warning, t::PLUGIN_CLEANUP_PENDING.to_string()));
                        } else {
                            self.notice = None;
                        }
                        if is_update {
                            self.events.push(PluginsEvent::Updated {
                                entry: installed.entry,
                                cleanup_error: installed.cleanup_error,
                            });
                        } else {
                            self.events.push(PluginsEvent::Registered(installed.entry));
                        }
                    }
                    Err(_) => {
                        self.notice = Some((ReadoutTone::Warning, t::PLUGIN_INVALID.to_string()));
                    }
                }
            }
            PluginConsent::Allow { entry, .. } => match core.allow_plugin_with_consent(&entry, &grants) {
                Ok(()) => {
                    self.notice = None;
                    self.upsert_cached_entry(entry.clone());
                    self.start_load(core);
                    self.events.push(PluginsEvent::Allowed(entry));
                }
                Err(_) => {
                    self.notice = Some((ReadoutTone::Warning, t::PLUGIN_DAMAGED.to_string()));
                }
            },
            PluginConsent::Download { offer, replace } => {
                if self.active_download.is_some() {
                    return;
                }
                let is_update = replace.is_some();
                let request =
                    PluginDownloadRequest::from_approved_offer(&offer, replace.as_ref());
                let cancel = PluginCancel::new();
                let cancel_bg = cancel.clone();
                let core_bg = Arc::clone(core);
                let fetcher_bg = Arc::clone(&self.fetcher);
                let allowed_hosts = (request.source_kind == OfferSourceKind::OfficialRegistry)
                    .then_some(OFFICIAL_PACKAGE_HOSTS.as_slice());
                if let Ok(handle) = std::thread::Builder::new().spawn(move || {
                    let res = core_bg.download_and_install_plugin_with(
                        &request,
                        fetcher_bg.as_ref(),
                        allowed_hosts,
                        &cancel_bg,
                    );
                    (is_update, res)
                }) {
                    self.active_download = Some((cancel, handle));
                    self.notice = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::{CoreLink, Hooks};
    use crate::settings_frame::{FrameContext, PageId, SettingsFrame};
    use astarot_core::config::{Environment, Platform};
    use astarot_platform::{MAIN_WINDOW_SCOPE, QueuedDialogs};
    use cpui::{Context, Offscreen, accesskit::Role};

    fn setup() -> (tempfile::TempDir, Arc<CoreLink>) {
        let dir = tempfile::tempdir().unwrap();
        let mut options = astarot_core::backend::Options::new(Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().into(),
            data_dir: dir.path().into(),
            app_dir: dir.path().into(),
            platform: Platform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.logs = false;
        let link = CoreLink::start(options, Hooks::default());
        (dir, link)
    }

    struct Harness {
        frame: SettingsFrame,
        page: PluginsPage,
        link: Arc<CoreLink>,
        dialogs: Arc<QueuedDialogs>,
        theme: SegalTheme,
    }

    impl cpui::App for Harness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let config = self.link.backend().core().config().clone();
            let core = self.link.backend().core().clone();
            let dialogs = Arc::clone(&self.dialogs);
            let theme = self.theme;
            let cx = FrameContext {
                theme: &theme,
                config: &config,
                core: Some(&self.link),
                width: 960.0,
                in_scroll: false,
                absent_sections: &[],
                kept_pages: &[],
            };
            self.frame.show(ui, &cx, &mut |ui, page_ui| {
                if page_ui.id() == PageId::Plugins {
                    self.page.show(ui, &theme, page_ui, Some(&core), dialogs.as_ref());
                } else {
                    self.page.left();
                }
            });
        }
    }

    fn settle(ctx: &mut Context, target: &mut Offscreen, app: &mut Harness) {
        let start = Instant::now();
        for _ in 0..3 {
            let _ = ctx.frame(target, app);
        }
        while app.page.is_loading() {
            assert!(start.elapsed().as_secs() < 5, "background plugin scan timed out");
            std::thread::sleep(Duration::from_millis(5));
            let _ = ctx.frame(target, app);
        }
        let _ = ctx.frame(target, app);
    }

    fn click_label(ctx: &mut Context, target: &mut Offscreen, app: &mut Harness, role: Role, label: &str) {
        let bounds = ctx
            .accessibility()
            .nodes
            .iter()
            .find_map(|(_, n)| {
                (n.role() == role && n.label() == Some(label))
                    .then(|| n.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("missing {role:?} `{label}`"));
        let pos = (((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
        ctx.input.pointer = Some(pos);
        let _ = ctx.frame(target, app);
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = ctx.frame(target, app);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = ctx.frame(target, app);
        ctx.input.released = false;
        let _ = ctx.frame(target, app);
    }

    #[test]
    fn plugins_page_registers_lists_and_removes_example_with_declared_nodes_in_consent() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let core = link.backend().core().clone();
        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::new(),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 720.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);

        // Click "Register" for the bundled example -> opens consent modal without copying yet.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_REGISTER.to_string());
        assert!(core.plugins().unwrap().is_empty());
        assert!(app.page.has_pending_consent());
        // Consent modal lists the declared node name and functional type (Decision 3).
        let labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(
            labels.iter().any(|l| l.contains(&t::PLUGIN_DECLARED_NODES.to_string())),
            "consent modal must show declared nodes heading: {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l.contains(&t::PLUGIN_EXAMPLE.to_string()) && l.contains(&t::PLUGIN_KIND_TEXT_FINAL.to_string())),
            "consent modal must list node name and functional type: {labels:?}"
        );

        for heading in [t::CONSENT_DATA, t::CONSENT_RIGHTS, t::CONSENT_SCOPE, t::CONSENT_AGAIN, t::PLUGIN_TRUST] {
            assert!(labels.contains(&heading.to_string()), "{heading:?}");
        }
        // Check all 4 checkboxes and click Allow.
        for label in [t::PLUGIN_DATA, t::PLUGIN_RIGHTS, t::PLUGIN_BOTH_SIDES, t::PLUGIN_ONCE] {
            let bounds = ctx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, n)| (n.label() == Some(label.to_string().as_str())).then(|| n.bounds()).flatten())
                .unwrap_or_else(|| panic!("missing checkbox {label}"));
            let pos = ((bounds.x0 + 8.0) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
            ctx.input.pointer = Some(pos);
            let _ = ctx.frame(&mut target, &mut app);
            ctx.input.pressed = true;
            ctx.input.down = true;
            let _ = ctx.frame(&mut target, &mut app);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            let _ = ctx.frame(&mut target, &mut app);
            ctx.input.released = false;
            let _ = ctx.frame(&mut target, &mut app);
        }
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_ALLOW.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert!(!app.page.has_pending_consent());
        assert_eq!(core.plugins().unwrap().len(), 1);
        assert_eq!(app.page.registered_count(Some(&core)), 1);
        let events = app.page.take_events();
        assert!(matches!(events.as_slice(), [PluginsEvent::Registered(_)]));

        // Two-step removal deletes the copy and emits Removed.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_REMOVE.to_string());
        assert_eq!(core.plugins().unwrap().len(), 1);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_DELETE_CONFIRM.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert!(core.plugins().unwrap().is_empty());
        let events = app.page.take_events();
        assert!(matches!(events.as_slice(), [PluginsEvent::Removed(_)]));

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn plugins_page_consent_lists_all_v2_declared_nodes() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "v2.exe" } else { "v2" };
        let manifest = serde_json::json!({
            "id": "org.example.v2ui",
            "version": "1",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [
                {"id": "alpha", "name": "Alpha Transform", "description": "First", "category": "transform", "kind": "text.final"},
                {"id": "beta", "name": "Beta Cleanup", "description": "Second", "category": "extension", "kind": "text.final"}
            ]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(src.path().join(prog), b"#!/bin/sh\necho '{\"text\":\"ok\"}'\n").unwrap();

        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::new(),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 720.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CHOOSE.to_string());
        let (key, _req) = dialogs.next_request(MAIN_WINDOW_SCOPE).expect("folder picker requested");
        dialogs.finish(&key, DialogOutcome::Picked(vec![src.path().to_path_buf()]));
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!(app.page.has_pending_consent());
        let labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(labels.iter().any(|l| l.contains("Alpha Transform") && l.contains(&t::PLUGIN_KIND_TEXT_FINAL.to_string())), "{labels:?}");
        assert!(labels.iter().any(|l| l.contains("Beta Cleanup") && l.contains(&t::PLUGIN_KIND_TEXT_FINAL.to_string())), "{labels:?}");

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn revisiting_plugins_page_reloads_list_and_resumes_pending_cleanup() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (dir, link) = setup();
        let core = link.backend().core().clone();
        let _entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::new(),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 720.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(app.page.registered_count(Some(&core)), 1);

        // Simulate a retired copy left behind for cleanup on the next registry::list() call.
        let retired_id = "0123456789abcdef0123456789abcdef";
        let retired_dir = dir.path().join("plugins").join(retired_id);
        std::fs::create_dir_all(&retired_dir).unwrap();
        let reg_path = dir.path().join("plugins/registry.json");
        let mut raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&reg_path).unwrap()).unwrap();
        let mut retired_record = raw["org.astarot.prefix"].clone();
        retired_record["installation"] = serde_json::json!(retired_id);
        raw[format!("!cleanup-{retired_id}")] = retired_record;
        std::fs::write(&reg_path, serde_json::to_string(&raw).unwrap()).unwrap();
        assert!(retired_dir.exists());

        // Leaving and revisiting PageId::Plugins triggers one reload which resumes cleanup.
        app.frame.open_page(PageId::Appearance);
        let _ = ctx.frame(&mut target, &mut app);
        assert!(retired_dir.exists(), "leaving alone must not reload every frame");
        app.frame.open_page(PageId::Plugins);
        settle(&mut ctx, &mut target, &mut app);
        assert!(!retired_dir.exists(), "revisiting Plugins must resume pending cleanup");

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn load_failure_is_shown_distinct_from_empty_list_and_recovers_on_retry() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (dir, link) = setup();
        let core = link.backend().core().clone();
        let _entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        // Temporarily replace `registry.json` with a directory so `core.plugins()` fails on all platforms.
        let reg_path = dir.path().join("plugins/registry.json");
        let backup_path = dir.path().join("plugins/registry.json.bak");
        std::fs::rename(&reg_path, &backup_path).unwrap();
        std::fs::create_dir(&reg_path).unwrap();

        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::new(),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 720.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);

        let labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(
            labels.iter().any(|l| l.contains(&t::PLUGIN_LOAD_FAILED.to_string())),
            "failed load must show load error: {labels:?}"
        );
        assert!(
            !labels.iter().any(|l| l.contains(&t::PLUGIN_EMPTY_LIST.to_string())),
            "failed load must not show empty-list message"
        );

        // Restore `registry.json` and click Retry -> registered plugin appears and count recovers.
        std::fs::remove_dir(&reg_path).unwrap();
        std::fs::rename(&backup_path, &reg_path).unwrap();
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_RETRY.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(app.page.registered_count(Some(&core)), 1);
        let labels_after: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(
            labels_after.iter().any(|l| l.contains("org.astarot.prefix")),
            "recovered list must show registered plugin: {labels_after:?}"
        );

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn stopping_a_download_waits_for_the_plugin_worker_to_acknowledge_it() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::new(),
            link: Arc::clone(&link),
            dialogs: Arc::new(QueuedDialogs::new()),
            theme: SegalTheme::lilac().with_reduced_motion(true),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960., 720., 1.).unwrap();
        settle(&mut ctx, &mut target, &mut app);
        let (finish, wait) = std::sync::mpsc::channel();
        let cancel = PluginCancel::new();
        app.page.active_download = Some((cancel.clone(), std::thread::spawn(move || {
            let _ = wait.recv();
            (false, Err(PluginCatalogError::Cancelled))
        })));
        let _ = ctx.frame(&mut target, &mut app);
        let stop = t::PLUGIN_CATALOG_CANCEL_DOWNLOAD.to_string();
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &stop);
        assert!(cancel.is_cancelled());
        let stopping = |ctx: &Context| ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.role() == Role::Status && n.label() == Some("Stopping the download…")
        });
        assert!(stopping(&ctx));
        assert!(ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.role() == Role::Button && n.label() == Some(&stop) && n.is_disabled()
        }));

        finish.send(()).unwrap();
        settle(&mut ctx, &mut target, &mut app);
        assert!(!stopping(&ctx));
        assert!(app.page.take_events().is_empty());
        let _ = link.shutdown(Duration::from_secs(5));
    }

    #[test]
    fn registered_count_scans_asynchronously_without_blocking_ui_thread() {
        let (_dir, link) = setup();
        let core = link.backend().core().clone();
        let _entry = core.install_plugin(&Candidate::example(), None).unwrap().entry;
        let mut page = PluginsPage::new();
        // First call schedules the background scan and returns immediately.
        assert_eq!(page.registered_count(Some(&core)), 0);
        assert!(page.is_loading());
        let start = Instant::now();
        while page.registered_count(Some(&core)) == 0 {
            assert!(start.elapsed().as_secs() < 5, "async count scan timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(page.registered_count(Some(&core)), 1);
        assert!(!page.is_loading());
        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn the_menu_polls_the_count_but_leaves_downloads_to_the_plugins_page() {
        struct Menu(PluginsPage);
        impl cpui::App for Menu {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                assert_eq!(self.0.menu_count(ui, None), 0);
            }
        }

        let mut menu = Menu(PluginsPage::new());
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        let mut target = Offscreen::new(320., 240., 1.).unwrap();
        let now = Instant::now();
        ctx.input.time = Some(now);
        let (done, wait) = std::sync::mpsc::channel();
        menu.0.loading = Some((0, std::thread::spawn(move || {
            let _ = wait.recv();
            Err(io::Error::other("scan failed"))
        })));
        assert_eq!(ctx.frame(&mut target, &mut menu).wake, Some(now + Duration::from_millis(50)));
        done.send(()).unwrap();
        let (_, scan) = menu.0.loading.take().unwrap();
        assert!(scan.join().unwrap().is_err());

        menu.0.active_download = Some((PluginCancel::new(), std::thread::spawn(|| {
            (false, Err(PluginCatalogError::Cancelled))
        })));
        assert_eq!(ctx.frame(&mut target, &mut menu).wake, None);
        assert!(menu.0.is_loading(), "the page still has a result to collect");
    }

    #[test]
    fn v3_plugin_consent_renders_capability_checkboxes_and_requires_all_before_install() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (dir, link) = setup();
        let core = link.backend().core().clone();
        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "res.exe" } else { "res" };
        let manifest = serde_json::json!({
            "id": "org.example.stage4",
            "version": "1.0.0",
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 3,
            "kind": "text.input",
            "capabilities": ["resident", "input", "event", "actions", "network"],
            "actions": [
                {
                    "id": "sync",
                    "label": "Sync State",
                    "description": "Push current state",
                    "vr_menu": true
                }
            ],
            "nodes": [
                {
                    "id": "feed",
                    "name": "Chat Feed",
                    "description": "Brings external chat text in",
                    "category": "input",
                    "kind": "text.input"
                },
                {
                    "id": "watch",
                    "name": "Speech Watcher",
                    "description": "Subscribes to speech events",
                    "category": "extension",
                    "kind": "event.sink",
                    "events": ["speech.start"]
                }
            ]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(src.path().join(prog), b"#!/bin/sh\nexit 0\n").unwrap();

        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::new(),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 1800.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);

        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CHOOSE.to_string());
        let (key, _req) = dialogs.next_request(MAIN_WINDOW_SCOPE).expect("folder picker requested");
        dialogs.finish(&key, DialogOutcome::Picked(vec![src.path().to_path_buf()]));
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!(app.page.has_pending_consent());

        let labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(labels.iter().any(|l| l.contains("Chat Feed") && l.contains(&t::PLUGIN_KIND_TEXT_INPUT.to_string())), "{labels:?}");
        assert!(labels.iter().any(|l| l.contains("Speech Watcher") && l.contains(&t::PLUGIN_KIND_EVENT_SINK.to_string())), "{labels:?}");
        assert!(labels.iter().any(|l| l.contains("Sync State") && l.contains(&t::PLUGIN_VR_MENU_BADGE.to_string())), "{labels:?}");

        // Expect 4 base + 5 declared capability checkboxes = 9 total.
        let checkbox_count = ctx
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::CheckBox)
            .count();
        assert_eq!(checkbox_count, 9, "must show 4 base + 5 capability checkboxes");

        let expected = [
            t::PLUGIN_DATA, t::PLUGIN_RIGHTS, t::PLUGIN_BOTH_SIDES, t::PLUGIN_ONCE,
            t::PLUGIN_CAP_RESIDENT_CHECK, t::PLUGIN_CAP_INPUT_CHECK, t::PLUGIN_CAP_EVENT_CHECK,
            t::PLUGIN_CAP_ACTIONS_CHECK, t::PLUGIN_CAP_NETWORK_CHECK,
        ].map(|key| key.to_string());
        let boxes = ctx.accessibility().nodes.iter()
            .filter(|(_, n)| n.role() == Role::CheckBox)
            .map(|(_, n)| n.label().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(boxes, expected);
        let root = dir.path().join("plugins");
        let assert_unregistered = || {
            assert!(core.plugins().unwrap().is_empty());
            if root.exists() {
                assert!(root.read_dir().unwrap().next().is_none(), "files copied before consent");
            }
        };
        assert_unregistered();
        for label in &expected {
            click_label(&mut ctx, &mut target, &mut app, Role::CheckBox, label);
        }
        for (index, label) in expected.iter().enumerate() {
            click_label(&mut ctx, &mut target, &mut app, Role::CheckBox, label);
            let checks = &app.page.pending_consent.as_ref().unwrap().checks;
            assert_eq!(checks.len(), expected.len());
            for (i, checked) in checks.iter().enumerate() {
                assert_eq!(*checked, i != index, "toggling {label} changed the wrong checkbox");
            }
            let allow = t::PLUGIN_ALLOW.to_string();
            assert!(ctx.accessibility().nodes.iter()
                .find(|(_, n)| n.role() == Role::Button && n.label() == Some(&allow))
                .expect("Allow button present").1.is_disabled(), "Allow enabled without {label}");
            click_label(&mut ctx, &mut target, &mut app, Role::Button, &allow);
            assert!(app.page.has_pending_consent());
            assert_unregistered();
            click_label(&mut ctx, &mut target, &mut app, Role::CheckBox, label);
        }
        let allow_disabled_now = ctx
            .accessibility()
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(&t::PLUGIN_ALLOW.to_string()))
            .map(|(_, n)| n.is_disabled())
            .expect("Allow button present");
        assert!(!allow_disabled_now, "Allow must become enabled once all 9 checkboxes are checked");

        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_ALLOW.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert!(!app.page.has_pending_consent());
        assert_eq!(app.page.registered_count(Some(&core)), 1);
        let entries = core.plugins().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(core.check_plugin(&entries[0]), Ok(()));

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    fn make_test_archive(
        out_dir: &Path,
        id: &str,
        version: &str,
        body: &[u8],
    ) -> (std::path::PathBuf, astarot_core::plugin::ArchivePackage) {
        let src = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "demo.exe" } else { "demo" };
        let dict = b"vrchat\tVRChat\n";
        let dict_sha = "57099702c35dd85cd1039eaf42fac7a0227a27052fcece97606a19766cbaefda";
        std::fs::create_dir_all(src.path().join("data")).unwrap();
        std::fs::write(src.path().join("data/dict.tsv"), dict).unwrap();
        std::fs::write(src.path().join(prog), body).unwrap();
        let manifest = serde_json::json!({
            "id": id,
            "version": version,
            "license": "MIT",
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "program": prog,
            "protocol": 2,
            "kind": "text.final",
            "nodes": [
                {
                    "id": "transform",
                    "name": "Archive Transform",
                    "category": "transform",
                    "kind": "text.final",
                    "params": [{"key": "tag", "label": "Tag", "type": "string", "default": "[A] "}]
                },
                {
                    "id": "sink",
                    "name": "Archive Sink",
                    "category": "sink",
                    "kind": "text.sink"
                }
            ],
            "files": [{"path": "data/dict.tsv", "sha256": dict_sha}]
        });
        std::fs::write(src.path().join("plugin.json"), manifest.to_string()).unwrap();
        let out_path = out_dir.join(format!("{id}-{version}.astarot-plugin"));
        let packed = astarot_core::plugin::pack_archive(src.path(), &out_path).unwrap();
        (out_path, packed)
    }

    fn check_all_consent_boxes(ctx: &mut Context, target: &mut Offscreen, app: &mut Harness) {
        for label in [t::PLUGIN_DATA, t::PLUGIN_RIGHTS, t::PLUGIN_BOTH_SIDES, t::PLUGIN_ONCE] {
            let bounds = ctx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, n)| {
                    (n.label() == Some(label.to_string().as_str()))
                        .then(|| n.bounds())
                        .flatten()
                })
                .unwrap_or_else(|| panic!("missing checkbox {label}"));
            let pos = ((bounds.x0 + 8.0) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
            ctx.input.pointer = Some(pos);
            let _ = ctx.frame(target, app);
            ctx.input.pressed = true;
            ctx.input.down = true;
            let _ = ctx.frame(target, app);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            let _ = ctx.frame(target, app);
            ctx.input.released = false;
            let _ = ctx.frame(target, app);
        }
    }

    #[test]
    fn plugins_page_imports_astarot_plugin_archive_via_file_picker_with_hashes_and_capabilities() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let core = link.backend().core().clone();
        let pkg_dir = tempfile::tempdir().unwrap();
        let (archive_path, packed) = make_test_archive(
            pkg_dir.path(),
            "org.example.pkg_pick",
            "1",
            b"#!/bin/sh\necho '{\"text\":\"v1\"}'\n",
        );

        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::new(),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 900.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);

        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CHOOSE_PACKAGE.to_string());
        let (key, req) = dialogs.next_request(MAIN_WINDOW_SCOPE).expect("package picker requested");
        assert_eq!(req.kind, PickKind::File);
        assert!(req.filters.iter().any(|f| f.extensions.iter().any(|e| e == ARCHIVE_EXTENSION)));

        dialogs.finish(&key, DialogOutcome::Picked(vec![archive_path]));
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        // Nothing is installed before the user consents.
        assert!(core.plugins().unwrap().is_empty());
        assert!(app.page.has_pending_consent());

        let labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        let archive_prefix = &packed.archive_sha256[..16];
        let program_prefix = &packed.candidate.sha256[..16];
        assert!(labels.iter().any(|l| l.contains(archive_prefix)), "missing archive SHA-256: {labels:?}");
        assert!(labels.iter().any(|l| l.contains(program_prefix)), "missing program SHA-256: {labels:?}");
        assert!(
            labels.iter().any(|l| l.contains("Archive Transform") && l.contains(&t::PLUGIN_KIND_TEXT_FINAL.to_string())),
            "missing transform capability: {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l.contains("Archive Sink") && l.contains(&t::PLUGIN_KIND_TEXT_SINK.to_string())),
            "missing sink capability: {labels:?}"
        );
        assert!(labels.iter().any(|l| l.contains("data/dict.tsv")), "missing bundled file: {labels:?}");

        // Denying installs nothing.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_DENY.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert!(core.plugins().unwrap().is_empty());

        // Picking again and approving all 4 boxes installs the copy.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CHOOSE_PACKAGE.to_string());
        let (key, _) = dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap();
        dialogs.finish(&key, DialogOutcome::Picked(vec![pkg_dir.path().join("org.example.pkg_pick-1.astarot-plugin")]));
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        check_all_consent_boxes(&mut ctx, &mut target, &mut app);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_ALLOW.to_string());
        settle(&mut ctx, &mut target, &mut app);
        let installed = core.plugins().unwrap();
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].sha256, packed.candidate.sha256);

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn plugins_page_drag_and_drop_installs_requires_reconsent_on_update_and_rejects_bad_drops() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (_dir, link) = setup();
        let core = link.backend().core().clone();
        let pkg_dir = tempfile::tempdir().unwrap();
        let (v1_path, v1_pkg) = make_test_archive(
            pkg_dir.path(),
            "org.example.drop_demo",
            "1",
            b"#!/bin/sh\necho '{\"text\":\"v1\"}'\n",
        );
        let (v2_path, v2_pkg) = make_test_archive(
            pkg_dir.path(),
            "org.example.drop_demo",
            "2",
            b"#!/bin/sh\necho '{\"text\":\"v2\"}'\n",
        );
        let corrupt_path = pkg_dir.path().join("broken.astarot-plugin");
        std::fs::write(&corrupt_path, b"not a valid archive").unwrap();

        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::new(),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 900.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);

        // 1. Multiple dropped files -> warning, no consent dialog, nothing installed.
        ctx.input.dropped = vec![v1_path.clone(), v2_path.clone()];
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.dropped.clear();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(!app.page.has_pending_consent());
        assert!(core.plugins().unwrap().is_empty());

        // 2. Corrupt archive dropped -> warning, no consent dialog, nothing installed.
        ctx.input.dropped = vec![corrupt_path];
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.dropped.clear();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(!app.page.has_pending_consent());
        assert!(core.plugins().unwrap().is_empty());

        // 3. Valid v1 archive dropped -> opens consent modal; approving installs v1.
        ctx.input.dropped = vec![v1_path];
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.dropped.clear();
        for _ in 0..2 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!(app.page.has_pending_consent());
        assert!(core.plugins().unwrap().is_empty());
        check_all_consent_boxes(&mut ctx, &mut target, &mut app);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_ALLOW.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(core.plugins().unwrap()[0].sha256, v1_pkg.candidate.sha256);

        // 4. Dropping updated v2 archive with matching ID requires fresh re-consent.
        ctx.input.dropped = vec![v2_path.clone()];
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.dropped.clear();
        for _ in 0..2 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!(app.page.has_pending_consent());
        let labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(
            labels.iter().any(|l| l.contains(&t::PLUGIN_UPDATE_RECONSENT.to_string())),
            "update re-consent banner must appear: {labels:?}"
        );
        // Declining keeps v1 intact.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_DENY.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(core.plugins().unwrap()[0].sha256, v1_pkg.candidate.sha256);

        // Dropping v2 again and approving replaces v1 with v2.
        ctx.input.dropped = vec![v2_path];
        let _ = ctx.frame(&mut target, &mut app);
        ctx.input.dropped.clear();
        for _ in 0..2 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        check_all_consent_boxes(&mut ctx, &mut target, &mut app);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_ALLOW.to_string());
        settle(&mut ctx, &mut target, &mut app);
        let updated = core.plugins().unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].sha256, v2_pkg.candidate.sha256);
        assert!(matches!(app.page.take_events().last(), Some(PluginsEvent::Updated { .. })));

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn external_catalog_flow_enforces_consent_dual_host_and_update_reconsent() {
        let _lang = astarot_i18n::testing::use_language("en");
        use astarot_core::plugin::{
            CatalogDocument, CatalogNodeSpec, CatalogPackageSpec, CatalogPluginEntry,
        };
        use std::sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        };

        struct CountingFetcher {
            responses: Mutex<HashMap<String, Vec<u8>>>,
            metadata_hits: AtomicUsize,
            archive_hits: AtomicUsize,
        }

        impl PluginFetcher for CountingFetcher {
            fn fetch_bytes(
                &self,
                url: &str,
                _max_bytes: u64,
                _timeout: Duration,
                _allowed_hosts: Option<&[&str]>,
                _cancel: &PluginCancel,
            ) -> Result<Vec<u8>, PluginCatalogError> {
                if url.ends_with(".astarot-plugin") {
                    self.archive_hits.fetch_add(1, Ordering::SeqCst);
                } else {
                    self.metadata_hits.fetch_add(1, Ordering::SeqCst);
                }
                self.responses
                    .lock()
                    .unwrap()
                    .get(url)
                    .cloned()
                    .ok_or_else(|| PluginCatalogError::Network(format!("404 {url}")))
            }
        }

        let (_dir, link) = setup();
        let core = link.backend().core().clone();
        let pkg_dir = tempfile::tempdir().unwrap();
        let (v1_path, v1_pkg) = make_test_archive(
            pkg_dir.path(),
            "org.example.remote",
            "1.0.0",
            b"#!/bin/sh\necho '{\"text\":\"v1\"}'\n",
        );
        let (v2_path, v2_pkg) = make_test_archive(
            pkg_dir.path(),
            "org.example.remote",
            "2.0.0",
            b"#!/bin/sh\necho '{\"text\":\"v2\"}'\n",
        );

        let cat_url = "https://catalog.example.org/plugins/index.json";
        let v1_url = "https://github.com/example/remote/releases/download/v1.0.0/remote.astarot-plugin";
        let v2_url = "https://github.com/example/remote/releases/download/v2.0.0/remote.astarot-plugin";

        let make_catalog_json = |pkg: &astarot_core::plugin::ArchivePackage, url: &str| {
            serde_json::to_vec(&CatalogDocument {
                schema_version: 1,
                catalog_name: "Test External Catalog".into(),
                generated_at: "2026-12-27T00:00:00Z".into(),
                seq: None,
                expires_at: None,
                plugins: vec![CatalogPluginEntry {
                    id: pkg.candidate.manifest.id.clone(),
                    name: "Remote Demo".into(),
                    version: pkg.candidate.manifest.version.clone(),
                    summary: "External catalog test plugin".into(),
                    publisher: "Example Org".into(),
                    repository: "https://github.com/example/remote".into(),
                    license: pkg.candidate.manifest.license.clone(),
                    license_url: "https://spdx.org/licenses/MIT.html".into(),
                    restrictions: vec!["non_commercial".into()],
                    protocol: 2,
                    kind: "text.final".into(),
                    capabilities: vec!["text.final".into(), "text.sink".into()],
                    official: false,
                    nodes: vec![
                        CatalogNodeSpec {
                            id: "transform".into(),
                            name: "Archive Transform".into(),
                            description: String::new(),
                            kind: "text.final".into(),
                        },
                        CatalogNodeSpec {
                            id: "sink".into(),
                            name: "Archive Sink".into(),
                            description: String::new(),
                            kind: "text.sink".into(),
                        },
                    ],
                    packages: vec![CatalogPackageSpec {
                        os: std::env::consts::OS.into(),
                        arch: std::env::consts::ARCH.into(),
                        url: url.into(),
                        archive_sha256: pkg.archive_sha256.clone(),
                        archive_bytes: pkg.archive_bytes,
                        unpacked_bytes: pkg.candidate.total_bytes(),
                        program: pkg.candidate.manifest.program.clone(),
                        program_sha256: pkg.candidate.sha256.clone(),
                        files: pkg.candidate.manifest.files.clone(),
                    }],
                }],
            })
            .unwrap()
        };

        let fetcher = Arc::new(CountingFetcher {
            responses: Mutex::new(HashMap::from([
                (cat_url.to_owned(), make_catalog_json(&v1_pkg, v1_url)),
                (v1_url.to_owned(), std::fs::read(&v1_path).unwrap()),
                (v2_url.to_owned(), std::fs::read(&v2_path).unwrap()),
            ])),
            metadata_hits: AtomicUsize::new(0),
            archive_hits: AtomicUsize::new(0),
        });

        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::with_fetcher(fetcher.clone()),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 2200.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);

        // 1. Opening the page and saving an external catalog URL performs ZERO network requests.
        assert_eq!(fetcher.metadata_hits.load(Ordering::SeqCst), 0);
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_SHOW_FORM.to_string());
        app.page.catalog_name_input = "Community".into();
        app.page.catalog_url_input = cat_url.into();
        let _ = ctx.frame(&mut target, &mut app);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CATALOG_ADD.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(core.external_plugin_catalogs().unwrap().len(), 1);
        assert_eq!(fetcher.metadata_hits.load(Ordering::SeqCst), 0);
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);

        // 2. Refreshing the catalog fetches metadata ONLY (0 archive requests).
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CATALOG_REFRESH.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(fetcher.metadata_hits.load(Ordering::SeqCst), 1);
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);

        // 3. Clicking "Get" opens consent modal showing both hosts and different-host warning, with 0 archive requests.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CATALOG_GET.to_string());
        for _ in 0..2 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!(app.page.has_pending_consent());
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);
        let labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        let expected_cat_host =
            tr!(t::PLUGIN_CONSENT_CATALOG_HOST, host = "catalog.example.org").to_string();
        let expected_pkg_host =
            tr!(t::PLUGIN_CONSENT_PACKAGE_HOST, host = "github.com").to_string();
        let expected_restriction =
            tr!(t::PLUGIN_CONSENT_RESTRICTION_WARNING, tag = "non_commercial").to_string();
        assert!(
            labels.iter().any(|l| l.contains(&expected_cat_host)),
            "catalog host must be disclosed: {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l.contains(&expected_pkg_host)),
            "package host must be disclosed: {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l.contains(&t::PLUGIN_CONSENT_DIFFERENT_HOST.to_string())),
            "different-host warning must appear: {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l.contains(&expected_restriction)),
            "license restriction must be shown: {labels:?}"
        );

        // 4. Denying closes the modal with 0 archive requests and 0 installed plugins.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_DENY.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert!(!app.page.has_pending_consent());
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);
        assert!(core.plugins().unwrap().is_empty());

        let check_box_label = |ctx: &mut Context, target: &mut Offscreen, app: &mut Harness, label: &str| {
            let bounds = ctx
                .accessibility()
                .nodes
                .iter()
                .find_map(|(_, n)| (n.label() == Some(label)).then(|| n.bounds()).flatten())
                .unwrap_or_else(|| panic!("missing checkbox {label}"));
            let pos = ((bounds.x0 + 8.0) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
            ctx.input.pointer = Some(pos);
            let _ = ctx.frame(target, app);
            ctx.input.pressed = true;
            ctx.input.down = true;
            let _ = ctx.frame(target, app);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            let _ = ctx.frame(target, app);
            ctx.input.released = false;
            let _ = ctx.frame(target, app);
        };

        // 5. Opening again: ticking only the 4 base boxes keeps the confirm button disabled (0 archive requests).
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CATALOG_GET.to_string());
        for _ in 0..2 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        check_all_consent_boxes(&mut ctx, &mut target, &mut app);
        click_label(
            &mut ctx,
            &mut target,
            &mut app,
            Role::Button,
            &t::PLUGIN_CONSENT_DOWNLOAD_ALLOW.to_string(),
        );
        settle(&mut ctx, &mut target, &mut app);
        assert!(app.page.has_pending_consent(), "partial consent must not close or download");
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);

        // Now tick the download consent, external-unreviewed, and non_commercial restriction checkboxes.
        check_box_label(&mut ctx, &mut target, &mut app, &t::PLUGIN_CONSENT_CHECK_DOWNLOAD.to_string());
        check_box_label(&mut ctx, &mut target, &mut app, &t::PLUGIN_CONSENT_CHECK_EXTERNAL.to_string());
        check_box_label(
            &mut ctx,
            &mut target,
            &mut app,
            &tr!(t::PLUGIN_CONSENT_CHECK_RESTRICTION, tag = "non_commercial").to_string(),
        );
        click_label(
            &mut ctx,
            &mut target,
            &mut app,
            Role::Button,
            &t::PLUGIN_CONSENT_DOWNLOAD_ALLOW.to_string(),
        );
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 1);
        let installed = core.plugins().unwrap();
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].manifest.version, "1.0.0");

        // 6. Publish v2 in catalog, refresh, and verify update re-consent shows version transition.
        fetcher
            .responses
            .lock()
            .unwrap()
            .insert(cat_url.to_owned(), make_catalog_json(&v2_pkg, v2_url));
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CATALOG_REFRESH.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 1);

        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_CATALOG_UPDATE.to_string());
        for _ in 0..2 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!(app.page.has_pending_consent());
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 1);
        check_all_consent_boxes(&mut ctx, &mut target, &mut app);
        check_box_label(&mut ctx, &mut target, &mut app, &t::PLUGIN_CONSENT_CHECK_DOWNLOAD.to_string());
        check_box_label(&mut ctx, &mut target, &mut app, &t::PLUGIN_CONSENT_CHECK_EXTERNAL.to_string());
        check_box_label(
            &mut ctx,
            &mut target,
            &mut app,
            &tr!(t::PLUGIN_CONSENT_CHECK_RESTRICTION, tag = "non_commercial").to_string(),
        );
        click_label(
            &mut ctx,
            &mut target,
            &mut app,
            Role::Button,
            &t::PLUGIN_CONSENT_DOWNLOAD_ALLOW.to_string(),
        );
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 2);
        let updated = core.plugins().unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].manifest.version, "2.0.0");
        assert!(matches!(app.page.take_events().last(), Some(PluginsEvent::Updated { .. })));

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }

    #[test]
    fn official_registry_flow_verifies_signatures_updates_and_revocation_banner() {
        use astarot_core::plugin::{
            CatalogDocument, CatalogNodeSpec, CatalogPackageSpec, CatalogPluginEntry,
            OFFICIAL_REGISTRY_INDEX_SIG_URL, OFFICIAL_REGISTRY_INDEX_URL,
            OFFICIAL_REGISTRY_REVOCATIONS_SIG_URL, OFFICIAL_REGISTRY_REVOCATIONS_URL,
            RevocationDocument, RevocationEntry, RevocationSeverity,
        };
        use std::process::Command;
        use std::sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        };

        struct MapFetcher {
            responses: Mutex<HashMap<String, Vec<u8>>>,
            archive_hits: AtomicUsize,
        }
        impl PluginFetcher for MapFetcher {
            fn fetch_bytes(
                &self,
                url: &str,
                _max_bytes: u64,
                _timeout: Duration,
                _allowed_hosts: Option<&[&str]>,
                _cancel: &PluginCancel,
            ) -> Result<Vec<u8>, PluginCatalogError> {
                if url.ends_with(".astarot-plugin") {
                    self.archive_hits.fetch_add(1, Ordering::SeqCst);
                }
                self.responses
                    .lock()
                    .unwrap()
                    .get(url)
                    .cloned()
                    .ok_or_else(|| PluginCatalogError::Network(format!("404 {url}")))
            }
        }

        // Generate an ephemeral minisign keypair for signing official metadata in this UI test.
        let key_dir = tempfile::tempdir().unwrap();
        let gen_script = r#"
import base64, os, subprocess, sys
from pathlib import Path
td = Path(sys.argv[1])
p8 = bytes.fromhex("302e020100300506032b657004220420")
spki_p = bytes.fromhex("302a300506032b6570032100")
seed = os.urandom(32)
kid = os.urandom(8)
(td / "seed.bin").write_bytes(seed)
(td / "kid.bin").write_bytes(kid)
spki = subprocess.run(["openssl", "pkey", "-inform", "DER", "-pubout", "-outform", "DER"], input=p8 + seed, capture_output=True, check=True).stdout
pub = spki[len(spki_p):]
(td / "pub.txt").write_text(f"untrusted comment: minisign public key: {kid[::-1].hex().upper()}\n{base64.b64encode(b'Ed' + kid + pub).decode('ascii')}\n", encoding="ascii")
"#;
        assert!(Command::new("python3").arg("-c").arg(gen_script).arg(key_dir.path()).status().unwrap().success());
        let pub_key = std::fs::read_to_string(key_dir.path().join("pub.txt")).unwrap();

        let sign_payload = |payload: &[u8], tc: &str| -> Vec<u8> {
            std::fs::write(key_dir.path().join("payload.bin"), payload).unwrap();
            let s = r#"
import base64, hashlib, subprocess, sys
from pathlib import Path
td = Path(sys.argv[1])
tc = sys.argv[2]
p8 = bytes.fromhex("302e020100300506032b657004220420")
seed = (td / "seed.bin").read_bytes()
kid = (td / "kid.bin").read_bytes()
(td / "k.der").write_bytes(p8 + seed)
def sr(d):
    (td / "m.bin").write_bytes(d)
    subprocess.run(["openssl", "pkeyutl", "-sign", "-inkey", str(td / "k.der"), "-keyform", "DER", "-rawin", "-in", str(td / "m.bin"), "-out", str(td / "s.bin")], check=True, capture_output=True)
    return (td / "s.bin").read_bytes()
sig = sr(hashlib.blake2b((td / "payload.bin").read_bytes(), digest_size=64).digest())
gsig = sr(sig + tc.encode("utf-8"))
sys.stdout.write("untrusted comment: test\n" + base64.b64encode(b"ED" + kid + sig).decode("ascii") + "\ntrusted comment: " + tc + "\n" + base64.b64encode(gsig).decode("ascii") + "\n")
"#;
            let out = Command::new("python3").arg("-c").arg(s).arg(key_dir.path()).arg(tc).output().unwrap();
            assert!(out.status.success());
            out.stdout
        };

        let (_dir, link) = setup();
        let core = link.backend().core().clone();
        let pkg_dir = tempfile::tempdir().unwrap();
        let (v1_path, v1_pkg) = make_test_archive(
            pkg_dir.path(),
            "org.astarot.official.ui_demo",
            "1.0.0",
            b"#!/bin/sh\necho '{\"text\":\"v1\"}'\n",
        );
        // Install v1 locally so we can verify emergency revocation banner + file retention.
        let installed = core.install_plugin(&v1_pkg.candidate, None).unwrap();
        let pkg_url = "https://github.com/kein5/astarot-plugin-registry/releases/download/v1/demo.astarot-plugin";
        let exp = "2099-01-01T00:00:00Z";

        let index_bytes = serde_json::to_vec(&CatalogDocument {
            schema_version: 1,
            catalog_name: "ASTAROT Official Plugin Registry".into(),
            generated_at: "2026-12-27T00:00:00Z".into(),
            seq: Some(5),
            expires_at: Some(exp.into()),
            plugins: vec![CatalogPluginEntry {
                id: "org.astarot.official.ui_demo".into(),
                name: "Official UI Demo".into(),
                version: "1.0.0".into(),
                summary: "Curated official sample".into(),
                publisher: "ASTAROT Project".into(),
                repository: "https://github.com/kein5/astarot".into(),
                license: "MIT".into(),
                license_url: "https://spdx.org/licenses/MIT.html".into(),
                restrictions: Vec::new(),
                protocol: 2,
                kind: "text.final".into(),
                capabilities: vec!["text.final".into(), "text.sink".into()],
                official: true,
                nodes: vec![
                    CatalogNodeSpec { id: "transform".into(), name: "Archive Transform".into(), description: String::new(), kind: "text.final".into() },
                    CatalogNodeSpec { id: "sink".into(), name: "Archive Sink".into(), description: String::new(), kind: "text.sink".into() },
                ],
                packages: vec![CatalogPackageSpec {
                    os: std::env::consts::OS.into(),
                    arch: std::env::consts::ARCH.into(),
                    url: pkg_url.into(),
                    archive_sha256: v1_pkg.archive_sha256.clone(),
                    archive_bytes: v1_pkg.archive_bytes,
                    unpacked_bytes: v1_pkg.candidate.total_bytes(),
                    program: v1_pkg.candidate.manifest.program.clone(),
                    program_sha256: v1_pkg.candidate.sha256.clone(),
                    files: v1_pkg.candidate.manifest.files.clone(),
                }],
            }],
        })
        .unwrap();

        let rev_bytes = serde_json::to_vec(&RevocationDocument {
            schema_version: 1,
            generated_at: "2026-12-27T00:00:00Z".into(),
            seq: 5,
            expires_at: exp.into(),
            entries: vec![RevocationEntry {
                plugin_id: "org.astarot.official.ui_demo".into(),
                version: Some("1.0.0".into()),
                sha256: Some(installed.entry.sha256.clone()),
                severity: RevocationSeverity::Revoked,
                reason: "Emergency security revocation test".into(),
                issued_at: "2026-12-27T00:00:00Z".into(),
                replacement_id: None,
            }],
        })
        .unwrap();

        let fetcher = Arc::new(MapFetcher {
            responses: Mutex::new(HashMap::from([
                (OFFICIAL_REGISTRY_INDEX_URL.to_owned(), index_bytes.clone()),
                (
                    OFFICIAL_REGISTRY_INDEX_SIG_URL.to_owned(),
                    sign_payload(&index_bytes, &format!("timestamp:1798372800\tfile:index.json\tseq:5\texpires_at:{exp}")),
                ),
                (OFFICIAL_REGISTRY_REVOCATIONS_URL.to_owned(), rev_bytes.clone()),
                (
                    OFFICIAL_REGISTRY_REVOCATIONS_SIG_URL.to_owned(),
                    sign_payload(&rev_bytes, &format!("timestamp:1798372800\tfile:revocations.json\tseq:5\texpires_at:{exp}")),
                ),
                (pkg_url.to_owned(), std::fs::read(&v1_path).unwrap()),
            ])),
            archive_hits: AtomicUsize::new(0),
        });

        let dialogs = Arc::new(QueuedDialogs::new());
        let mut frame = SettingsFrame::new();
        frame.open_page(PageId::Plugins);
        let mut app = Harness {
            frame,
            page: PluginsPage::with_fetcher_and_key(fetcher.clone(), pub_key),
            link: Arc::clone(&link),
            dialogs: Arc::clone(&dialogs),
            theme: SegalTheme::lilac(),
        };
        let mut ctx = Context::new(app.theme.to_cpui_theme());
        let mut target = Offscreen::new(960.0, 2200.0, 1.0).unwrap();
        settle(&mut ctx, &mut target, &mut app);

        // Clicking "Check official registry and updates" verifies signatures, enforces revocation,
        // downloads 0 archive bytes, shows the emergency revocation banner, and keeps files on disk.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_OFFICIAL_CHECK.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert_eq!(fetcher.archive_hits.load(Ordering::SeqCst), 0);

        let labels: Vec<String> = ctx
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
            .collect();
        assert!(
            labels.iter().any(|l| l.contains(&t::PLUGIN_STATUS_REVOKED.to_string())),
            "emergency revocation banner must appear on installed card: {labels:?}"
        );
        assert!(
            !labels.iter().any(|l| l == &t::PLUGIN_ALLOW_EXISTING.to_string()),
            "blind re-allow button must not appear for revoked plugin"
        );
        // Copy files remain intact until the user manually clicks Remove.
        assert_eq!(core.plugins().unwrap().len(), 1);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_REMOVE.to_string());
        let _ = ctx.frame(&mut target, &mut app);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_DELETE_CONFIRM.to_string());
        settle(&mut ctx, &mut target, &mut app);
        assert!(core.plugins().unwrap().is_empty());

        let _ = link.shutdown(std::time::Duration::from_secs(5));
    }
}
