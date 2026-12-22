//! The Resources page: live memory usage, safe-mode budget lines, per-feature estimates, and
//! safe-mode holds on one shared scale.
//!
//! - Live measurement (`resource_usage`) is queried only while this page is visible, every
//!   [`POLL_EVERY`] (2 s, strictly longer than the core's 1.5 s cache cooldown). Leaving the page
//!   cancels pending reads and schedules no further repaints.
//! - Actual OS/GPU usage and safe-mode steady-state estimates are drawn on separate tracks over
//!   the exact same physical capacity ruler (`0 .. size`), cut by one vertical budget line
//!   (`size - deduction_gib`), so the two are never confused.
//! - Color never carries meaning alone: segments differ by shape/hatching, carry legends with
//!   tabular values, and every feature row is keyboard-focusable to preview its impact on the
//!   graph without hovering.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_core::controller::readiness::Feature as CoreFeature;
use astarot_core::controller::resource_budget::{
    CpuLoad, Load, Outlook, Resource, SafeModeHoldRecord,
};
use astarot_core::gpu_memory::AppUsage;
use astarot_core::process_usage::CpuShare;
use astarot_i18n::keys::config_page::advanced_settings as adv_text;
use astarot_i18n::keys::cpui::resources as text;
use astarot_i18n::keys::{resource_forecast as forecast_text, resource_usage as usage_text};
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Color, Font, FontWeight, IconName, LineCap, Path, Rect, Sizing, StrokeStyle, Ui};
use segal_cpui::setting_surface::{setting_group, setting_surface};
use segal_cpui::{ReadoutTone, SegalTheme, status_readout, tint_over};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::feature_switches::{Block, Feature};
use crate::io_flow::format_bytes;
use crate::setting_rows::{ChoiceRow, SwitchRow, Writes, choice_row, switch_row};
use crate::settings_frame::{PageId, PageUi, sections};

/// Live refresh interval while the Resources page is open.
///
/// Strictly longer than `astarot_core::controller::gpu_memory::REFRESH` (1500 ms) so each tick
/// starts at most one background OS/GPU reading and keeps polling overhead negligible.
pub const POLL_EVERY: Duration = Duration::from_millis(2000);

/// Valid reserve deductions in GiB (0..=8), matching `advanced_page.rs`.
const BUDGET_DEDUCTIONS_GIB: [i64; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];

#[cfg(test)]
const GIB: u64 = 1 << 30;

/// Search / reveal row ids on this page.
pub mod rows {
    pub const GRAPH: &str = "resources.graph";
    pub const SAFE_MODE: &str = "resources.safe_mode";
    pub const BUDGET_DEDUCTION: &str = "resources.budget_deduction";
}

/// Measurement phase reported by `/get/data/resource_usage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UsageState {
    #[default]
    Measuring,
    Ready,
    Unsupported,
    Failed,
}

pub use astarot_core::controller::resource_usage::{Level as UsageLevel, Memory as MeasuredMemory};
use astarot_core::controller::resource_usage::{MAX_READING_AGE, level};

/// Parsed live reading from `/get/data/resource_usage`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UsageReading {
    pub state: UsageState,
    pub age_ms: Option<u64>,
    pub gpu_name: Option<String>,
    pub vram: Option<MeasuredMemory>,
    pub ram: Option<MeasuredMemory>,
    pub cpu: Option<CpuShare>,
    pub level: Option<UsageLevel>,
}

impl UsageReading {
    pub fn parse(value: &Value) -> Self {
        let state = match value.get("state").and_then(Value::as_str) {
            Some("ready") => UsageState::Ready,
            Some("unsupported") => UsageState::Unsupported,
            Some("failed") => UsageState::Failed,
            _ => UsageState::Measuring,
        };
        let age_ms = value.get("age_ms").and_then(Value::as_u64);
        let ram = value.get("ram").and_then(parse_memory);
        let (gpu_name, vram) = match value.get("vram").filter(|v| v.is_object()) {
            Some(v) => (
                v.get("gpu").and_then(Value::as_str).map(str::to_owned),
                v.get("memory").and_then(parse_memory),
            ),
            None => (None, None),
        };
        let cpu = value.get("cpu").and_then(|c| {
            Some(CpuShare {
                speech: c.get("speech")?.as_f64()?,
                conversion: c.get("conversion")?.as_f64()?,
                other: c.get("other")?.as_f64()?,
            })
        });
        let level = match value.get("level").and_then(Value::as_str) {
            Some("within") => Some(UsageLevel::Within),
            Some("over_line") => Some(UsageLevel::OverLine),
            Some("nearly_full") => Some(UsageLevel::NearlyFull),
            _ => None,
        };
        Self {
            state,
            age_ms,
            gpu_name,
            vram,
            ram,
            cpu,
            level,
        }
    }
}

fn parse_memory(value: &Value) -> Option<MeasuredMemory> {
    let app = value.get("app")?;
    Some(MeasuredMemory {
        app: AppUsage {
            speech: app.get("speech")?.as_u64()?,
            conversion: app.get("conversion")?.as_u64()?,
            other: app.get("other")?.as_u64()?,
        },
        size: value.get("size").and_then(Value::as_u64),
        used: value.get("used").and_then(Value::as_u64),
        line: value.get("line").and_then(Value::as_u64),
    })
}

/// One switch currently held off by safe mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldFeature {
    pub feature: Feature,
    pub resource: Resource,
    pub predicted_bytes: u64,
    pub limit_bytes: u64,
    pub adds_bytes: u64,
}

/// Everything the Resources page renders for one frame.
#[derive(Debug, Clone, Default)]
pub struct ResourcesSnapshot {
    pub usage: UsageReading,
    pub outlook: Option<Outlook>,
    pub model_labels: [Option<String>; 6],
    pub held: Vec<HeldFeature>,
    pub hold_history: Vec<SafeModeHoldRecord>,
    pub translation_reloading: bool,
    pub safe_mode: bool,
    pub deduction_gib: i64,
}

impl ResourcesSnapshot {
    fn limits(&self) -> (Option<u64>, Option<u64>) {
        self.outlook.map_or((None, None), |o| {
            astarot_core::controller::resource_budget::Budget::limits(o.machine, self.deduction_gib)
        })
    }

    fn capacity_changed(&self, resource: Resource) -> bool {
        let Some(o) = self.outlook else { return false };
        let (gate, live) = match resource {
            Resource::Vram => (o.machine.gpu, &self.usage.vram),
            Resource::Ram => (o.machine.ram, &self.usage.ram),
        };
        gate.zip(live.as_ref().and_then(|m| m.size))
            .is_some_and(|(a, b)| a != b)
    }

    fn apply_limits(&mut self) {
        let (gpu, ram) = self.limits();
        if let Some(o) = &mut self.outlook {
            (o.vram_limit, o.ram_limit) = (gpu, ram);
        }
        if let Some(m) = &mut self.usage.vram {
            m.line = gpu;
        }
        if let Some(m) = &mut self.usage.ram {
            m.line = ram;
        }
        self.usage.level = level(
            &self
                .usage
                .vram
                .iter()
                .chain(&self.usage.ram)
                .collect::<Vec<_>>(),
        );
    }
}

/// What the user asked the host to do on this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourcesAction {
    OpenPage(PageId),
}

// Model validation can open files. Keep at most one assessment in flight even
// across page changes, and never wait for it on the drawing thread.
struct Assessment {
    reply: std::sync::mpsc::Receiver<ResourcesSnapshot>,
    started: Instant,
    discard: bool,
}

fn assess(core: &std::sync::Arc<astarot_core::controller::Core>) -> ResourcesSnapshot {
    let safe_mode = core.config().read(keys::SAFE_MODE);
    let deduction_gib = core.config().read(keys::RESOURCE_BUDGET_DEDUCTION_GIB);
    let outlook = core.resource_outlook();
    let model_labels = core.configured_model_labels();
    let readiness = core.feature_readiness();
    ResourcesSnapshot {
        outlook,
        model_labels,
        held: parse_held_features(&readiness, outlook.as_ref()),
        hold_history: core.safe_mode_hold_history(),
        translation_reloading: core.local_translation_reloading(),
        safe_mode,
        deduction_gib,
        ..Default::default()
    }
}

/// State of the Resources settings page.
#[derive(Default)]
pub struct ResourcesPage {
    writes: Writes,
    usage_read: RequestSlot,
    asked: Option<Instant>,
    usage: UsageReading,
    received: Option<Instant>,
    assessment: Option<Assessment>,
    cached: ResourcesSnapshot,
    assessed: Option<Instant>,
    /// Off feature selected to preview its "+feature" impact on the VRAM/RAM estimate bars.
    preview: Option<Feature>,
    /// Optional fixed snapshot injected by tests without a live core.
    test_snapshot: Option<ResourcesSnapshot>,
}

