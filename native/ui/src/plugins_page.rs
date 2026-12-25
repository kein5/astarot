//! The dedicated Plugins page in Settings (`PageId::Plugins`).
//!
//! Registering, listing, inspecting status, updating, removing and installing the bundled example
//! all live here (ADR-023, Decision 2). Permission is asked once before anything is copied, with
//! every declared node name and functional type listed in the dialog (Decision 3).

use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::Arc;

use astarot_core::controller::Core;
use astarot_core::plugin::{Candidate, Entry, Refusal};
use astarot_i18n::keys::node_graph::stage2 as t;
use astarot_i18n::tr;
use astarot_platform::{DialogKey, DialogOutcome, DialogService, PickKind, PickRequest};
use cpui::{FontWeight, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, dialog, setting_group, status_readout};

use crate::node_graph::catalog::{PluginConsent, plugin_declared_node_lines, show_plugin_consent_body};
use crate::settings_frame::{PageUi, sections};

/// Modal dialog key for confirming registration, update, or legacy copy permission.
pub const CONSENT_DIALOG: &str = "plugins-consent";
const PICKER_KEY: &str = "settings-plugins";
const EXAMPLE_ID: &str = "org.astarot.prefix";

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

#[derive(Debug, Clone)]
struct PendingPluginConsent {
    asked: PluginConsent,
    checks: Vec<bool>,
}

/// State of the Plugins management page in Settings.
#[derive(Debug, Default)]
pub struct PluginsPage {
    entries: Option<Vec<Entry>>,
    statuses: HashMap<String, Result<(), Refusal>>,
    picker: Option<Option<Entry>>,
    pending_consent: Option<PendingPluginConsent>,
    deleting: Option<Entry>,
    notice: Option<(ReadoutTone, String)>,
    events: Vec<PluginsEvent>,
}

impl PluginsPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Invalidates the cached list so the next frame reloads from the core.
    pub fn refresh(&mut self) {
        self.entries = None;
        self.statuses.clear();
    }

    /// Number of currently registered plugins, for the Settings menu summary.
    pub fn registered_count(&mut self, core: Option<&Core>) -> usize {
        if let Some(entries) = &self.entries {
            return entries.len();
        }
        let Some(core) = core else {
            return 0;
        };
        self.reload(core);
        self.entries.as_ref().map_or(0, Vec::len)
    }

    /// Drains committed plugin events so `SettingsApp` can synchronize open workflows.
    pub fn take_events(&mut self) -> Vec<PluginsEvent> {
        std::mem::take(&mut self.events)
    }

    /// Whether the page currently has a consent confirmation pending.
    pub fn has_pending_consent(&self) -> bool {
        self.pending_consent.is_some()
    }

    /// Resets transient confirmation state when leaving the page.
    pub fn left(&mut self) {
        self.deleting = None;
    }

    fn reload(&mut self, core: &Core) {
        let entries = core.plugins().unwrap_or_default();
        self.statuses = entries
            .iter()
            .map(|entry| (entry.manifest.id.clone(), core.check_plugin(entry)))
            .collect();
        self.entries = Some(entries);
    }

    fn poll_picker(&mut self, ui: &mut Ui<'_>, dialogs: &dyn DialogService) {
        let key = DialogKey::new(PICKER_KEY);
        let Some(outcome) = dialogs.take_outcome(&key) else {
            return;
        };
        let Some(replace) = self.picker.take() else {
            return;
        };
        let candidate = match outcome {
            DialogOutcome::Cancelled => return,
            DialogOutcome::Picked(paths) if paths.len() == 1 => Candidate::read(&paths[0]).ok(),
            _ => None,
        };
        match candidate {
            Some(program) if replace.as_ref().is_none_or(|old| old.manifest.id == program.manifest.id) => {
                self.notice = None;
                self.open_consent(ui, PluginConsent::Register { program, replace });
            }
            _ => {
                self.notice = Some((ReadoutTone::Warning, t::PLUGIN_INVALID.to_string()));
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
        self.poll_picker(ui, dialogs);

        if let Some(core) = core && self.entries.is_none() {
            self.reload(core);
        }

        let locked = core.is_none() || self.picker.is_some();
        let entries = self.entries.clone().unwrap_or_default();
        let statuses = self.statuses.clone();
        let deleting = self.deleting.clone();

        let mut pick: Option<Option<Entry>> = None;
        let mut register_example = false;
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

            setting_group(ui, theme, &t::PLUGIN_REGISTER_SECTION.to_string(), |ui| {
                ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                    ui.row()
                        .w_fill()
                        .flex_wrap()
                        .gap(theme.spacing.small)
                        .items_center()
                        .children(|ui| {
                            // i18n-exempt: the manifest file name
                            ui.text("plugin.json").mono().text_size(theme.typography.description);
                            let choose = ui
                                .button(t::PLUGIN_CHOOSE.to_string())
                                .small()
                                .outline()
                                .disabled(locked)
                                .response();
                            page.tab_stop(&choose);
                            if choose.clicked() && !locked {
                                pick = Some(None);
                            }
                        });

                    if !entries.iter().any(|entry| entry.manifest.id == EXAMPLE_ID) {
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
                if entries.is_empty() {
                    ui.text(tr!(t::PLUGIN_EMPTY_LIST))
                        .w_fill()
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.description_text);
                } else {
                    ui.column().w_fill().gap(theme.spacing.medium).children(|ui| {
                        for entry in &entries {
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
                                            None => {}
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
                                                    let update = ui
                                                        .button(t::PLUGIN_REPLACE.to_string())
                                                        .small()
                                                        .outline()
                                                        .disabled(locked)
                                                        .response();
                                                    page.tab_stop(&update);
                                                    if update.clicked() && !locked {
                                                        pick = Some(Some(entry.clone()));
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
            });
        });

        if let Some(replace) = pick {
            if dialogs
                .request(DialogKey::new(PICKER_KEY), PickRequest::new(PickKind::Folder))
                .is_ok()
            {
                self.picker = Some(replace);
            } else {
                self.notice = Some((ReadoutTone::Warning, t::PLUGIN_INVALID.to_string()));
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
            self.open_consent(ui, PluginConsent::Allow { entry, turn_on: false });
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
                        self.reload(core);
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

    fn commit_consent(&mut self, core: &Core, asked: PluginConsent) {
        match asked {
            PluginConsent::Register { program, replace } => {
                let is_update = replace.is_some();
                match core.install_plugin(&program, replace.as_ref()) {
                    Ok(installed) => {
                        self.reload(core);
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
            PluginConsent::Allow { entry, .. } => match core.allow_plugin(&entry) {
                Ok(()) => {
                    self.notice = None;
                    self.reload(core);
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
            let theme = self.theme.clone();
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
                }
            });
        }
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
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }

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
        assert!(!app.page.has_pending_consent());
        assert_eq!(core.plugins().unwrap().len(), 1);
        assert_eq!(app.page.registered_count(Some(&core)), 1);
        let events = app.page.take_events();
        assert!(matches!(events.as_slice(), [PluginsEvent::Registered(_)]));

        // Two-step removal deletes the copy and emits Removed.
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_REMOVE.to_string());
        assert_eq!(core.plugins().unwrap().len(), 1);
        click_label(&mut ctx, &mut target, &mut app, Role::Button, &t::PLUGIN_DELETE_CONFIRM.to_string());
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
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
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
}
