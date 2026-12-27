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
use astarot_core::plugin::{ARCHIVE_EXTENSION, Candidate, Entry, Refusal};
use astarot_i18n::keys::node_graph::stage2 as t;
use astarot_i18n::tr;
use astarot_platform::{DialogKey, DialogOutcome, DialogService, FileFilter, PickKind, PickRequest};
use cpui::{FontWeight, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, dialog, setting_group, status_readout};

use crate::node_graph::catalog::{PluginConsent, plugin_declared_node_lines, show_plugin_consent_body};
use crate::settings_frame::{PageUi, sections};

/// Modal dialog key for confirming registration, update, or legacy copy permission.
pub const CONSENT_DIALOG: &str = "plugins-consent";
const PICKER_KEY: &str = "settings-plugins";
const EXAMPLE_ID: &str = "org.astarot.prefix";
const FAILED_RETRY_INTERVAL: Duration = Duration::from_secs(2);

type LoadOutput = io::Result<(Vec<Entry>, HashMap<String, Result<(), Refusal>>)>;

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
    },
    /// Last load failed (e.g. unreadable `registry.json`), kept distinct from an empty list.
    Failed { at: Instant },
}

/// State of the Plugins management page in Settings.
#[derive(Debug, Default)]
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
}

impl PluginsPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Invalidates the cached list so the next frame reloads asynchronously from the core.
    pub fn refresh(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.state = ListState::Unloaded;
        self.needs_revisit_reload = false;
    }

    /// Whether a background listing/verification scan is currently running.
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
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
            Ok(Ok((entries, statuses))) => {
                self.state = ListState::Loaded { entries, statuses };
            }
            Ok(Err(_)) | Err(_) => {
                self.state = ListState::Failed { at: Instant::now() };
            }
        }
        true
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
                Ok((entries, statuses))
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
        if self.poll_load() {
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
        if self.loading.is_some() {
            ui.request_repaint_after(Duration::from_millis(50));
        }

        let locked = core.is_none() || self.picker.is_some();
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
        let load_failed = matches!(self.state, ListState::Failed { .. });
        let (entries, statuses) = match &self.state {
            ListState::Loaded { entries, statuses } => (Some(entries.clone()), statuses.clone()),
            ListState::Unloaded | ListState::Failed { .. } => (None, HashMap::new()),
        };
        let deleting = self.deleting.clone();

        let mut pick: Option<(PickerMode, Option<Entry>)> = None;
        let mut register_example = false;
        let mut retry_load = false;
        let mut allow_existing: Option<Entry> = None;
        let mut ask_delete: Option<Entry> = None;
        let mut cancel_delete = false;
        let mut confirm_delete: Option<Entry> = None;

        page.section(ui, sections::PLUGINS, |ui, page| {
            ui.text(tr!(t::PLUGIN_MANAGE_DESC))
                .w_fill()
                .text_size(theme.typography.description)
                .text_color(theme.palette.description_text);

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
                        status_readout(ui, theme, ReadoutTone::Warning, &summary);
                        if choice.kind == "screen.region" {
                            let prompt = t::PLUGIN_MEDIA_REGION.to_string();
                            ui.text(&prompt).w_fill();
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
            setting_group(ui, theme, &t::PLUGIN_REGISTER_SECTION.to_string(), |ui| {
                ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                    ui.row()
                        .w_fill()
                        .flex_wrap()
                        .gap(theme.spacing.small)
                        .items_center()
                        .children(|ui| {
                            let choose_pkg = ui
                                .button(t::PLUGIN_CHOOSE_PACKAGE.to_string())
                                .small()
                                .primary()
                                .disabled(locked)
                                .response();
                            page.tab_stop(&choose_pkg);
                            if choose_pkg.clicked() && !locked {
                                pick = Some((PickerMode::Package, None));
                            }
                            let choose = ui
                                .button(t::PLUGIN_CHOOSE.to_string())
                                .small()
                                .outline()
                                .disabled(locked)
                                .response();
                            page.tab_stop(&choose);
                            if choose.clicked() && !locked {
                                pick = Some((PickerMode::Folder, None));
                            }
                        });

                    let drop_border = if file_hover {
                        theme.palette.primary
                    } else {
                        theme.palette.border
                    };
                    let drop_text = if file_hover {
                        t::PLUGIN_DROP_ACTIVE.to_string()
                    } else {
                        t::PLUGIN_DROP_HINT.to_string()
                    };
                    ui.column()
                        .w_fill()
                        .bg(theme.palette.surface)
                        .rounded(theme.radii.control)
                        .border(if file_hover { 2.0 } else { 1.0 }, drop_border)
                        .p(theme.spacing.small)
                        .children(|ui| {
                            ui.text(&drop_text)
                                .w_fill()
                                .text_size(theme.typography.description)
                                .text_color(if file_hover {
                                    theme.palette.text
                                } else {
                                    theme.palette.description_text
                                });
                        });

                    let example_registered = entries
                        .as_ref()
                        .is_some_and(|list| list.iter().any(|entry| entry.manifest.id == EXAMPLE_ID));
                    if !example_registered {
                        ui.row()
                            .w_fill()
                            .flex_wrap()
                            .gap(theme.spacing.small)
                            .items_center()
                            .children(|ui| {
                                ui.text(tr!(t::PLUGIN_EXAMPLE))
                                    .text_size(theme.typography.body);
                                let register = ui
                                    .button(t::PLUGIN_REGISTER.to_string())
                                    .small()
                                    .outline()
                                    .disabled(locked)
                                    .response();
                                page.tab_stop(&register);
                                if register.clicked() && !locked {
                                    register_example = true;
                                }
                            });
                    }
                });
            });

            setting_group(ui, theme, &t::PLUGIN_REGISTERED_SECTION.to_string(), |ui| {
                if checking {
                    status_readout(ui, theme, ReadoutTone::Info, &t::PLUGIN_CHECKING.to_string());
                }
                if load_failed {
                    ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                        status_readout(ui, theme, ReadoutTone::Failed, &t::PLUGIN_LOAD_FAILED.to_string());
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
                    });
                } else if let Some(entries) = &entries {
                    if entries.is_empty() {
                        ui.text(tr!(t::PLUGIN_EMPTY_LIST))
                            .w_fill()
                            .text_size(theme.typography.description)
                            .text_color(theme.palette.description_text);
                    } else {
                        ui.column().w_fill().gap(theme.spacing.medium).children(|ui| {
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
                                                    status_readout(ui, theme, ReadoutTone::Info, &t::PLUGIN_READY.to_string());
                                                }
                                                Some(Err(Refusal::NotAllowed(_))) => {
                                                    status_readout(ui, theme, ReadoutTone::Warning, &t::PLUGIN_MISSING.to_string());
                                                }
                                                Some(Err(_)) => {
                                                    status_readout(ui, theme, ReadoutTone::Failed, &t::PLUGIN_STATUS_DAMAGED.to_string());
                                                }
                                                None => {
                                                    status_readout(ui, theme, ReadoutTone::Info, &t::PLUGIN_CHECKING.to_string());
                                                }
                                            }

                                            ui.column().w_fill().gap(2.0).children(|ui| {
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
                                            });

                                            if !entry.manifest.files.is_empty() {
                                                ui.column().w_fill().gap(2.0).children(|ui| {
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
                                                });
                                            }

                                            ui.row()
                                                .w_fill()
                                                .flex_wrap()
                                                .gap(theme.spacing.small)
                                                .children(|ui| {
                                                    if matches!(status, Some(Err(Refusal::NotAllowed(_)))) {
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
                        });
                    }
                }
            });
        });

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
                    ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                        decision = show_plugin_consent_body(
                            ui,
                            theme,
                            None,
                            &pending.asked,
                            &mut pending.checks,
                        );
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
            ListState::Loaded { entries, statuses } => {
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
                };
            }
        }
    }

    fn remove_cached_entry(&mut self, id: &str) {
        if let ListState::Loaded { entries, statuses } = &mut self.state {
            entries.retain(|e| e.manifest.id != id);
            statuses.remove(id);
        }
    }

    fn commit_consent(&mut self, core: &Arc<Core>, asked: PluginConsent) {
        let manifest = asked.program().0;
        let grants = if manifest.kind == "media" { manifest.required_capabilities() } else { Default::default() };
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
}