impl ResourcesPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Injects a fixed snapshot for deterministic headless UI and screenshot tests.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, snapshot: ResourcesSnapshot) {
        self.test_snapshot = Some(snapshot);
    }

    /// Sets which off feature is previewed on the graph (for tests).
    #[doc(hidden)]
    pub fn set_preview_for_test(&mut self, feature: Option<Feature>) {
        self.preview = feature;
    }

    /// Currently previewed off feature, if any.
    pub fn preview(&self) -> Option<Feature> {
        self.preview
    }

    /// Whether a live measurement poll is currently in flight.
    pub fn is_polling(&self) -> bool {
        self.usage_read.is_pending()
    }

    /// Called while the page is visible. Polls `/get/data/resource_usage` at most once per
    /// [`POLL_EVERY`] and returns
    /// how long until the next poll is due.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        if self.test_snapshot.is_some() {
            return None;
        }
        let _ = self.writes.poll(link);
        if !link.is_ready() {
            self.left();
            return None;
        }
        self.collect_assessment();
        if let Some((received, reply)) = self.usage_read.poll_timed(link) {
            self.received = Some(received);
            self.usage = match reply.outcome {
                Ok(value) => UsageReading::parse(&value),
                Err(_) => UsageReading {
                    state: UsageState::Failed,
                    ..Default::default()
                },
            };
        }
        let every = POLL_EVERY;
        let due = self
            .asked
            .is_none_or(|asked| now.saturating_duration_since(asked) >= every);
        if due && !self.usage_read.is_pending() {
            self.asked = Some(now);
            if self.assessment.is_none() {
                let core = link.backend().core().clone();
                let (tx, reply) = std::sync::mpsc::sync_channel(1);
                if std::thread::Builder::new()
                    .name("resource-assessment".into())
                    .spawn(move || {
                        let _ = tx.send(assess(&core));
                    })
                    .is_ok()
                {
                    self.assessment = Some(Assessment {
                        started: now,
                        reply,
                        discard: false,
                    });
                } else {
                    self.cached = ResourcesSnapshot::default();
                }
            }
            self.usage_read
                .send(link, &endpoint::get_data("resource_usage"), None);
        }
        if self.assessment.is_some() {
            return Some(Duration::from_millis(100));
        }
        if self.usage_read.is_pending() && due {
            return Some(every);
        }
        Some(self.asked.map_or(Duration::ZERO, |asked| {
            (asked + every).saturating_duration_since(now)
        }))
    }

    /// Called when the user navigates away from the Resources page, hides the window to tray, or
    /// minimizes it. Drops the pending reply and stops scheduling new measurements.
    pub fn left(&mut self) {
        self.usage_read.cancel();
        self.asked = None;
        self.received = None;
        self.assessed = None;
        self.usage = UsageReading::default();
        self.cached = ResourcesSnapshot::default();
        if let Some(task) = &mut self.assessment {
            task.discard = true;
        }
    }

    fn collect_assessment(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(task) = &self.assessment else { return };
        match task.reply.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(snapshot) if !task.discard => {
                self.assessed = Some(task.started);
                self.cached = snapshot;
            }
            _ => self.cached = ResourcesSnapshot::default(),
        }
        self.assessment = None;
    }

    fn usage_at(&self, now: Instant) -> UsageReading {
        if self
            .received
            .is_none_or(|at| now.saturating_duration_since(at) >= MAX_READING_AGE)
        {
            return UsageReading::default();
        }
        let mut usage = self.usage.clone();
        if usage.state == UsageState::Ready {
            let (Some(at), Some(age)) = (self.received, usage.age_ms) else {
                return UsageReading::default();
            };
            let elapsed =
                Duration::from_millis(age).saturating_add(now.saturating_duration_since(at));
            if elapsed > MAX_READING_AGE {
                return UsageReading::default();
            }
            usage.age_ms = Some(elapsed.as_millis() as u64);
        }
        usage
    }

    /// Builds the current frame's snapshot from live core state (or test injection).
    fn snapshot(&self, config: &Config, link: Option<&CoreLink>) -> ResourcesSnapshot {
        if let Some(snap) = &self.test_snapshot {
            let mut fixed = snap.clone();
            fixed.apply_limits();
            return fixed;
        }
        let safe_mode = config.read(keys::SAFE_MODE);
        let deduction_gib = config.read(keys::RESOURCE_BUDGET_DEDUCTION_GIB);
        if !link.is_some_and(CoreLink::is_ready) {
            return ResourcesSnapshot {
                safe_mode,
                deduction_gib,
                ..Default::default()
            };
        }
        let now = Instant::now();
        let mut snap = if self
            .assessed
            .is_some_and(|at| now.saturating_duration_since(at) <= MAX_READING_AGE)
        {
            self.cached.clone()
        } else {
            ResourcesSnapshot::default()
        };
        if snap.safe_mode != safe_mode || snap.deduction_gib != deduction_gib {
            snap.held.clear();
        }
        snap.safe_mode = safe_mode;
        snap.deduction_gib = deduction_gib;
        snap.usage = self.usage_at(now);
        snap.apply_limits();
        snap
    }

    /// Draws the Resources page inside `SettingsFrame`.
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
    ) -> Option<ResourcesAction> {
        let ready = link.is_some_and(CoreLink::is_ready);
        let snap = self.snapshot(config, link);
        let mut action = None;

        // Clear stale preview if that feature was turned on meanwhile.
        if let Some(preview) = self.preview
            && snap
                .outlook
                .is_some_and(|outlook| outlook.on[feature_index(preview)])
        {
            self.preview = None;
        }
        let preview = self.preview;

        // 1. Safe mode & budget controls + live status strip.
        let mut deduction_chosen: Option<i64> = None;
        page.section(ui, sections::RESOURCES_SAFE_MODE, |ui, page| {
            setting_group(ui, theme, &tr!(text::SECTION_SAFE_MODE).to_string(), |ui| {
                show_status_strip(ui, theme, &snap);
                if snap.safe_mode {
                    ui.text(tr!(text::BUDGET_RULE))
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.text);
                }
                setting_surface(ui, theme, |ui| {
                    switch_row(
                        ui,
                        theme,
                        page,
                        &mut self.writes,
                        link,
                        SwitchRow {
                            id: rows::SAFE_MODE,
                            label: adv_text::safe_mode::LABEL,
                            description: Some(adv_text::safe_mode::DESC),
                            on: snap.safe_mode,
                            name: "safe_mode",
                            blocked: None,
                        },
                    );
                });
                let options: Vec<(String, String)> = BUDGET_DEDUCTIONS_GIB
                    .iter()
                    .map(|&gib| {
                        (
                            gib.to_string(),
                            tr!(adv_text::resource_budget_deduction::OPTION, gib = gib).to_string(),
                        )
                    })
                    .collect();
                let saved_str = snap.deduction_gib.to_string();
                setting_surface(ui, theme, |ui| {
                    if let Some(chosen) = choice_row(
                        ui,
                        theme,
                        page,
                        ChoiceRow {
                            id: rows::BUDGET_DEDUCTION,
                            label: adv_text::resource_budget_deduction::LABEL,
                            description: Some(adv_text::resource_budget_deduction::DESC),
                            value: &saved_str,
                            options: &options,
                            disabled: !ready || self.writes.is_pending(rows::BUDGET_DEDUCTION),
                            refusal: self.writes.refusal(rows::BUDGET_DEDUCTION),
                            blocked: None,
                        },
                    ) {
                        deduction_chosen = chosen.parse::<i64>().ok();
                    }
                });
            });
        });

        // 2. Safe-mode holds & session hold history.
        page.section(ui, sections::RESOURCES_HOLDS, |ui, page| {
            setting_group(ui, theme, &tr!(text::SECTION_HOLDS).to_string(), |ui| {
                if snap.safe_mode
                    && (snap.outlook.is_none()
                        || (self.test_snapshot.is_none()
                            && (!self.cached.safe_mode
                                || self.cached.deduction_gib != snap.deduction_gib)))
                {
                    ui.text(tr!(usage_text::state::MEASURING));
                } else {
                    show_holds_section(ui, theme, page, &snap, &mut self.preview, &mut action);
                }
            });
        });

        // 3. VRAM & RAM dual-track budget graphs.
        page.section(ui, sections::RESOURCES_USAGE, |ui, page| {
            // VRAM group.
            setting_group(ui, theme, &tr!(text::SECTION_VRAM).to_string(), |ui| {
                show_memory_graph(ui, theme, page, &snap, Resource::Vram, preview, true);
            });
            // RAM group.
            setting_group(ui, theme, &tr!(text::SECTION_RAM).to_string(), |ui| {
                show_memory_graph(ui, theme, page, &snap, Resource::Ram, preview, false);
            });
        });

        // 4. Per-feature estimate breakdown (keyboard-accessible preview & model labels).
        page.section(ui, sections::RESOURCES_MODELS, |ui, page| {
            setting_group(ui, theme, &tr!(text::SECTION_MODELS).to_string(), |ui| {
                show_feature_breakdown(ui, theme, page, &snap, &mut self.preview, &mut action);
            });
        });

        // 5. Compact CPU readout.
        show_cpu_group(ui, theme, &snap);

        if let (Some(gib), Some(link)) = (deduction_chosen, link)
            && gib != snap.deduction_gib
        {
            self.writes.send(
                link,
                rows::BUDGET_DEDUCTION,
                &endpoint::set_data("resource_budget_deduction_gib"),
                Some(&json!(gib)),
            );
            ui.request_repaint();
        }

        action
    }
}

/// Top summary bar: overall budget health pill, GPU name, CPU share, and live-poll note tooltip.
fn show_status_strip(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot) {
    let (tone, badge_text, note_text) = match snap.usage.state {
        UsageState::Measuring => (
            ReadoutTone::Info,
            usage_text::state::MEASURING.to_string(),
            None,
        ),
        UsageState::Unsupported => (
            ReadoutTone::Warning,
            usage_text::state::UNSUPPORTED.to_string(),
            None,
        ),
        UsageState::Failed => (
            ReadoutTone::Failed,
            usage_text::state::FAILED.to_string(),
            None,
        ),
        UsageState::Ready => match snap.usage.level {
            Some(UsageLevel::NearlyFull) => (
                ReadoutTone::Failed,
                usage_text::level::NEARLY_FULL.to_string(),
                Some(usage_text::level_note::NEARLY_FULL.to_string()),
            ),
            _ if snap.capacity_changed(Resource::Vram) || snap.capacity_changed(Resource::Ram) => (
                ReadoutTone::Warning,
                text::CAPACITY_CHANGE_TITLE.to_string(),
                None,
            ),
            Some(UsageLevel::OverLine) => (
                ReadoutTone::Warning,
                usage_text::level::OVER_LINE.to_string(),
                Some(usage_text::level_note::OVER_LINE.to_string()),
            ),
            _ if snap.usage.vram.as_ref().and_then(|m| m.used).is_none() => {
                (ReadoutTone::Warning, text::GPU_UNKNOWN.to_string(), None)
            }
            _ if snap.outlook.is_none() => (
                ReadoutTone::Info,
                usage_text::state::MEASURING.to_string(),
                None,
            ),
            None => (
                ReadoutTone::Info,
                usage_text::state::MEASURING.to_string(),
                None,
            ),
            Some(UsageLevel::Within) if matches!(snap.limits(), (None, _) | (_, None)) => {
                (ReadoutTone::Warning, text::PARTIAL_LIMITS.to_string(), None)
            }
            Some(UsageLevel::Within) => (
                ReadoutTone::Info,
                usage_text::level::WITHIN.to_string(),
                Some(usage_text::level_note::WITHIN.to_string()),
            ),
        },
    };

    let (fg, bg) = match tone {
        ReadoutTone::Info | ReadoutTone::Active => {
            (theme.palette.secondary_text, theme.palette.surface)
        }
        ReadoutTone::Warning => (
            theme.palette.state_warning,
            tint_over(theme.palette.warning_tint, theme.palette.surface),
        ),
        ReadoutTone::Failed => (
            theme.palette.state_failed,
            tint_over(theme.palette.failed_tint, theme.palette.surface),
        ),
    };

    ui.row()
        .w_fill()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(theme.spacing.small)
        .children(|ui| {
            ui.row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.small)
                .children(|ui| {
                    let (_, badge) = ui
                        .row()
                        .bg(bg)
                        .rounded(theme.radii.small)
                        .px(theme.spacing.small)
                        .py(theme.spacing.xsmall)
                        .gap(theme.spacing.xsmall)
                        .items_center()
                        .children_with_response(|ui| {
                            let icon = match tone {
                                ReadoutTone::Info | ReadoutTone::Active => IconName::ShieldCheck,
                                ReadoutTone::Warning | ReadoutTone::Failed => IconName::Warning,
                            };
                            ui.icon(icon)
                                .size(theme.typography.description)
                                .text_color(fg);
                            ui.text(&badge_text)
                                .text_size(theme.typography.description)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg);
                        });
                    if let Some(note) = &note_text {
                        ui.tooltip(&badge, note);
                    }
                    if !snap.safe_mode {
                        let (_, pill) = ui
                            .row()
                            .bg(theme.palette.surface_elevated)
                            .rounded(theme.radii.small)
                            .px(theme.spacing.small)
                            .py(theme.spacing.xsmall)
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text(tr!(text::SAFE_MODE_OFF))
                                    .text_size(theme.typography.description)
                                    .text_color(theme.palette.secondary_text);
                            });
                        ui.tooltip(&pill, tr!(text::HOLDS_OFF_NOTE));
                    }
                });

            ui.row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.small)
                .children(|ui| {
                    if let Some(gpu) = &snap.usage.gpu_name {
                        let width = ui.available_width().clamp(140., 260.);
                        ui.column().w(width).children(|ui| {
                            segal_cpui::compact_text::identifier_label(
                                ui,
                                "gpu-name",
                                gpu,
                                Font::ui(theme.typography.description),
                                theme.palette.secondary_text,
                            );
                        });
                    }
                    let info_resp = ui
                        .canvas(16.0, 16.0)
                        .aria_role(Role::Label)
                        .aria_label(tr!(text::LIVE_HINT))
                        .paint(|p| {
                            p.icon(
                                IconName::Info,
                                Rect::new(0.0, 0.0, 16.0, 16.0),
                                theme.palette.description_text,
                            );
                        });
                    ui.tooltip(&info_resp, tr!(text::LIVE_HINT));
                });
        });
}

/// Safe mode holds (live) + session hold history fold.
fn show_holds_section(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    page: &mut PageUi<'_>,
    snap: &ResourcesSnapshot,
    preview: &mut Option<Feature>,
    action: &mut Option<ResourcesAction>,
) {
    let small = theme.typography.description;
    let quiet = theme.palette.secondary_text;

    if !snap.safe_mode {
        status_readout(
            ui,
            theme,
            ReadoutTone::Info,
            &text::HOLDS_OFF_NOTE.to_string(),
        );
    } else if snap.held.is_empty() {
        ui.text(tr!(text::HOLDS_NONE))
            .text_size(small)
            .text_color(quiet);
    } else {
        let active_names = active_feature_names(snap.outlook.as_ref());
        ui.column()
            .w_fill()
            .gap(theme.spacing.small)
            .children(|ui| {
                for held in &snap.held {
                    let is_previewed = *preview == Some(held.feature);
                    let reason = match held.resource {
                        Resource::Vram => tr!(
                            text::HOLD_REASON_VRAM,
                            predicted = format_bytes(Some(held.predicted_bytes)),
                            limit = format_bytes(Some(held.limit_bytes))
                        )
                        .to_string(),
                        Resource::Ram => tr!(
                            text::HOLD_REASON_RAM,
                            predicted = format_bytes(Some(held.predicted_bytes)),
                            limit = format_bytes(Some(held.limit_bytes))
                        )
                        .to_string(),
                    };
                    let bg = tint_over(theme.palette.warning_tint, theme.palette.surface);
                    ui.column()
                        .w_fill()
                        .bg(bg)
                        .rounded(theme.radii.control)
                        .p(theme.spacing.small)
                        .gap(theme.spacing.xsmall)
                        .children(|ui| {
                            ui.row()
                                .w_fill()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(theme.spacing.small)
                                .children(|ui| {
                                    ui.row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(theme.spacing.small)
                                        .children(|ui| {
                                            ui.icon(IconName::Warning)
                                                .size(theme.typography.body)
                                                .text_color(theme.palette.state_warning);
                                            ui.text(held.feature.label().to_string())
                                                .text_size(theme.typography.body)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.palette.text);
                                            ui.text(tr!(
                                                text::HOLD_ADDS,
                                                amount = format_bytes(Some(held.adds_bytes))
                                            ))
                                            .mono()
                                            .text_size(small)
                                            .text_color(theme.palette.state_warning);
                                        });
                                    ui.row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(theme.spacing.xsmall)
                                        .children(|ui| {
                                            let mut pressed = is_previewed;
                                            let label = if is_previewed {
                                                text::HOLD_PREVIEW_ON.to_string()
                                            } else {
                                                text::HOLD_PREVIEW_OFF.to_string()
                                            };
                                            let toggle =
                                                ui.key(("hold-preview", held.feature.id()), |ui| {
                                                    ui.toggle(&mut pressed, &label)
                                                        .small()
                                                        .response()
                                                });
                                            page.tab_stop(&toggle);
                                            if toggle.clicked() {
                                                *preview =
                                                    if pressed { Some(held.feature) } else { None };
                                            }
                                            let open_btn =
                                                ui.key(("hold-open", held.feature.id()), |ui| {
                                                    ui.button(tr!(text::HOLD_OPEN_SETTINGS))
                                                        .ghost()
                                                        .small()
                                                        .response()
                                                });
                                            page.tab_stop(&open_btn);
                                            if open_btn.clicked() {
                                                *action = Some(ResourcesAction::OpenPage(
                                                    held.feature.page(),
                                                ));
                                            }
                                        });
                                });
                            ui.text(&reason)
                                .text_size(small)
                                .text_color(theme.palette.text);
                            if !active_names.is_empty() {
                                ui.text(tr!(
                                    text::HOLD_ACTIVE_ON,
                                    features =
                                        active_names.join(&usage_text::SEPARATOR.to_string())
                                ))
                                .text_size(small)
                                .text_color(quiet);
                            }
                        });
                }
            });
    }

    if !snap.hold_history.is_empty() {
        let count = snap.hold_history.len();
        let heading = tr!(text::HISTORY_FOLD, count = count).to_string();
        page.fold(ui, "safe_mode_hold_history", &heading, |ui, _page| {
            ui.column()
                .w_fill()
                .gap(theme.spacing.xsmall)
                .children(|ui| {
                    for record in snap.hold_history.iter().rev() {
                        let feature = from_core_feature(record.feature);
                        let line = match record.resource {
                            Resource::Vram => tr!(
                                text::HISTORY_ITEM_VRAM,
                                feature = feature.label().to_string(),
                                predicted = format_bytes(Some(record.predicted_bytes)),
                                limit = format_bytes(Some(record.limit_bytes)),
                                reserve = record.deduction_gib
                            )
                            .to_string(),
                            Resource::Ram => tr!(
                                text::HISTORY_ITEM_RAM,
                                feature = feature.label().to_string(),
                                predicted = format_bytes(Some(record.predicted_bytes)),
                                limit = format_bytes(Some(record.limit_bytes)),
                                reserve = record.deduction_gib
                            )
                            .to_string(),
                        };
                        let measured_line =
                            match (record.measured_app_bytes, record.measured_whole_bytes) {
                                (Some(app), whole) => tr!(
                                    text::HISTORY_MEASURED,
                                    app = format_bytes(Some(app)),
                                    whole = format_bytes(whole)
                                )
                                .to_string(),
                                _ => text::HISTORY_MEASURED_NONE.to_string(),
                            };
                        ui.column()
                            .w_fill()
                            .py(theme.spacing.xsmall)
                            .gap(2.0)
                            .children(|ui| {
                                ui.text(&line)
                                    .text_size(small)
                                    .text_color(theme.palette.text);
                                ui.text(&measured_line).text_size(small).text_color(quiet);
                            });
                    }
                });
        });
    }
}

/// One segment inside a horizontal stacked bar.
#[derive(Debug, Clone)]
pub(crate) struct BarSegment {
    pub label: String,
    pub bytes: u64,
    pub color: Color,
    pub style: SegmentStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SegmentStyle {
    Solid,
    Hatched,
    DashedPreview,
}

/// Geometry and data for one memory graph (VRAM or RAM).
pub(crate) struct MemoryGraphData {
    pub size: u64,
    pub limit: Option<u64>,
    pub capacity_changed: bool,
    pub reserve: u64,
    pub actual_available: bool,
    pub actual_app_total: u64,
    pub actual_whole_used: Option<u64>,
    pub actual_segments: Vec<BarSegment>,
    pub estimate_total: u64,
    pub estimate_segments: Vec<BarSegment>,
    pub preview_segment: Option<BarSegment>,
    pub preview_over_limit: bool,
    pub estimate_has_unmeasured: bool,
    pub reloading: bool,
}

/// Builds the dual-track bar geometry for `resource` from `snap`.
pub(crate) fn build_memory_graph(
    snap: &ResourcesSnapshot,
    theme: &SegalTheme,
    resource: Resource,
    preview: Option<Feature>,
) -> Option<MemoryGraphData> {
    let measured = match resource {
        Resource::Vram => snap.usage.vram.as_ref(),
        Resource::Ram => snap.usage.ram.as_ref(),
    };
    // The gate uses the machine measured at startup, even if a later GPU
    // probe reports a different capacity. Never invent a gate from live data.
    let (gpu, ram) = snap.limits();
    let (gate_size, limit) = match resource {
        Resource::Vram => (snap.outlook.and_then(|o| o.machine.gpu), gpu),
        Resource::Ram => (snap.outlook.and_then(|o| o.machine.ram), ram),
    };
    let live_size = measured.and_then(|m| m.size);
    let size = gate_size.or(live_size).filter(|&s| s > 0)?;
    let capacity_changed = snap.capacity_changed(resource);
    let reserve = limit.map_or(0, |line| size.saturating_sub(line));
    let actual_available =
        !capacity_changed && snap.usage.state == UsageState::Ready && measured.is_some();
    let mut actual_segments = Vec::new();
    let mut actual_app_total = 0;
    let mut actual_whole_used = None;
    if let Some(m) = measured.filter(|_| actual_available) {
        actual_app_total = m.app.total();
        actual_whole_used = m.used;
        if m.app.speech > 0 {
            actual_segments.push(BarSegment {
                label: text::PART_SPEECH.to_string(),
                bytes: m.app.speech,
                color: theme.palette.primary,
                style: SegmentStyle::Solid,
            });
        }
        if m.app.conversion > 0 {
            actual_segments.push(BarSegment {
                label: text::PART_CONVERSION.to_string(),
                bytes: m.app.conversion,
                color: theme.palette.speaker_b,
                style: SegmentStyle::Solid,
            });
        }
        if m.app.other > 0 {
            actual_segments.push(BarSegment {
                label: text::PART_OTHER.to_string(),
                bytes: m.app.other,
                color: theme.palette.speaker_c,
                style: SegmentStyle::Solid,
            });
        }
        if let Some(whole) = m.used {
            let others = whole.saturating_sub(actual_app_total);
            if others > 0 {
                actual_segments.push(BarSegment {
                    label: text::OTHER_APPS.to_string(),
                    bytes: others,
                    color: theme.palette.field_border,
                    style: SegmentStyle::Hatched,
                });
            }
        }
    }

    let mut estimate_segments = Vec::new();
    let mut estimate_total = 0u64;
    let mut preview_segment = None;
    let mut preview_over_limit = false;
    let mut estimate_has_unmeasured = false;

    if let Some(outlook) = snap.outlook {
        let budget = outlook.budget();
        let bytes_of = |load: Load| match resource {
            Resource::Vram => load.vram,
            Resource::Ram => load.ram,
        };
        let mut recognition_counted = false;
        for (idx, core_feature) in CoreFeature::ALL.into_iter().enumerate() {
            if !outlook.on[idx] {
                continue;
            }
            if !outlook.predictions[idx].measured {
                estimate_has_unmeasured = true;
            }
            if !outlook.recognition_apart
                && matches!(
                    core_feature,
                    CoreFeature::TranscriptionSend | CoreFeature::TranscriptionReceive
                )
            {
                if recognition_counted {
                    continue;
                }
                recognition_counted = true;
            }
            let bytes = bytes_of(outlook.predictions[idx].load);
            if bytes > 0 {
                let ui_feature = from_core_feature(core_feature);
                estimate_total = estimate_total.saturating_add(bytes);
                estimate_segments.push(BarSegment {
                    label: ui_feature.label().to_string(),
                    bytes,
                    color: feature_color(theme, ui_feature),
                    style: SegmentStyle::Solid,
                });
            }
        }
        let left_bytes = bytes_of(outlook.left_running);
        if left_bytes > 0 {
            estimate_total = estimate_total.saturating_add(left_bytes);
            estimate_segments.push(BarSegment {
                label: text::PART_LEFT_RUNNING.to_string(),
                bytes: left_bytes,
                color: theme.palette.state_warning,
                style: SegmentStyle::Hatched,
            });
        }
        if let Some(feature) = preview {
            let core_feature = to_core_feature(feature);
            if !outlook.on[feature_index(feature)] {
                let adds = bytes_of(budget.added(core_feature));
                if adds > 0 {
                    let projected = estimate_total.saturating_add(adds);
                    preview_over_limit = limit.is_some_and(|line| projected > line);
                    preview_segment = Some(BarSegment {
                        label: tr!(text::PREVIEW_SEGMENT, name = feature.label().to_string())
                            .to_string(),
                        bytes: adds,
                        color: if preview_over_limit {
                            theme.palette.state_failed
                        } else {
                            theme.palette.primary_hover
                        },
                        style: SegmentStyle::DashedPreview,
                    });
                }
            }
        }
    }

    Some(MemoryGraphData {
        size,
        limit,
        capacity_changed,
        reserve,
        actual_available,
        actual_app_total,
        actual_whole_used,
        actual_segments,
        estimate_total,
        estimate_segments,
        preview_segment,
        preview_over_limit,
        estimate_has_unmeasured,
        reloading: snap.translation_reloading && resource == Resource::Ram,
    })
}

/// Renders one memory section (VRAM or RAM): scale header, dual-track bar canvas, and accessible
/// legend strip.
fn show_memory_graph(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    page: &mut PageUi<'_>,
    snap: &ResourcesSnapshot,
    resource: Resource,
    preview: Option<Feature>,
    reveal_anchor: bool,
) {
    let small = theme.typography.description;
    let quiet = theme.palette.secondary_text;

    let Some(data) = build_memory_graph(snap, theme, resource, preview) else {
        if resource == Resource::Vram {
            if snap.usage.state == UsageState::Measuring && snap.outlook.is_none() {
                status_readout(
                    ui,
                    theme,
                    ReadoutTone::Info,
                    &usage_text::state::MEASURING.to_string(),
                );
            } else if snap.outlook.is_some_and(|o| o.machine.gpu.is_none())
                && snap.usage.gpu_name.is_none()
            {
                ui.text(tr!(text::NO_SEPARATE_GPU))
                    .text_size(small)
                    .text_color(quiet);
            } else {
                ui.text(tr!(text::GPU_UNKNOWN))
                    .text_size(small)
                    .text_color(quiet);
            }
        } else {
            let msg = match snap.usage.state {
                UsageState::Unsupported => usage_text::state::UNSUPPORTED.to_string(),
                UsageState::Failed => usage_text::state::FAILED.to_string(),
                _ => usage_text::state::MEASURING.to_string(),
            };
            status_readout(ui, theme, ReadoutTone::Info, &msg);
        }
        return;
    };

    // Scale header: limit / total + badges for reloading (#2118) or unmeasured models.
    ui.row()
        .w_fill()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(theme.spacing.small)
        .children(|ui| {
            ui.row()
                .flex_wrap()
                .items_center()
                .gap(theme.spacing.small)
                .children(|ui| {
                    let scale_label = tr!(
                        text::BAR_SCALE,
                        limit = format_bytes(data.limit),
                        total = format_bytes(Some(data.size))
                    )
                    .to_string();
                    let scale_resp = ui
                        .text(&scale_label)
                        .mono()
                        .text_size(small)
                        .text_color(theme.palette.text)
                        .response();
                    let scale_hint = tr!(
                        text::BAR_SCALE_HINT,
                        reserve = format_bytes(Some(data.reserve))
                    )
                    .to_string();
                    if data.limit.is_some() {
                        ui.tooltip(&scale_resp, &scale_hint);
                    }

                    if data.reloading {
                        let (_, badge) = ui
                            .row()
                            .bg(tint_over(theme.palette.warning_tint, theme.palette.surface))
                            .rounded(theme.radii.small)
                            .px(6.0)
                            .py(2.0)
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text(tr!(text::RELOADING_BADGE))
                                    .text_size(small)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.palette.state_warning);
                            });
                        ui.tooltip(&badge, tr!(text::RELOADING_HINT));
                    }
                    if data.estimate_has_unmeasured {
                        let (_, badge) = ui
                            .row()
                            .bg(theme.palette.surface_elevated)
                            .rounded(theme.radii.small)
                            .px(6.0)
                            .py(2.0)
                            .items_center()
                            .children_with_response(|ui| {
                                ui.text(tr!(text::UNMEASURED_BADGE))
                                    .text_size(small)
                                    .text_color(quiet);
                            });
                        ui.tooltip(&badge, tr!(text::UNMEASURED_HINT));
                    }
                });

            if data.limit.is_some() {
                let reserve_label =
                    tr!(text::BAR_RESERVE, amount = format_bytes(Some(data.reserve))).to_string();
                ui.text(&reserve_label)
                    .mono()
                    .text_size(small)
                    .text_color(theme.palette.description_text);
            }
        });

    if data.limit.is_none() && snap.outlook.is_some() {
        status_readout(
            ui,
            theme,
            ReadoutTone::Warning,
            &text::NO_GATE_LIMIT.to_string(),
        );
    }
    if data.capacity_changed {
        status_readout(
            ui,
            theme,
            ReadoutTone::Warning,
            &text::CAPACITY_CHANGED.to_string(),
        );
    } else if !data.actual_available && snap.usage.state != UsageState::Measuring {
        status_readout(
            ui,
            theme,
            ReadoutTone::Warning,
            &text::ACTUAL_UNAVAILABLE_NOTE.to_string(),
        );
    }

    // Dual-track horizontal stacked bar canvas on a single shared 0 .. data.size scale.
    let memory_name = match resource {
        Resource::Vram => usage_text::memory::VRAM.to_string(),
        Resource::Ram => usage_text::memory::RAM.to_string(),
    };
    let actual_text = if data.actual_available {
        format_bytes(Some(data.actual_app_total))
    } else {
        "—".to_owned()
    };
    let estimate_text = format_bytes(snap.outlook.map(|_| data.estimate_total));
    let canvas_aria = tr!(
        text::BAR_ARIA,
        memory = memory_name,
        actual = actual_text.clone(),
        estimate = estimate_text.clone(),
        limit = format_bytes(data.limit),
        total = format_bytes(Some(data.size))
    )
    .to_string();

    let label_actual = text::TRACK_ACTUAL.to_string();
    let label_estimate = text::TRACK_ESTIMATE.to_string();
    let limit_tag = tr!(text::BAR_LIMIT, limit = format_bytes(data.limit)).to_string();

    // Fixed geometry (zero layout shift on updates).
    let scale = (theme.typography.body / 14.0).clamp(0.85, 1.5);
    let top_ruler_h = (20.0 * scale).round();
    let track_h = (20.0 * scale).round();
    let track_gap = (12.0 * scale).round();
    let bottom_pad = (6.0 * scale).round();
    let canvas_h = top_ruler_h + track_h + track_gap + track_h + bottom_pad;
    let left_gutter = (72.0 * scale).round();
    let right_pad = 4.0;

    let pointer = ui.pointer();
    let mut hover_tip: Option<String> = None;

    let canvas_resp = ui
        .canvas(Sizing::FILL, canvas_h)
        .focusable()
        .track_pointer()
        .aria_role(Role::Meter)
        .aria_label(&canvas_aria)
        .aria_description(tr!(text::TRACK_ACTUAL_HINT))
        .paint(|p| {
            let (w, _h) = p.size();
            let bar_x = left_gutter;
            let bar_w = (w - left_gutter - right_pad).max(40.0);
            let y_actual = top_ruler_h;
            let y_estimate = top_ruler_h + track_h + track_gap;
            let radius = 4.0;
            let size_f = data.size as f64;
            let to_w = |bytes: u64| ((bytes as f64 / size_f).clamp(0.0, 1.0) * bar_w as f64) as f32;
            let limit_x = bar_x + data.limit.map_or(bar_w, to_w);

            // Track labels on left gutter (sans, aligned vertically).
            let label_font = Font::ui((11.5 * scale).round());
            p.text(
                label_font,
                (0.0, y_actual + 3.0),
                &label_actual,
                theme.palette.text,
            );
            p.text(
                label_font,
                (0.0, y_estimate + 3.0),
                &label_estimate,
                theme.palette.secondary_text,
            );

            // Track grooves + reserved tail hatching.
            for &y in &[y_actual, y_estimate] {
                p.rounded(
                    Rect::new(bar_x, y, bar_w, track_h),
                    radius,
                    theme.palette.track,
                );
                let reserve_w = (bar_x + bar_w - limit_x).max(0.0);
                if reserve_w > 1.0 {
                    let reserve_rect = Rect::new(limit_x, y, reserve_w, track_h);
                    p.rect(reserve_rect, theme.palette.secondary_text.alpha(0.08));
                    draw_hatch(
                        p,
                        reserve_rect,
                        8.0,
                        theme.palette.secondary_text.alpha(0.22),
                    );
                }
            }

            // Track 1: Actual measured segments.
            if data.actual_available {
                draw_stacked_segments(
                    p,
                    bar_x,
                    y_actual,
                    bar_w,
                    track_h,
                    size_f,
                    &data.actual_segments,
                    theme.palette.canvas,
                );
                if data.limit.is_some_and(|line| data.actual_app_total > line) {
                    let over_w = (to_w(data.actual_app_total) - (limit_x - bar_x)).max(2.0);
                    let over_x = limit_x.min(bar_x + bar_w - 2.0);
                    let clamped_w = over_w.min((bar_x + bar_w - over_x).max(0.0));
                    p.rect(
                        Rect::new(over_x, y_actual, clamped_w, 3.0),
                        theme.palette.state_warning,
                    );
                }
            } else {
                // Honest empty/unavailable track: subtle dashed outline, never faked 0 MB bar.
                let mut border = Path::new();
                border
                    .move_to(bar_x + 1.0, y_actual + 1.0)
                    .line_to(bar_x + bar_w - 1.0, y_actual + 1.0)
                    .line_to(bar_x + bar_w - 1.0, y_actual + track_h - 1.0)
                    .line_to(bar_x + 1.0, y_actual + track_h - 1.0)
                    .close();
                let dash = [4.0, 4.0];
                p.stroke_path(
                    &border,
                    StrokeStyle::new(1.0).cap(LineCap::Butt).dash(&dash, 0.0),
                    theme.palette.field_border.alpha(0.6),
                );
            }

            // Track 2: Safe-mode estimate segments + optional dashed preview segment.
            let est_end_x = draw_stacked_segments(
                p,
                bar_x,
                y_estimate,
                bar_w,
                track_h,
                size_f,
                &data.estimate_segments,
                theme.palette.canvas,
            );
            if let Some(preview_seg) = &data.preview_segment {
                let raw_w = to_w(preview_seg.bytes);
                let avail_w = (bar_x + bar_w - est_end_x).max(0.0);
                let seg_w = raw_w
                    .min(avail_w)
                    .max(if avail_w >= 4.0 { 4.0 } else { avail_w });
                if seg_w > 0.5 {
                    let rect = Rect::new(est_end_x, y_estimate, seg_w, track_h);
                    p.rect(rect, preview_seg.color.alpha(0.32));
                    let mut outline = Path::new();
                    outline
                        .move_to(rect.x + 1.0, rect.y + 1.0)
                        .line_to(rect.x + rect.w - 1.0, rect.y + 1.0)
                        .line_to(rect.x + rect.w - 1.0, rect.y + rect.h - 1.0)
                        .line_to(rect.x + 1.0, rect.y + rect.h - 1.0)
                        .close();
                    let dash = [4.0, 3.0];
                    p.stroke_path(
                        &outline,
                        StrokeStyle::new(1.5).cap(LineCap::Butt).dash(&dash, 0.0),
                        preview_seg.color,
                    );
                }
            }

            // Shared vertical Budget Line cutting across both tracks.
            if data.limit.is_some() {
                let line_color = if data.preview_over_limit
                    || data.limit.is_some_and(|line| data.actual_app_total > line)
                {
                    theme.palette.state_failed
                } else {
                    theme.palette.secondary_text
                };
                let mut rule = Path::new();
                rule.move_to(limit_x, top_ruler_h - 4.0)
                    .line_to(limit_x, y_estimate + track_h + 3.0);
                let dash = [4.0, 3.0];
                p.stroke_path(
                    &rule,
                    StrokeStyle::new(2.0).cap(LineCap::Butt).dash(&dash, 0.0),
                    line_color,
                );

                // Budget limit label at top ruler, clamped inside canvas bounds.
                let ruler_font = Font::mono((11.0 * scale).round());
                let approx_w = (limit_tag.chars().count() as f32) * (6.8 * scale);
                let tag_x =
                    (limit_x - approx_w * 0.5).clamp(bar_x, (bar_x + bar_w - approx_w).max(bar_x));
                p.text(ruler_font, (tag_x, 2.0), &limit_tag, line_color);
            }

            // Hit-test pointer against segments for precise hover tooltip.
            if p.response().hovered()
                && let Some((px, py)) = pointer
            {
                let rect = p.response().rect();
                let lx = px - rect.x;
                let ly = py - rect.y;
                if lx >= bar_x && lx <= bar_x + bar_w {
                    if ly >= y_actual && ly <= y_actual + track_h && data.actual_available {
                        hover_tip = hit_test_segment(
                            lx - bar_x,
                            bar_w,
                            size_f,
                            &data.actual_segments,
                            data.size,
                        );
                        if hover_tip.is_none()
                            && let Some(whole) = data.actual_whole_used
                        {
                            let free = data.size.saturating_sub(whole);
                            let pct = ((free as f64 / size_f) * 100.0).round() as u64;
                            hover_tip = Some(
                                tr!(
                                    text::SEGMENT_TOOLTIP,
                                    label = text::FREE_MEMORY.to_string(),
                                    amount = format_bytes(Some(free)),
                                    percent = pct,
                                    total = format_bytes(Some(data.size))
                                )
                                .to_string(),
                            );
                        }
                    } else if ly >= y_estimate && ly <= y_estimate + track_h {
                        let mut combined = data.estimate_segments.clone();
                        if let Some(prev) = &data.preview_segment {
                            combined.push(prev.clone());
                        }
                        hover_tip =
                            hit_test_segment(lx - bar_x, bar_w, size_f, &combined, data.size);
                    }
                }
            }
        });

    if reveal_anchor {
        page.reveal_target(ui, rows::GRAPH, &canvas_resp);
    } else {
        page.tab_stop(&canvas_resp);
    }
    if let Some(tip) = hover_tip {
        ui.tooltip(&canvas_resp, &tip);
    } else {
        ui.tooltip(&canvas_resp, &canvas_aria);
    }

    // Accessible wrapping legend & breakdown (visible without hover, readable by keyboard/AT).
    let label = tr!(
        text::BREAKDOWN,
        actual = actual_text,
        estimate = estimate_text
    )
    .to_string();
    page.fold(
        ui,
        if resource == Resource::Vram {
            "vram_detail"
        } else {
            "ram_detail"
        },
        &label,
        |ui, _| show_memory_legend(ui, theme, &data),
    );
}

fn draw_stacked_segments(
    p: &mut cpui::Painter<'_>,
    bar_x: f32,
    y: f32,
    bar_w: f32,
    track_h: f32,
    size_f: f64,
    segments: &[BarSegment],
    divider_color: Color,
) -> f32 {
    let mut cursor = bar_x;
    let right_edge = bar_x + bar_w;
    for (idx, seg) in segments.iter().enumerate() {
        let raw_w = ((seg.bytes as f64 / size_f).clamp(0.0, 1.0) * bar_w as f64) as f32;
        let remain = (right_edge - cursor).max(0.0);
        if remain <= 0.5 || raw_w <= 0.0 {
            break;
        }
        let seg_w = raw_w
            .min(remain)
            .max(if remain >= 2.0 { 2.0 } else { remain });
        let rect = Rect::new(cursor, y, seg_w, track_h);
        match seg.style {
            SegmentStyle::Solid => p.rect(rect, seg.color),
            SegmentStyle::Hatched => {
                p.rect(rect, seg.color.alpha(0.32));
                draw_hatch(p, rect, 6.0, seg.color.alpha(0.75));
            }
            SegmentStyle::DashedPreview => p.rect(rect, seg.color.alpha(0.35)),
        }
        if idx > 0 {
            p.line((cursor, y), (cursor, y + track_h), 2.0, divider_color);
        }
        cursor += seg_w;
    }
    cursor
}

fn draw_hatch(p: &mut cpui::Painter<'_>, rect: Rect, step: f32, color: Color) {
    let mut offset = -rect.h;
    while offset < rect.w {
        let x0 = (rect.x + offset).max(rect.x);
        let y0 = rect.y + (x0 - (rect.x + offset));
        let x1 = (rect.x + offset + rect.h).min(rect.x + rect.w);
        let y1 = rect.y + (x1 - (rect.x + offset));
        if x1 > x0 && y1 > y0 {
            p.line((x0, y0), (x1, y1), 1.0, color);
        }
        offset += step;
    }
}

fn hit_test_segment(
    rel_x: f32,
    bar_w: f32,
    size_f: f64,
    segments: &[BarSegment],
    total: u64,
) -> Option<String> {
    let mut cursor = 0.0f32;
    for seg in segments {
        let raw_w = ((seg.bytes as f64 / size_f).clamp(0.0, 1.0) * bar_w as f64) as f32;
        let seg_w = raw_w.min((bar_w - cursor).max(0.0)).max(2.0);
        if rel_x >= cursor && rel_x <= cursor + seg_w {
            let pct = ((seg.bytes as f64 / size_f) * 100.0).round() as u64;
            return Some(
                tr!(
                    text::SEGMENT_TOOLTIP,
                    label = seg.label.clone(),
                    amount = format_bytes(Some(seg.bytes)),
                    percent = pct,
                    total = format_bytes(Some(total))
                )
                .to_string(),
            );
        }
        cursor += seg_w;
    }
    None
}

/// Wrapping legend below each bar graph: shape swatch + label + tabular value.
fn show_memory_legend(ui: &mut Ui<'_>, theme: &SegalTheme, data: &MemoryGraphData) {
    let small = theme.typography.description;
    let quiet = theme.palette.secondary_text;

    ui.column()
        .w_fill()
        .gap(theme.spacing.xsmall)
        .children(|ui| {
            // Actual breakdown chips.
            ui.row()
                .w_fill()
                .flex_wrap()
                .items_center()
                .gap_x(theme.spacing.medium)
                .gap_y(theme.spacing.xsmall)
                .children(|ui| {
                    let actual_head = ui
                        .text(tr!(text::TRACK_ACTUAL))
                        .text_size(small)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.palette.text)
                        .response();
                    ui.tooltip(&actual_head, tr!(text::TRACK_ACTUAL_HINT));

                    if data.actual_available {
                        ui.row().items_center().gap(4.0).children(|ui| {
                            ui.text(tr!(text::ASTAROT_TOTAL))
                                .text_size(small)
                                .text_color(theme.palette.secondary_text);
                            ui.text(format_bytes(Some(data.actual_app_total)))
                                .mono()
                                .text_size(small)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.palette.text);
                        });
                        for seg in &data.actual_segments {
                            let hint = (seg.label == text::PART_OTHER.to_string())
                                .then(|| text::PART_OTHER_HINT.to_string());
                            let kind = match seg.style {
                                SegmentStyle::Solid => SwatchKind::Solid,
                                SegmentStyle::Hatched => SwatchKind::Hatched,
                                SegmentStyle::DashedPreview => SwatchKind::Dashed,
                            };
                            legend_item(
                                ui,
                                theme,
                                seg.color,
                                kind,
                                &seg.label,
                                &format_bytes(Some(seg.bytes)),
                                hint.as_deref(),
                            );
                        }
                        if let Some(whole) = data.actual_whole_used {
                            let free = data.size.saturating_sub(whole);
                            legend_item(
                                ui,
                                theme,
                                theme.palette.track,
                                SwatchKind::Solid,
                                &text::FREE_MEMORY.to_string(),
                                &format_bytes(Some(free)),
                                None,
                            );
                        }
                    } else {
                        ui.text("—").mono().text_size(small).text_color(quiet);
                    }
                    if data.limit.is_some() {
                        legend_item(
                            ui,
                            theme,
                            theme.palette.state_warning,
                            SwatchKind::Rule,
                            &text::RESERVED_ZONE.to_string(),
                            &format_bytes(Some(data.reserve)),
                            None,
                        );
                    }
                });

            // Estimate breakdown chips.
            ui.row()
                .w_fill()
                .flex_wrap()
                .items_center()
                .gap_x(theme.spacing.medium)
                .gap_y(theme.spacing.xsmall)
                .children(|ui| {
                    let est_head = ui
                        .text(tr!(text::TRACK_ESTIMATE))
                        .text_size(small)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(quiet)
                        .response();
                    ui.tooltip(&est_head, tr!(text::TRACK_ESTIMATE_HINT));

                    if data.estimate_segments.is_empty() && data.preview_segment.is_none() {
                        ui.text(format_bytes(Some(0)))
                            .mono()
                            .text_size(small)
                            .text_color(quiet);
                    } else {
                        for seg in &data.estimate_segments {
                            let kind = if seg.style == SegmentStyle::Hatched {
                                SwatchKind::Hatched
                            } else {
                                SwatchKind::Solid
                            };
                            legend_item(
                                ui,
                                theme,
                                seg.color,
                                kind,
                                &seg.label,
                                &format_bytes(Some(seg.bytes)),
                                None,
                            );
                        }
                        if let Some(prev) = &data.preview_segment {
                            legend_item(
                                ui,
                                theme,
                                prev.color,
                                SwatchKind::Dashed,
                                &prev.label,
                                &format_bytes(Some(prev.bytes)),
                                None,
                            );
                        }
                    }
                });
        });
}

#[derive(Clone, Copy)]
enum SwatchKind {
    Solid,
    Hatched,
    Dashed,
    Rule,
}

fn legend_item(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    color: Color,
    kind: SwatchKind,
    label: &str,
    amount: &str,
    hint: Option<&str>,
) {
    let small = theme.typography.description;
    let (_, resp) = ui
        .row()
        .items_center()
        .gap(5.0)
        .children_with_response(|ui| {
            ui.canvas(10.0, 10.0).paint(|p| match kind {
                SwatchKind::Solid => {
                    p.rounded(Rect::new(0.0, 0.0, 10.0, 10.0), 2.0, color);
                }
                SwatchKind::Hatched => {
                    let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
                    p.rect(rect, color.alpha(0.32));
                    draw_hatch(p, rect, 4.0, color.alpha(0.85));
                }
                SwatchKind::Dashed => {
                    p.rect(Rect::new(0.0, 0.0, 10.0, 10.0), color.alpha(0.28));
                    let mut border = Path::new();
                    border
                        .move_to(1.0, 1.0)
                        .line_to(9.0, 1.0)
                        .line_to(9.0, 9.0)
                        .line_to(1.0, 9.0)
                        .close();
                    let dash = [3.0, 2.0];
                    p.stroke_path(&border, StrokeStyle::new(1.5).dash(&dash, 0.0), color);
                }
                SwatchKind::Rule => {
                    p.line((5.0, 0.0), (5.0, 10.0), 2.0, color);
                }
            });
            ui.text(label)
                .text_size(small)
                .text_color(theme.palette.secondary_text);
            ui.text(amount)
                .mono()
                .text_size(small)
                .text_color(theme.palette.text);
        });
    if let Some(tip) = hint {
        ui.tooltip(&resp, tip);
    }
}

/// Interactive per-feature/model estimate list (accessible via keyboard & click, works in narrow windows).
fn show_feature_breakdown(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    page: &mut PageUi<'_>,
    snap: &ResourcesSnapshot,
    preview: &mut Option<Feature>,
    action: &mut Option<ResourcesAction>,
) {
    let small = theme.typography.description;
    let quiet = theme.palette.secondary_text;

    let Some(outlook) = snap.outlook else {
        status_readout(
            ui,
            theme,
            ReadoutTone::Info,
            &usage_text::state::MEASURING.to_string(),
        );
        return;
    };

    let budget = outlook.budget();
    let any_active = outlook.on.iter().any(|&on| on);
    if !any_active && preview.is_none() {
        ui.text(tr!(text::NO_ACTIVE_FEATURES))
            .text_size(small)
            .text_color(quiet);
    }
    if let Some(active_preview) = *preview {
        ui.row()
            .w_fill()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(theme.spacing.small)
            .children(|ui| {
                ui.text(tr!(
                    text::PREVIEW_ACTIVE,
                    feature = active_preview.label().to_string()
                ))
                .text_size(small)
                .text_color(theme.palette.state_active);
                let clear = ui
                    .button(tr!(text::PREVIEW_CLEAR))
                    .ghost()
                    .small()
                    .response();
                page.tab_stop(&clear);
                if clear.clicked() {
                    *preview = None;
                }
            });
    }

    ui.column().w_fill().gap(0.0).children(|ui| {
        for (idx, feature) in Feature::ALL.into_iter().enumerate() {
            let core_feature = to_core_feature(feature);
            let on = outlook.on[idx];
            let pred = outlook.predictions[idx];
            let adds = budget.added(core_feature);
            let held = snap.held.iter().find(|h| h.feature == feature);
            let shared = !on && adds == Load::default() && pred.load != Load::default();
            let displayed_load = if on { pred.load } else { adds };
            let can_preview = !on && (adds.vram > 0 || adds.ram > 0);

            let state_label = if on {
                text::STATE_ON.to_string()
            } else if held.is_some() {
                text::STATE_HELD.to_string()
            } else if shared {
                text::STATE_SHARED.to_string()
            } else if !pred.measured {
                text::STATE_UNMEASURED.to_string()
            } else {
                text::STATE_OFF.to_string()
            };

            let state_color = if on {
                theme.palette.state_active
            } else if held.is_some() {
                theme.palette.state_warning
            } else {
                quiet
            };

            let vram_str = if !pred.measured && displayed_load.vram == 0 && !shared {
                text::STATE_UNMEASURED.to_string()
            } else {
                format_bytes(Some(displayed_load.vram))
            };
            let ram_str = if !pred.measured && displayed_load.ram == 0 && !shared {
                text::STATE_UNMEASURED.to_string()
            } else {
                format_bytes(Some(displayed_load.ram))
            };
            let cpu_str = cpu_level_words(pred.cpu);
            let model_str = snap.model_labels[idx]
                .clone()
                .unwrap_or_else(|| text::MODEL_UNSET.to_string());
            let selected = *preview == Some(feature);
            let color = feature_color(theme, feature);

            let aria = tr!(
                text::FEATURE_ROW_ARIA,
                feature = feature.label().to_string(),
                state = state_label.clone(),
                vram = vram_str.clone(),
                ram = ram_str.clone(),
                cpu = cpu_str.clone()
            )
            .to_string();

            let row = ui
                .row()
                .w_fill()
                .flex_wrap()
                .items_center()
                .justify_between()
                .rounded(theme.radii.small)
                .px(theme.spacing.small)
                .py(theme.spacing.small)
                .gap(theme.spacing.small);
            let row = if selected {
                row.bg(tint_over(
                    theme.palette.highlight_tint,
                    theme.palette.surface,
                ))
            } else {
                row
            };

            row.hover(|s| s.bg(theme.palette.secondary_hover))
                .focus_within(|s| s.bg(theme.palette.selected))
                .children(|ui| {
                    // Left: swatch + feature name + model label + state tag.
                    ui.row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.small)
                        .children(|ui| {
                            ui.canvas(10.0, 10.0).paint(|p| {
                                if on {
                                    p.rounded(Rect::new(0.0, 0.0, 10.0, 10.0), 2.0, color);
                                } else {
                                    p.rect(Rect::new(0.0, 0.0, 10.0, 10.0), color.alpha(0.25));
                                    let mut b = Path::new();
                                    b.move_to(1.0, 1.0)
                                        .line_to(9.0, 1.0)
                                        .line_to(9.0, 9.0)
                                        .line_to(1.0, 9.0)
                                        .close();
                                    let dash = [3.0, 2.0];
                                    p.stroke_path(
                                        &b,
                                        StrokeStyle::new(1.5).dash(&dash, 0.0),
                                        color,
                                    );
                                }
                            });
                            ui.text(feature.label().to_string())
                                .text_size(theme.typography.body)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.palette.text);
                            let width = (ui.available_width() * 0.35).clamp(100., 260.);
                            ui.column().w(width).children(|ui| {
                                segal_cpui::compact_text::identifier_label(
                                    ui,
                                    feature.id(),
                                    &model_str,
                                    Font::ui(small),
                                    theme.palette.description_text,
                                );
                            });
                            ui.text(&state_label)
                                .text_size(small)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(state_color);
                        });

                    // Right: tabular VRAM / RAM / CPU figures + keyboard action (preview if adds > 0, else open settings).
                    ui.row()
                        .flex_wrap()
                        .items_center()
                        .gap(theme.spacing.small)
                        .children(|ui| {
                            ui.text(format!("{} {vram_str}", usage_text::short::VRAM))
                                .mono()
                                .text_size(small)
                                .text_color(theme.palette.text);
                            ui.text(format!("{} {ram_str}", usage_text::short::RAM))
                                .mono()
                                .text_size(small)
                                .text_color(theme.palette.text);
                            ui.text(tr!(forecast_text::CPU, level = cpu_str.clone()))
                                .text_size(small)
                                .text_color(quiet);
                            if can_preview {
                                let mut pressed = selected;
                                let btn_label = if selected {
                                    text::HOLD_PREVIEW_ON.to_string()
                                } else {
                                    text::HOLD_PREVIEW_OFF.to_string()
                                };
                                let toggle = ui.key(("feature-preview", feature.id()), |ui| {
                                    ui.toggle(&mut pressed, &btn_label)
                                        .small()
                                        .aria_label(&aria)
                                        .response()
                                });
                                page.tab_stop(&toggle);
                                if toggle.clicked() {
                                    *preview = if pressed { Some(feature) } else { None };
                                }
                            } else if !on && shared {
                                let mut pressed = false;
                                let toggle = ui.key(("feature-preview", feature.id()), |ui| {
                                    ui.toggle(&mut pressed, tr!(text::HOLD_PREVIEW_OFF))
                                        .small()
                                        .disabled(true)
                                        .aria_label(&aria)
                                        .response()
                                });
                                let _ = toggle;
                            } else {
                                let open_btn = ui.key(("feature-open", feature.id()), |ui| {
                                    ui.button(tr!(text::HOLD_OPEN_SETTINGS))
                                        .ghost()
                                        .small()
                                        .aria_label(&aria)
                                        .response()
                                });
                                page.tab_stop(&open_btn);
                                if open_btn.clicked() {
                                    *action = Some(ResourcesAction::OpenPage(feature.page()));
                                }
                            }
                        });
                });
        }
    });
}

/// Compact CPU share section at the bottom (does not compete visually with VRAM & RAM).
fn show_cpu_group(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot) {
    setting_group(ui, theme, &tr!(text::SECTION_CPU).to_string(), |ui| {
        let small = theme.typography.description;
        let Some(cpu) = snap.usage.cpu else {
            ui.text(tr!(usage_text::state::MEASURING))
                .text_size(small)
                .text_color(theme.palette.secondary_text);
            return;
        };
        let total = cpu.total().clamp(0.0, 100.0);
        let summary = tr!(text::CPU_SUMMARY, percent = format!("{total:.1}")).to_string();
        let detail = tr!(
            text::CPU_BREAKDOWN,
            speech = format!("{:.1}", cpu.speech),
            conversion = format!("{:.1}", cpu.conversion),
            other = format!("{:.1}", cpu.other)
        )
        .to_string();
        ui.row()
            .w_fill()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(theme.spacing.small)
            .children(|ui| {
                ui.text(&summary)
                    .mono()
                    .text_size(small)
                    .text_color(theme.palette.text);
                ui.text(&detail)
                    .text_size(small)
                    .text_color(theme.palette.secondary_text);
            });
        ui.canvas(Sizing::FILL, 8.0)
            .aria_role(Role::Meter)
            .aria_label(&summary)
            .paint(|p| {
                let (w, h) = p.size();
                p.rounded(Rect::new(0.0, 0.0, w, h), h * 0.5, theme.palette.track);
                let mut x = 0.0f32;
                for (pct, color) in [
                    (cpu.speech, theme.palette.primary),
                    (cpu.conversion, theme.palette.speaker_b),
                    (cpu.other, theme.palette.speaker_c),
                ] {
                    let seg_w = ((pct / 100.0).clamp(0.0, 1.0) as f32) * w;
                    if seg_w > 0.5 {
                        p.rect(Rect::new(x, 0.0, seg_w.min((w - x).max(0.0)), h), color);
                        x += seg_w;
                    }
                }
            });
    });
}

fn feature_color(theme: &SegalTheme, feature: Feature) -> Color {
    match feature {
        Feature::Translation => theme.palette.speaker_c,
        Feature::MicInput | Feature::Listening => theme.palette.primary,
        Feature::ChatReading => theme.palette.speaker_d,
        Feature::Tts => theme.palette.speaker_a,
        Feature::Rvc => theme.palette.speaker_b,
    }
}

fn feature_index(feature: Feature) -> usize {
    Feature::ALL
        .iter()
        .position(|&f| f == feature)
        .expect("every feature is listed")
}

fn to_core_feature(feature: Feature) -> CoreFeature {
    match feature {
        Feature::Translation => CoreFeature::Translation,
        Feature::MicInput => CoreFeature::TranscriptionSend,
        Feature::Listening => CoreFeature::TranscriptionReceive,
        Feature::ChatReading => CoreFeature::Ocr,
        Feature::Tts => CoreFeature::Tts,
        Feature::Rvc => CoreFeature::Rvc,
    }
}

fn from_core_feature(feature: CoreFeature) -> Feature {
    match feature {
        CoreFeature::Translation => Feature::Translation,
        CoreFeature::TranscriptionSend => Feature::MicInput,
        CoreFeature::TranscriptionReceive => Feature::Listening,
        CoreFeature::Ocr => Feature::ChatReading,
        CoreFeature::Tts => Feature::Tts,
        CoreFeature::Rvc => Feature::Rvc,
    }
}

fn cpu_level_words(level: CpuLoad) -> String {
    match level {
        CpuLoad::Light => forecast_text::cpu_level::LIGHT.to_string(),
        CpuLoad::Medium => forecast_text::cpu_level::MEDIUM.to_string(),
        CpuLoad::Heavy => forecast_text::cpu_level::HEAVY.to_string(),
    }
}

fn active_feature_names(outlook: Option<&Outlook>) -> Vec<String> {
    let Some(outlook) = outlook else {
        return Vec::new();
    };
    Feature::ALL
        .into_iter()
        .enumerate()
        .filter_map(|(idx, feature)| outlook.on[idx].then(|| feature.label().to_string()))
        .collect()
}

fn parse_held_features(readiness: &Value, outlook: Option<&Outlook>) -> Vec<HeldFeature> {
    let budget = outlook.map(Outlook::budget);
    let mut held = Vec::new();
    for feature in Feature::ALL {
        let Some(entry) = readiness.get(feature.id()) else {
            continue;
        };
        let Some(block) = Block::parse(entry) else {
            continue;
        };
        if block.reason != "resource_budget" {
            continue;
        }
        let Some(b) = block.budget else { continue };
        let resource = if b.vram {
            Resource::Vram
        } else {
            Resource::Ram
        };
        let adds_bytes = budget.map_or(0, |budget| {
            let added = budget.added(to_core_feature(feature));
            if b.vram { added.vram } else { added.ram }
        });
        held.push(HeldFeature {
            feature,
            resource,
            predicted_bytes: b.predicted_bytes,
            limit_bytes: b.limit_bytes,
            adds_bytes,
        });
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::controller::resource_budget::{Budget, Machine, Prediction};

    const MIB: u64 = 1 << 20;

    #[test]
    fn parses_live_usage_payload_with_vram_ram_and_cpu() {
        let payload = json!({
            "state": "ready",
            "age_ms": 120,
            "ram": { "app": { "speech": 300 * MIB, "conversion": 0, "other": 200 * MIB }, "size": 32 * GIB, "used": 14 * GIB, "line": 28 * GIB },
            "vram": { "gpu": "Test GPU", "memory": { "app": { "speech": 2 * GIB, "conversion": 0, "other": 256 * MIB }, "size": 8 * GIB, "used": 4 * GIB, "line": 4 * GIB } },
            "cpu": { "speech": 2.4, "conversion": 0.0, "other": 1.1 },
            "level": "within",
        });
        let parsed = UsageReading::parse(&payload);
        assert_eq!(parsed.state, UsageState::Ready);
        assert_eq!(parsed.gpu_name.as_deref(), Some("Test GPU"));
        assert_eq!(
            parsed.vram.as_ref().unwrap().app.total(),
            2 * GIB + 256 * MIB
        );
        assert_eq!(parsed.ram.as_ref().unwrap().line, Some(28 * GIB));
        assert_eq!(parsed.level, Some(UsageLevel::Within));
        assert!((parsed.cpu.unwrap().total() - 3.5).abs() < 1e-6);
    }

    #[test]
    fn builds_separate_actual_and_estimate_tracks_on_one_scale() {
        let _lang = astarot_i18n::testing::use_language("en");
        let theme = SegalTheme::default();
        let machine = Machine {
            gpu: Some(8 * GIB),
            ram: Some(32 * GIB),
        };
        let (vram_limit, ram_limit) = Budget::limits(machine, 4);
        let predictions = [
            Prediction {
                load: Load {
                    vram: 0,
                    ram: 674 * MIB,
                },
                measured: true,
                cpu: CpuLoad::Medium,
            },
            Prediction {
                load: Load {
                    vram: 1007 * MIB,
                    ram: 168 * MIB,
                },
                measured: true,
                cpu: CpuLoad::Light,
            },
            Prediction {
                load: Load {
                    vram: 1007 * MIB,
                    ram: 168 * MIB,
                },
                measured: true,
                cpu: CpuLoad::Light,
            },
            Prediction {
                load: Load {
                    vram: 0,
                    ram: 56 * MIB,
                },
                measured: true,
                cpu: CpuLoad::Medium,
            },
            Prediction {
                load: Load {
                    vram: 2888 * MIB,
                    ram: 219 * MIB,
                },
                measured: true,
                cpu: CpuLoad::Light,
            },
            Prediction {
                load: Load {
                    vram: 1341 * MIB,
                    ram: 1019 * MIB,
                },
                measured: true,
                cpu: CpuLoad::Medium,
            },
        ];
        let outlook = Outlook {
            machine,
            vram_limit,
            ram_limit,
            predictions,
            on: [false, true, false, false, true, false],
            recognition_apart: false,
            left_running: Load::default(),
            after_stop: Load::default(),
        };
        let snap = ResourcesSnapshot {
            usage: UsageReading {
                state: UsageState::Ready,
                gpu_name: Some("RTX Test".into()),
                vram: Some(MeasuredMemory {
                    app: AppUsage {
                        speech: 3 * GIB,
                        conversion: 0,
                        other: 128 * MIB,
                    },
                    size: Some(8 * GIB),
                    used: Some(5 * GIB),
                    line: Some(4 * GIB),
                }),
                ram: Some(MeasuredMemory {
                    app: AppUsage {
                        speech: 400 * MIB,
                        conversion: 0,
                        other: 300 * MIB,
                    },
                    size: Some(32 * GIB),
                    used: Some(12 * GIB),
                    line: Some(28 * GIB),
                }),
                cpu: None,
                age_ms: Some(50),
                level: Some(UsageLevel::Within),
            },
            outlook: Some(outlook),
            model_labels: Default::default(),
            held: Vec::new(),
            hold_history: Vec::new(),
            translation_reloading: true,
            safe_mode: true,
            deduction_gib: 4,
        };

        let vram = build_memory_graph(&snap, &theme, Resource::Vram, Some(Feature::Rvc)).unwrap();
        assert_eq!(vram.size, 8 * GIB);
        assert_eq!(vram.limit, Some(4 * GIB));
        assert_eq!(vram.reserve, 4 * GIB);
        assert_eq!(vram.actual_app_total, 3 * GIB + 128 * MIB);
        assert_eq!(vram.estimate_total, (1007 + 2888) * MIB);
        assert!(
            vram.preview_over_limit,
            "adding RVC (1341 MiB) crosses the 4 GiB line"
        );
        assert!(
            !vram.reloading,
            "local CPU translation reload flag marks RAM estimate"
        );

        let ram = build_memory_graph(&snap, &theme, Resource::Ram, None).unwrap();
        assert!(ram.reloading);
        assert_eq!(ram.limit, Some(28 * GIB));
        let mut changed = snap;
        changed.deduction_gib = 6;
        let graph = build_memory_graph(&changed, &theme, Resource::Vram, None).unwrap();
        assert_eq!(graph.limit, Some(2 * GIB));
        changed.apply_limits();
        assert_eq!(changed.usage.level, Some(UsageLevel::OverLine));
        changed.outlook.as_mut().unwrap().machine.gpu = Some(12 * GIB);
        let graph = build_memory_graph(&changed, &theme, Resource::Vram, None).unwrap();
        assert!(graph.capacity_changed && !graph.actual_available);
        changed.outlook.as_mut().unwrap().machine.gpu = None;
        let graph =
            build_memory_graph(&changed, &theme, Resource::Vram, Some(Feature::Rvc)).unwrap();
        assert_eq!(graph.limit, None);
        assert!(!graph.preview_over_limit);
    }

    /// What pointing `x` px into an 800 px bar for 8 GiB says of `segments`.
    fn pointed_at(x: f32, segments: &[(&str, u64)]) -> Option<String> {
        let segments: Vec<_> = segments
            .iter()
            .map(|&(label, bytes)| BarSegment {
                label: label.into(),
                bytes,
                color: SegalTheme::default().palette.primary,
                style: SegmentStyle::Solid,
            })
            .collect();
        hit_test_segment(x, 800.0, (8 * GIB) as f64, &segments, 8 * GIB)
    }

    #[test]
    fn pointing_at_a_bar_names_the_segment_there_with_its_amount_and_share() {
        let _lang = astarot_i18n::testing::use_language("en");
        // 200, 100 and 50 px, and nothing after them.
        let bar = [("Speech", 2 * GIB), ("App", GIB), ("Other", 512 * MIB)];
        for (from, to, said) in [
            (1.0, 199.0, Some("Speech: 2.0 GB (25% of 8.0 GB)")),
            (201.0, 299.0, Some("App: 1.0 GB (13% of 8.0 GB)")),
            (301.0, 349.0, Some("Other: 512 MB (6% of 8.0 GB)")),
            (351.0, 799.0, None),
        ] {
            for x in [from, to] {
                assert_eq!(pointed_at(x, &bar).as_deref(), said, "{x} px");
            }
        }
        assert_eq!(pointed_at(1.0, &[]), None);
    }

    #[test]
    fn a_thin_segment_can_be_pointed_at_and_one_past_the_end_is_cut_there() {
        let _lang = astarot_i18n::testing::use_language("en");
        // 1 MiB is a tenth of a pixel. It takes up 2 px, and the next one starts after it.
        let thin = [("Thin", MIB), ("App", GIB)];
        for (x, said) in [
            (1.5, Some("Thin: 1 MB (0% of 8.0 GB)")),
            (2.5, Some("App: 1.0 GB (13% of 8.0 GB)")),
            (101.5, Some("App: 1.0 GB (13% of 8.0 GB)")),
            (102.5, None),
        ] {
            assert_eq!(pointed_at(x, &thin).as_deref(), said, "{x} px");
        }
        // An estimate can add up to more than the memory. The words keep the full amount.
        let over = [("Speech", 6 * GIB), ("App", 4 * GIB)];
        for (x, said) in [
            (599.0, Some("Speech: 6.0 GB (75% of 8.0 GB)")),
            (601.0, Some("App: 4.0 GB (50% of 8.0 GB)")),
            (799.0, Some("App: 4.0 GB (50% of 8.0 GB)")),
            (803.0, None),
        ] {
            assert_eq!(pointed_at(x, &over).as_deref(), said, "{x} px");
        }
    }

    #[test]
    fn delayed_readings_and_assessments_do_not_survive_navigation() {
        let now = Instant::now();
        let (tx, reply) = std::sync::mpsc::sync_channel(1);
        let mut page = ResourcesPage {
            assessment: Some(Assessment {
                started: now,
                reply,
                discard: false,
            }),
            received: Some(now),
            usage: UsageReading {
                state: UsageState::Ready,
                age_ms: Some(11000),
                ..Default::default()
            },
            ..Default::default()
        };
        page.collect_assessment();
        assert_eq!(
            page.usage_at(now + Duration::from_secs(1)).state,
            UsageState::Ready
        );
        assert_eq!(
            page.usage_at(now + Duration::from_millis(1001)).state,
            UsageState::Measuring
        );
        page.usage.age_ms = Some(0);
        assert_eq!(
            page.usage_at(now + MAX_READING_AGE).state,
            UsageState::Measuring
        );
        page.left();
        tx.send(ResourcesSnapshot {
            safe_mode: true,
            ..Default::default()
        })
        .unwrap();
        page.collect_assessment();
        assert!(!page.cached.safe_mode);
        assert_eq!(page.usage_at(now).state, UsageState::Measuring);
    }

    #[test]
    fn leaving_discards_the_scheduled_read() {
        let mut page = ResourcesPage {
            asked: Some(Instant::now()),
            ..Default::default()
        };
        page.left();
        assert!(page.asked.is_none());
    }

    #[test]
    fn poll_interval_exceeds_core_refresh_cooldown() {
        assert!(POLL_EVERY > Duration::from_millis(1500));
    }
}
